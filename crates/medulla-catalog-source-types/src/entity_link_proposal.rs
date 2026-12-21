//! Typed model for cross-application entity-resolution proposals
//! (MEDULLA-UNIFIED-DATA-PLANE-R030): a candidate link between an entity in one
//! attached application and an entity in another, classified by a
//! Fellegi-Sunter-style match score, asserted as `owl:sameAs` only once
//! approved. This is the typed-model slice (`.1`): the candidate/proposal
//! shape and the refusal to assert a link before approval. The blocking,
//! field-similarity scoring, and the real Fellegi-Sunter model are later
//! children.

use serde::{Deserialize, Serialize};

/// The longest application part, and the longest entity part, of a name.
pub const APPLICATION_NAME_MAX_LEN: usize = 64;

/// The attached application an entity reference names: an open, validated
/// name rather than a closed set, because the connector competency rows
/// (MEDULLA-CQ-CONN-R001.2) link records of any connector in the fleet.
/// A name is an application (`gramps`) or one registered source of it, written
/// `<application>/<entity>` (`gramps/person`), the source id a connector registers.
/// The application starts with a lowercase ASCII letter and continues with
/// lowercase ASCII letters, digits, `-` or `_`; `_` is admitted only so the existing
/// wire value `container_manager` keeps decoding. The entity uses ASCII letters,
/// digits, `-`, `_`, `.` or `~` and does not start with `.`. Each part is 1..=64
/// characters. The wire form is the plain string.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
#[cfg_attr(
    feature = "contract-schema",
    derive(schemars::JsonSchema),
    schemars(with = "String")
)]
pub struct AttachedApplication(String);

/// An application name broke the name rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidApplicationName(pub String);

impl std::fmt::Display for InvalidApplicationName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "INVALID_ARGUMENT: application name {:?} must be 1..={APPLICATION_NAME_MAX_LEN} characters, start with a lowercase ASCII letter and use only lowercase letters, digits, '-' or '_', optionally followed by '/' and an entity of 1..={APPLICATION_NAME_MAX_LEN} letters, digits, '-', '_', '.' or '~' that does not start with '.'",
            self.0
        )
    }
}

impl std::error::Error for InvalidApplicationName {}

impl AttachedApplication {
    /// Validate and wrap an application name.
    pub fn new(name: impl Into<String>) -> Result<Self, InvalidApplicationName> {
        let name = name.into();
        let valid = match name.split_once('/') {
            Some((application, entity)) => is_application(application) && is_entity(entity),
            None => is_application(&name),
        };
        if valid {
            Ok(Self(name))
        } else {
            Err(InvalidApplicationName(name))
        }
    }

    /// The stable name used in node ids and on the wire.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_application(part: &str) -> bool {
    part.len() <= APPLICATION_NAME_MAX_LEN
        && part.starts_with(|c: char| c.is_ascii_lowercase())
        && part
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'))
}

fn is_entity(part: &str) -> bool {
    (1..=APPLICATION_NAME_MAX_LEN).contains(&part.len())
        && !part.starts_with('.')
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~'))
}

impl TryFrom<String> for AttachedApplication {
    type Error = InvalidApplicationName;
    fn try_from(name: String) -> Result<Self, Self::Error> {
        Self::new(name)
    }
}

impl From<AttachedApplication> for String {
    fn from(app: AttachedApplication) -> String {
        app.0
    }
}

/// One entity reference: which application and its local entity id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EntityRef {
    pub application: AttachedApplication,
    pub entity_id: String,
}

impl EntityRef {
    /// The graph node id of the attached record: `<application>:<entity id>`.
    pub fn node_id(&self) -> String {
        format!("{}:{}", self.application.as_str(), self.entity_id)
    }
}

/// The relationship name of an approved link edge.
pub const SAME_AS_RELATIONSHIP: &str = "owl:sameAs";

/// Whether the property object of an edge is an APPROVED `owl:sameAs` link: the
/// relationship is `owl:sameAs` and a non-blank approver is recorded. A proposal is
/// never stored as an edge, and an edge without an approver is not a link.
pub fn is_approved_same_as(props: &serde_json::Map<String, serde_json::Value>) -> bool {
    props.get("relationship").and_then(|v| v.as_str()) == Some(SAME_AS_RELATIONSHIP)
        && props
            .get("approved_by")
            .and_then(|v| v.as_str())
            .is_some_and(|approver| !approver.trim().is_empty())
}

/// Resolves the approved `owl:sameAs` components around a set of seed node ids.
pub type SameAsResolver = std::sync::Arc<dyn Fn(&[String]) -> SameAsComponents + Send + Sync>;

/// The connected components of the approved `owl:sameAs` edges, read once from one
/// graph snapshot (MEDULLA-CQ-XSRC-R004.5). The canonical id of a node is the smallest
/// node id of its component; a node in no component is its own canonical id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SameAsComponents {
    canonical: std::collections::HashMap<String, String>,
}

impl SameAsComponents {
    /// Build the components from the endpoints of the approved edges.
    pub fn from_edges<'a>(edges: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut index: std::collections::HashMap<&'a str, usize> = Default::default();
        let mut names: Vec<&'a str> = Vec::new();
        let mut parent: Vec<usize> = Vec::new();
        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        for (a, b) in edges {
            let mut slot = |name: &'a str| {
                *index.entry(name).or_insert_with(|| {
                    names.push(name);
                    parent.push(parent.len());
                    parent.len() - 1
                })
            };
            let (ia, ib) = (slot(a), slot(b));
            let (ra, rb) = (find(&mut parent, ia), find(&mut parent, ib));
            if ra != rb {
                parent[ra] = rb;
            }
        }
        let mut smallest: std::collections::HashMap<usize, &'a str> = Default::default();
        for (i, &name) in names.iter().enumerate() {
            let root = find(&mut parent, i);
            let slot = smallest.entry(root).or_insert(name);
            if name < *slot {
                *slot = name;
            }
        }
        let canonical = (0..names.len())
            .map(|i| {
                let root = find(&mut parent, i);
                (names[i].to_string(), smallest[&root].to_string())
            })
            .collect();
        Self { canonical }
    }

    /// The canonical node id of `node_id`.
    pub fn canonical<'a>(&'a self, node_id: &'a str) -> &'a str {
        self.canonical.get(node_id).map_or(node_id, String::as_str)
    }

    /// The canonical id of the record `row_id` of the source `source`: the component of
    /// its node `<source>:<row id>`.
    pub fn canonical_row_id(&self, source: &str, row_id: &str) -> String {
        self.canonical(&format!("{source}:{row_id}")).to_string()
    }
}

/// A Fellegi-Sunter-style classification of a candidate pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum MatchClass {
    Match,
    NonMatch,
    Ambiguous,
}

/// One cross-application entity-link candidate: never itself an assertion,
/// only ever a proposal until a human approves it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EntityLinkProposal {
    pub left: EntityRef,
    pub right: EntityRef,
    pub match_class: MatchClass,
    /// Scaled 0-1000 (fixed point; avoids floating-point `Eq`/`Ord` issues
    /// this pure-data type needs for its tests and any future dedup).
    pub match_score_milli: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_by: Option<String>,
}

/// The result of one served `ApproveEntityLink` (MEDULLA-UNIFIED-DATA-PLANE-R030.3): the
/// approved proposal and the `owl:sameAs` edge the approval wrote between the two nodes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EntityLinkApproval {
    pub proposal: EntityLinkProposal,
    pub source: String,
    pub target: String,
    pub predicate: String,
}

/// A proposal cannot be asserted as `owl:sameAs` for the stated reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CannotAssert {
    NotApproved,
    NotAMatch,
}

/// The supplier-resolution blocking key (MEDULLA-CQ-XSRC-R004.3): the normalized
/// name plus the normalized domain. Two supplier records block (are compared
/// as candidates) only when their keys agree; the key itself never asserts a
/// link — a proposed `owl:sameAs` stays inactive until approved.
pub fn supplier_blocking_key(name: &str, domain: &str) -> String {
    format!(
        "{}\u{0}{1}",
        normalize_blocking_part(name),
        normalize_blocking_part(domain)
    )
}

/// The service-resolution blocking key (MEDULLA-CQ-XSRC-R004.4): the
/// normalized service name plus the hostname of its URL, the first two rows of
/// the `infra:Service` key set in `supply_chain_blocking_keys.ttl`. As with
/// suppliers the key only blocks; a proposed `owl:sameAs` stays inactive until
/// approved.
pub fn service_blocking_key(name: &str, url_hostname: &str) -> String {
    format!(
        "{}\u{0}{}",
        normalize_blocking_part(name),
        normalize_blocking_part(url_hostname)
    )
}

fn normalize_blocking_part(value: &str) -> String {
    value.trim().to_lowercase()
}

impl std::fmt::Display for CannotAssert {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotApproved => write!(f, "proposal has no recorded approval"),
            Self::NotAMatch => write!(f, "proposal's match class is not Match"),
        }
    }
}

impl std::error::Error for CannotAssert {}

impl EntityLinkProposal {
    /// Confirm this proposal may be asserted as `owl:sameAs`: classified
    /// `Match` AND an explicit, non-blank approver recorded. Refuses an
    /// `Ambiguous` or `NonMatch` candidate even if marked approved (an
    /// approval cannot override the classifier), and refuses an unapproved
    /// `Match` (a good score is never itself the approval).
    pub fn assert_same_as(&self) -> Result<(&EntityRef, &EntityRef), CannotAssert> {
        if self.match_class != MatchClass::Match {
            return Err(CannotAssert::NotAMatch);
        }
        match &self.approved_by {
            Some(approver) if !approver.trim().is_empty() => Ok((&self.left, &self.right)),
            _ => Err(CannotAssert::NotApproved),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str) -> AttachedApplication {
        AttachedApplication::new(name).expect("valid application name")
    }

    fn entity(app: &str, id: &str) -> EntityRef {
        EntityRef {
            application: self::app(app),
            entity_id: id.to_string(),
        }
    }

    fn proposal(class: MatchClass, approved: Option<&str>) -> EntityLinkProposal {
        EntityLinkProposal {
            left: entity("gramps", "p1"),
            right: entity("immich", "person-7"),
            match_class: class,
            match_score_milli: 900,
            approved_by: approved.map(str::to_string),
        }
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.1
    #[test]
    fn approved_match_asserts() {
        let proposal = proposal(MatchClass::Match, Some("alice"));
        assert!(proposal.assert_same_as().is_ok());
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.1
    #[test]
    fn unapproved_match_is_refused() {
        let proposal = proposal(MatchClass::Match, None);
        assert_eq!(proposal.assert_same_as(), Err(CannotAssert::NotApproved));
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.1
    #[test]
    fn approved_non_match_is_refused() {
        let proposal = proposal(MatchClass::NonMatch, Some("alice"));
        assert_eq!(proposal.assert_same_as(), Err(CannotAssert::NotAMatch));
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.1
    #[test]
    fn approved_ambiguous_is_refused() {
        let proposal = proposal(MatchClass::Ambiguous, Some("alice"));
        assert_eq!(proposal.assert_same_as(), Err(CannotAssert::NotAMatch));
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.1
    #[test]
    fn blank_approver_is_refused() {
        let proposal = proposal(MatchClass::Match, Some("   "));
        assert_eq!(proposal.assert_same_as(), Err(CannotAssert::NotApproved));
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.1
    #[test]
    fn proposal_serializes_round_trip() {
        let proposal = proposal(MatchClass::Match, Some("alice"));
        let encoded = serde_json::to_string(&proposal).unwrap();
        let decoded: EntityLinkProposal = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, proposal);
    }

    // spec: MEDULLA-CQ-XSRC-R004.3
    #[test]
    fn supplier_blocking_key_blocks_on_normalized_name_and_domain() {
        // True match: erpnext supplier record vs dockerhub image publisher —
        // same company, different name casing, padding and domain case.
        let erpnext = supplier_blocking_key("Acme Cloud, Inc.", "acme.example.com");
        let dockerhub = supplier_blocking_key("  ACME CLOUD, INC.  ", "ACME.example.com");
        assert_eq!(erpnext, dockerhub);
        // False match: leanix provider fact sheet for a different company.
        let leanix = supplier_blocking_key("Acme Logistics GmbH", "acme-logistics.example.de");
        assert_ne!(erpnext, leanix);
    }

    // spec: MEDULLA-CQ-XSRC-R004.3
    #[test]
    fn true_supplier_match_is_not_asserted_before_approval() {
        let mut proposal = EntityLinkProposal {
            left: entity("erpnext", "sup-42"),
            right: entity("dockerhub", "publisher/acme-cloud"),
            match_class: MatchClass::Match,
            match_score_milli: 940,
            approved_by: None,
        };
        // No link is asserted while the proposal is unapproved...
        assert_eq!(proposal.assert_same_as(), Err(CannotAssert::NotApproved));
        // ...and the same pair asserts once a human approves it.
        proposal.approved_by = Some("ops@local".to_string());
        assert!(proposal.assert_same_as().is_ok());
    }

    // spec: MEDULLA-CQ-XSRC-R004.3
    #[test]
    fn false_and_ambiguous_supplier_pairs_never_assert() {
        // False match: a leanix fact sheet and a dockerhub publisher for
        // different companies — refused even with a recorded approval.
        let false_match = EntityLinkProposal {
            left: entity("leanix", "provider-7"),
            right: entity("dockerhub", "publisher/acme-cloud"),
            match_class: MatchClass::NonMatch,
            match_score_milli: 120,
            approved_by: Some("ops@local".to_string()),
        };
        assert_eq!(false_match.assert_same_as(), Err(CannotAssert::NotAMatch));
        // Ambiguous: erpnext and leanix agree on the blocking key, but the
        // classifier is not certain — an approval cannot override it.
        let ambiguous = EntityLinkProposal {
            left: entity("erpnext", "sup-42"),
            right: entity("leanix", "provider-7"),
            match_class: MatchClass::Ambiguous,
            match_score_milli: 550,
            approved_by: Some("ops@local".to_string()),
        };
        assert_eq!(ambiguous.assert_same_as(), Err(CannotAssert::NotAMatch));
    }

    // spec: MEDULLA-CQ-XSRC-R004.4
    #[test]
    fn service_kinds_refuse_unapproved() {
        let (uptime_app, container_manager, service_now) =
            ("uptime", "container_manager", "servicenow");
        // The three records of one service block together on name and host.
        let uptime = service_blocking_key("Grafana ", "Grafana.example.com");
        let workload = service_blocking_key("grafana", "grafana.EXAMPLE.com");
        let cmdb = service_blocking_key(" GRAFANA", "grafana.example.com");
        assert_eq!(uptime, workload);
        assert_eq!(workload, cmdb);
        assert_ne!(uptime, service_blocking_key("loki", "loki.example.com"));
        assert_eq!(app(service_now).as_str(), "servicenow");
        assert_eq!(
            entity(container_manager, "g-1").node_id(),
            "container_manager:g-1"
        );
        // No link asserts before an approver is recorded, for any pair.
        for (left, right) in [
            (uptime_app, container_manager),
            (container_manager, service_now),
            (uptime_app, service_now),
        ] {
            let mut proposal = EntityLinkProposal {
                left: entity(left, "a"),
                right: entity(right, "b"),
                match_class: MatchClass::Match,
                match_score_milli: 980,
                approved_by: None,
            };
            assert_eq!(proposal.assert_same_as(), Err(CannotAssert::NotApproved));
            proposal.approved_by = Some("   ".to_string());
            assert_eq!(proposal.assert_same_as(), Err(CannotAssert::NotApproved));
            proposal.approved_by = Some("ops@local".to_string());
            assert!(proposal.assert_same_as().is_ok());
        }
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.1
    #[test]
    fn application_name_rule_accepts_and_refuses() {
        for ok in [
            "gramps",
            "ansible-tower",
            "container_manager",
            "a",
            "s3-2",
            &"a".repeat(64),
            "gramps/person",
            "ansible-tower/Job_template.v2~x",
            &format!("{}/{}", "a".repeat(64), "b".repeat(64)),
        ] {
            assert_eq!(AttachedApplication::new(ok).unwrap().as_str(), ok);
        }
        for bad in [
            "",
            "Gramps",
            "1password",
            "-x",
            "_x",
            "a b",
            "a:b",
            "caf\u{e9}",
            &"a".repeat(65),
            "/",
            "/person",
            "gramps/",
            "gramps//person",
            "gramps/person/1",
            "gramps/.",
            "gramps/..",
            "../gramps",
            "Gramps/person",
            "gramps/a b",
            "gramps/a:b",
            "gramps/a\\b",
            "gramps/a%2fb",
            "gramps/caf\u{e9}",
            &format!("gramps/{}", "a".repeat(65)),
        ] {
            let err = AttachedApplication::new(bad).unwrap_err();
            assert!(err.to_string().starts_with("INVALID_ARGUMENT"), "{err}");
        }
        // The wire form is the plain string, and a bad name refuses on decode.
        let json = serde_json::to_string(&app("servicenow")).unwrap();
        assert_eq!(json, "\"servicenow\"");
        let back: AttachedApplication = serde_json::from_str("\"container_manager\"").unwrap();
        assert_eq!(back, app("container_manager"));
        let source: AttachedApplication = serde_json::from_str("\"gramps/person\"").unwrap();
        let record = EntityRef {
            application: source,
            entity_id: "p1".to_string(),
        };
        assert_eq!(record.node_id(), "gramps/person:p1");
        assert!(serde_json::from_str::<AttachedApplication>("\"Bad Name\"").is_err());
    }

    // spec: MEDULLA-CQ-XSRC-R004.5
    #[test]
    fn approved_links_canonicalize_row_ids_to_the_smallest_node() {
        let edges = [
            ("caddy:c1", "dns:d1"),
            ("dns:d1", "uptime:u1"),
            ("a:x", "b:y"),
        ];
        let components = SameAsComponents::from_edges(edges);
        // A linked pair joins on one id.
        assert_eq!(components.canonical_row_id("a", "x"), "a:x");
        assert_eq!(components.canonical_row_id("b", "y"), "a:x");
        // A three-way component, whatever the edge order, shares its smallest id.
        for (source, id) in [("caddy", "c1"), ("dns", "d1"), ("uptime", "u1")] {
            assert_eq!(components.canonical_row_id(source, id), "caddy:c1");
        }
        let reversed = SameAsComponents::from_edges(edges.iter().rev().map(|(a, b)| (*b, *a)));
        assert_eq!(reversed, components);
        // An unlinked row keeps its own node id and joins nothing else.
        assert_eq!(components.canonical_row_id("caddy", "c2"), "caddy:c2");
        assert_ne!(
            components.canonical_row_id("caddy", "c2"),
            components.canonical_row_id("dns", "d2")
        );
    }

    // spec: MEDULLA-CQ-XSRC-R004.5
    #[test]
    fn only_an_approved_same_as_edge_is_a_link() {
        let props = |value: serde_json::Value| value.as_object().cloned().unwrap();
        assert!(is_approved_same_as(&props(serde_json::json!({
            "relationship": "owl:sameAs", "approved_by": "ops@local"
        }))));
        // A proposal (no approver, or a blank one) is not a link.
        assert!(!is_approved_same_as(&props(serde_json::json!({
            "relationship": "owl:sameAs"
        }))));
        assert!(!is_approved_same_as(&props(serde_json::json!({
            "relationship": "owl:sameAs", "approved_by": "  "
        }))));
        assert!(!is_approved_same_as(&props(serde_json::json!({
            "relationship": "knows", "approved_by": "ops@local"
        }))));
        // With no approved edge every id is its own canonical id.
        let none = SameAsComponents::from_edges(std::iter::empty());
        assert_eq!(none.canonical_row_id("a", "x"), "a:x");
    }
}
