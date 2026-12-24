//! Live read of authority rows from the composed graph schema sources
//! (MEDULLA-SRC-AUTH-R004.5): the same [`CoverageFixture`] the unit tests build by
//! hand, parsed from `vg:SourceAuthority` rows, `vg:SourceConnection` facts and
//! `rdfs:subClassOf` axioms. Each row carries the origin of the schema source it
//! was read from, so a pack or ingestion row stays a proposal (R003.4).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use medulla_graph_schema_sources::GraphSchemaSources;
use medulla_graph_schema_sources::SchemaSourceOrigin;
use oxrdf::{Term, Triple};

use super::{AuthorityOrigin, AuthorityRow, CoverageFixture, Materialisation};
use crate::source_sync::{RecordRole, SyncAuthority, SyncDirection};
use medulla_identity_core_types_relations::authority_audit::SourceRole;

const VG: &str = medulla_types::ontology_iri!("virtual-graph#");
const SC: &str = medulla_types::ontology_iri!("surface-contract#");
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDFS_LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";
const RDFS_SUBCLASS: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";

/// Subject -> predicate -> objects, rendered as plain strings (an IRI's text
/// or a literal's lexical value).
#[derive(Default)]
struct Index(BTreeMap<String, BTreeMap<String, Vec<String>>>);

impl Index {
    fn from_triples(triples: &[Triple]) -> Self {
        let mut index = Self::default();
        for triple in triples {
            let subject = match &triple.subject {
                oxrdf::NamedOrBlankNode::NamedNode(node) => node.as_str().to_string(),
                oxrdf::NamedOrBlankNode::BlankNode(node) => format!("_:{}", node.as_str()),
            };
            let object = match &triple.object {
                Term::NamedNode(node) => node.as_str().to_string(),
                Term::BlankNode(node) => format!("_:{}", node.as_str()),
                Term::Literal(literal) => literal.value().to_string(),
                // A quoted triple (RDF-star builds) is not a source-selection value;
                // index its text form.
                #[allow(unreachable_patterns)]
                other => other.to_string(),
            };
            index
                .0
                .entry(subject)
                .or_default()
                .entry(triple.predicate.as_str().to_string())
                .or_default()
                .push(object);
        }
        index
    }

    fn first(&self, subject: &str, predicate: &str) -> Option<&str> {
        self.all(subject, predicate).first().map(String::as_str)
    }

    fn all(&self, subject: &str, predicate: &str) -> &[String] {
        self.0
            .get(subject)
            .and_then(|predicates| predicates.get(predicate))
            .map_or(&[], Vec::as_slice)
    }

    fn vg(&self, subject: &str, local: &str) -> Option<&str> {
        self.first(subject, &format!("{VG}{local}"))
    }

    fn subjects_of_type(&self, class: &str) -> Vec<&str> {
        self.0
            .iter()
            .filter(|(_, predicates)| {
                predicates
                    .get(RDF_TYPE)
                    .is_some_and(|types| types.iter().any(|t| t == class))
            })
            .map(|(subject, _)| subject.as_str())
            .collect()
    }

    /// The name a connection is selected by: its foreign catalog name, its
    /// label, or its IRI.
    fn source_name(&self, connection: &str) -> String {
        self.vg(connection, "foreignSourceName")
            .or_else(|| self.first(connection, RDFS_LABEL))
            .unwrap_or(connection)
            .to_string()
    }
}

fn row_from(
    index: &Index,
    subject: &str,
    origin: AuthorityOrigin,
    generation: u64,
) -> Option<AuthorityRow> {
    let connection = index.vg(subject, "authoritativeSource")?;
    let class = index.vg(subject, "authorityFor")?;
    let rank = index.vg(subject, "authorityRank")?.parse().ok()?;
    let mapping = index.vg(subject, "authorityMapping").unwrap_or_default();
    let approved = !mapping.is_empty() && index.vg(mapping, "approved") == Some("true");
    let materialisation = match index.vg(subject, "materialisation") {
        Some("accelerated") => Materialisation::Accelerated {
            reason: index
                .vg(subject, "materialisationReason")
                .unwrap_or_default()
                .to_string(),
        },
        _ => Materialisation::Virtual,
    };
    Some(AuthorityRow {
        row: subject.to_string(),
        source: index.source_name(connection),
        class: class.to_string(),
        mapping_name: mapping.to_string(),
        facet: index.vg(subject, "authorityFacet").map(str::to_string),
        rank,
        scope: index.vg(subject, "scopeTenant").map(str::to_string),
        partition: index.vg(subject, "scopePartition").map(str::to_string),
        origin: origin.as_str().to_string(),
        generation,
        allow_fallback: index.vg(subject, "allowFallback") == Some("true"),
        approved,
        declared: true,
        materialisation,
        freshness_max_age_seconds: index
            .vg(subject, "freshnessMaxAgeSeconds")
            .and_then(|v| v.parse().ok()),
        contract: index.vg(subject, "authorityContract").map(str::to_string),
        route: None,
    })
}

/// The proposed rows one `sc:DataLocation` states (MEDULLA-SRC-AUTH-R013): one per held class,
/// source = the connector and `sc:instance` (plus `sc:store`), contract kind `live_truth`,
/// materialisation `virtual`, never approved. A location with no held class or no instance
/// yields no row and a `DATA_LOCATION_INCOMPLETE` entry.
fn rows_from_location(
    index: &Index,
    location: &str,
    connector: Option<&str>,
    origin: AuthorityOrigin,
    generation: u64,
) -> Result<Vec<AuthorityRow>, String> {
    let sc = |local: &str| format!("{SC}{local}");
    let classes = index.all(location, &sc("holdsClass"));
    let Some(instance) = index.first(location, &sc("instance")) else {
        return Err(format!(
            "{}: {location} names no sc:instance",
            super::DATA_LOCATION_INCOMPLETE
        ));
    };
    if classes.is_empty() {
        return Err(format!(
            "{}: {location} holds no class",
            super::DATA_LOCATION_INCOMPLETE
        ));
    }
    let mut source = match connector {
        Some(connector) => format!("{connector}:{instance}"),
        None => instance.to_string(),
    };
    if let Some(store) = index.first(location, &sc("store")) {
        source = format!("{source}:{store}");
    }
    let route = super::AuthorityRoute {
        read_tool: index.first(location, &sc("readTool")).map(str::to_string),
        route_param: index.first(location, &sc("routeParam")).map(str::to_string),
        federation_key: index
            .first(location, &sc("federationKey"))
            .map(str::to_string),
    };
    Ok(classes
        .iter()
        .map(|class| AuthorityRow {
            row: format!("{location}::{class}"),
            source: source.clone(),
            class: class.clone(),
            mapping_name: location.to_string(),
            facet: None,
            rank: 1,
            scope: None,
            partition: None,
            origin: origin.as_str().to_string(),
            generation,
            allow_fallback: false,
            approved: false,
            declared: true,
            materialisation: Materialisation::Virtual,
            freshness_max_age_seconds: None,
            contract: Some("live_truth".to_string()),
            route: Some(route.clone()),
        })
        .collect())
}

fn parse_role(value: &str) -> Option<SourceRole> {
    serde_json::from_value(serde_json::Value::String(value.to_string())).ok()
}

/// A document-local anonymous structure — a scoped blank node's `_:` label
/// (`MEDULLA-TYPED-PACKS-R093.1`) — is an OWL restriction or union, never a
/// class a caller can ask about: MEDULLA-SRC-AUTH-R004.5.1 keeps it out of
/// the fixture's class universe, so no served verdict ever carries an
/// internal node id as its class.
fn is_named_class(class: &str) -> bool {
    !class.starts_with("_:")
}

/// Add the rows, connection facts and subclass axioms of one document.
fn absorb(
    mut fixture: CoverageFixture,
    triples: &[Triple],
    origin: AuthorityOrigin,
    connector: Option<&str>,
    generation: u64,
) -> CoverageFixture {
    let index = Index::from_triples(triples);
    for connection in index.subjects_of_type(&format!("{VG}SourceConnection")) {
        let name = index.source_name(connection);
        if let Some(role) = index.vg(connection, "sourceRole").and_then(parse_role) {
            fixture = fixture.with_source_role(&name, role);
        }
        if let Some(kind) = index.vg(connection, "sourceKind") {
            fixture = fixture.with_source_kind(&name, kind);
        }
        if index
            .all(connection, &format!("{VG}declaredCapability"))
            .iter()
            .any(|c| c == "copy")
        {
            fixture = fixture.with_copy_capability(&name, true);
        }
    }
    for (subject, predicates) in &index.0 {
        if !is_named_class(subject) {
            continue;
        }
        for superclass in predicates.get(RDFS_SUBCLASS).into_iter().flatten() {
            if !is_named_class(superclass) {
                continue;
            }
            fixture = fixture.with_subclass(subject, superclass);
        }
    }
    for subject in index.subjects_of_type(&format!("{VG}SourceAuthority")) {
        if let Some(row) = row_from(&index, subject, origin, generation) {
            fixture = fixture.with_row(row);
        }
    }
    for location in index.subjects_of_type(&format!("{SC}DataLocation")) {
        match rows_from_location(&index, location, connector, origin, generation) {
            Ok(rows) => {
                for row in rows {
                    fixture = fixture.with_row(row);
                }
            }
            Err(entry) => fixture = fixture.with_audit(entry),
        }
    }
    fixture
}

fn origin_of(origin: &SchemaSourceOrigin) -> AuthorityOrigin {
    match origin {
        SchemaSourceOrigin::Core { .. } => AuthorityOrigin::Core,
        SchemaSourceOrigin::Operator => AuthorityOrigin::Operator,
        SchemaSourceOrigin::Admin { .. } => AuthorityOrigin::Admin,
        SchemaSourceOrigin::Approved { .. } => AuthorityOrigin::Approved,
        // A runtime ontology is connector-owned material, like a pack.
        SchemaSourceOrigin::Pack { .. } | SchemaSourceOrigin::Ontology { .. } => {
            AuthorityOrigin::Pack
        }
        SchemaSourceOrigin::Ingestion { .. } => AuthorityOrigin::Ingestion,
    }
}

/// Build the selection fixture from every ontology document of the composed
/// graph schema sources; each row keeps the origin of its source.
pub fn fixture_from_schema_sources(
    sources: &GraphSchemaSources,
) -> Result<CoverageFixture, String> {
    let mut fixture = CoverageFixture::new();
    for source in sources.core.values().chain(sources.dynamic.values()) {
        let Some(document) = source.ontology_ttl.as_deref() else {
            continue;
        };
        let triples = medulla_rdf::mapping::parse_turtle(document)?;
        fixture = absorb(
            fixture,
            &triples,
            origin_of(&source.origin),
            match &source.origin {
                SchemaSourceOrigin::Pack { connector, .. } => Some(connector.as_str()),
                _ => None,
            },
            source.attached_at_ms,
        );
    }
    Ok(fixture)
}

/// The sources the documents declare connected: a `vg:SourceConnection` with a
/// `vg:MetadataContract` carrying an approved `vg:VirtualMapping`. A connection
/// is named by its foreign catalog name, `dc:identifier`, label, or IRI.
pub fn connected_sources_from_turtle(documents: &[&str]) -> Result<BTreeSet<String>, String> {
    let mut triples = Vec::new();
    for document in documents {
        triples.extend(medulla_rdf::mapping::parse_turtle(document)?);
    }
    Ok(connected_in(&triples, &HashSet::new()))
}

/// [`connected_sources_from_turtle`] of the ontology documents a graph composes.
///
/// An approval counts only from an origin that may state one (MEDULLA-SRC-AUTH-R003.2), and it
/// holds for exactly the mapping, contract and source those origins describe: a statement that
/// any other document adds to one of them ends it (MEDULLA-SRC-AUTH-R003.8).
pub fn connected_sources(sources: &GraphSchemaSources) -> Result<BTreeSet<String>, String> {
    let mut approving = Vec::new();
    let mut others = Vec::new();
    for source in sources.core.values().chain(sources.dynamic.values()) {
        let Some(document) = source.ontology_ttl.as_deref() else {
            continue;
        };
        let parsed = medulla_rdf::mapping::parse_turtle(document)?;
        if source.origin.may_state_approval() {
            approving.extend(parsed);
        } else {
            others.extend(parsed);
        }
    }
    let known: HashSet<&Triple> = approving.iter().collect();
    let added_to = others
        .iter()
        .filter(|triple| !known.contains(triple))
        .filter_map(|triple| match &triple.subject {
            oxrdf::NamedOrBlankNode::NamedNode(node) => Some(node.as_str()),
            // A blank node is local to its document, whatever its label.
            oxrdf::NamedOrBlankNode::BlankNode(_) => None,
        })
        .collect();
    Ok(connected_in(&approving, &added_to))
}

/// Whether a statement was added to `mapping` or to anything its approval covers: its contract,
/// its field pairs, the source of the contract and the endpoint of the source.
fn is_changed(index: &Index, mapping: &str, added_to: &HashSet<&str>) -> bool {
    const COVERED: [&str; 4] = [
        "mapsContract",
        "hasPredicateFieldPair",
        "contractSource",
        "endpointRef",
    ];
    let mut seen = BTreeSet::from([mapping]);
    let mut open = vec![mapping];
    while let Some(subject) = open.pop() {
        if added_to.contains(subject) {
            return true;
        }
        for local in COVERED {
            for object in index.all(subject, &format!("{VG}{local}")) {
                if seen.insert(object) {
                    open.push(object);
                }
            }
        }
    }
    false
}

fn connected_in(triples: &[Triple], added_to: &HashSet<&str>) -> BTreeSet<String> {
    const DC_IDENTIFIER: &str = "http://purl.org/dc/terms/identifier";
    let index = Index::from_triples(triples);
    let mut connected = BTreeSet::new();
    for connection in index.subjects_of_type(&format!("{VG}SourceConnection")) {
        let has_approved_mapping = index
            .subjects_of_type(&format!("{VG}MetadataContract"))
            .into_iter()
            .filter(|contract| index.vg(contract, "contractSource") == Some(connection))
            .any(|contract| {
                index
                    .subjects_of_type(&format!("{VG}VirtualMapping"))
                    .into_iter()
                    .any(|mapping| {
                        index.vg(mapping, "mapsContract") == Some(contract)
                            && index.vg(mapping, "approved") == Some("true")
                            && !is_changed(&index, mapping, added_to)
                    })
            });
        if has_approved_mapping {
            let name = index
                .vg(connection, "foreignSourceName")
                .or_else(|| index.first(connection, DC_IDENTIFIER))
                .map_or_else(|| index.source_name(connection), str::to_string);
            connected.insert(name);
        }
    }
    connected
}

/// The sync roles of every `vg:SourceAuthority` row of the composed graph
/// schema sources that declares a `vg:recordRole` (MEDULLA-SRC-AUTH-R012.6).
/// A row with an unknown role, direction or rule literal is refused, so a
/// sync never runs on a half-read row.
pub fn sync_authorities(sources: &GraphSchemaSources) -> Result<Vec<SyncAuthority>, String> {
    let mut out = Vec::new();
    for source in sources.core.values().chain(sources.dynamic.values()) {
        let Some(document) = source.ontology_ttl.as_deref() else {
            continue;
        };
        // A pack or ingestion row stays a proposal (R003.4): it never steers a sync.
        if matches!(
            origin_of(&source.origin),
            AuthorityOrigin::Pack | AuthorityOrigin::Ingestion
        ) {
            continue;
        }
        let triples = medulla_rdf::mapping::parse_turtle(document)?;
        let index = Index::from_triples(&triples);
        for subject in index.subjects_of_type(&format!("{VG}SourceAuthority")) {
            let Some(role_literal) = index.vg(subject, "recordRole") else {
                continue;
            };
            let (Some(connection), Some(class)) = (
                index.vg(subject, "authoritativeSource"),
                index.vg(subject, "authorityFor"),
            ) else {
                continue;
            };
            let role = RecordRole::parse(role_literal).ok_or_else(|| {
                format!("INVALID_ARGUMENT: authority row {subject} has unknown vg:recordRole {role_literal}")
            })?;
            let direction = match index.vg(subject, "syncDirection") {
                Some(literal) => Some(SyncDirection::parse(literal).ok_or_else(|| {
                    format!("INVALID_ARGUMENT: authority row {subject} has unknown vg:syncDirection {literal}")
                })?),
                None => None,
            };
            let conflict_rule = match index.vg(subject, "conflictRule") {
                Some(literal) => {
                    crate::source_sync::ConflictRule::parse(literal).ok_or_else(|| {
                        format!("INVALID_ARGUMENT: authority row {subject} has unknown vg:conflictRule {literal}")
                    })?;
                    Some(literal.to_string())
                }
                None => None,
            };
            out.push(SyncAuthority {
                row: subject.to_string(),
                connection: connection.to_string(),
                class: class.to_string(),
                role,
                direction,
                conflict_rule,
                deploy_operation: index.vg(subject, "deployOperation").map(str::to_string),
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_graph_schema_sources::GraphSchemaSource;
    use std::sync::Arc;

    const DOC: &str = r#"
@prefix vg: <https://knuckles-team.github.io/ontology/virtual-graph#> .
@prefix ex: <urn:eg:fixture:roles:> .
ex:live a vg:SourceConnection ; vg:foreignSourceName "live-mcp" ; vg:sourceRole "live_truth" .
ex:hist a vg:SourceConnection ; vg:foreignSourceName "hist-mcp" ; vg:sourceRole "historical_context" .
ex:idea a vg:SourceConnection ; vg:foreignSourceName "idea-mcp" ; vg:sourceRole "inspiration" .
ex:none a vg:SourceConnection ; vg:foreignSourceName "none-mcp" .
"#;

    // spec: MEDULLA-SRC-AUTH-R010.3
    #[test]
    fn roles_read_from_schema_sources() {
        let source =
            GraphSchemaSource::new(SchemaSourceOrigin::Operator, None, Some(Arc::from(DOC)), 1)
                .unwrap();
        let mut dynamic = BTreeMap::new();
        dynamic.insert("operator".to_string(), source);
        let sources = GraphSchemaSources::with_dynamic(dynamic).unwrap();
        let fixture = fixture_from_schema_sources(&sources).unwrap();
        assert_eq!(fixture.role("live-mcp"), SourceRole::LiveTruth);
        assert_eq!(fixture.role("hist-mcp"), SourceRole::HistoricalContext);
        assert_eq!(fixture.role("idea-mcp"), SourceRole::Inspiration);
        assert_eq!(
            fixture.role("none-mcp"),
            SourceRole::LiveTruth,
            "an undeclared role reads as the default"
        );
        let closed: Vec<String> = [
            SourceRole::LiveTruth,
            SourceRole::HistoricalContext,
            SourceRole::Inspiration,
        ]
        .iter()
        .map(|role| {
            serde_json::to_value(role)
                .unwrap()
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
        assert_eq!(
            closed,
            medulla_graph_schema_sources::SOURCE_ROLE_VALUES.to_vec(),
            "the attach-time role set is the engine's role set"
        );
    }

    // spec: MEDULLA-SRC-AUTH-R004.5.1
    #[test]
    fn an_anonymous_subclass_axiom_is_not_a_class() {
        let doc = r#"
@prefix ex: <urn:eg:fixture:anon:> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
ex:Named a owl:Class .
ex:Named rdfs:subClassOf [ a owl:Restriction ; owl:onProperty ex:p ] .
ex:Other rdfs:subClassOf ex:Named .
"#;
        let source =
            GraphSchemaSource::new(SchemaSourceOrigin::Operator, None, Some(Arc::from(doc)), 1)
                .unwrap();
        let mut dynamic = BTreeMap::new();
        dynamic.insert("operator".to_string(), source);
        let sources = GraphSchemaSources::with_dynamic(dynamic).unwrap();
        let fixture = fixture_from_schema_sources(&sources).unwrap();
        let classes = fixture.class_names();
        assert!(classes.contains("urn:eg:fixture:anon:Named"));
        assert!(classes.contains("urn:eg:fixture:anon:Other"));
        assert!(
            !classes.iter().any(|class| class.starts_with("_:")),
            "an anonymous subclass axiom leaked its scoped label as a class: {classes:?}"
        );
    }

    // spec: MEDULLA-SRC-AUTH-R003.2
    #[test]
    fn an_approval_counts_only_from_an_origin_that_may_state_one() {
        let document = r#"
@prefix vg: <https://knuckles-team.github.io/ontology/virtual-graph#> .
@prefix k: <urn:t:> .
k:a a vg:SourceConnection ; vg:foreignSourceName "a" .
k:c a vg:MetadataContract ; vg:contractSource k:a .
k:m a vg:VirtualMapping ; vg:mapsContract k:c ; vg:approved true .
"#;
        let of = |origin: SchemaSourceOrigin| {
            let source =
                GraphSchemaSource::new(origin, None, Some(Arc::from(document)), 1).unwrap();
            // Put in place directly: an attach refuses the claim before anyone reads it.
            let mut sources = GraphSchemaSources::default();
            sources.dynamic.insert("one".to_string(), source);
            connected_sources(&sources).unwrap()
        };
        assert_eq!(of(SchemaSourceOrigin::Operator).len(), 1);
        assert!(of(SchemaSourceOrigin::Pack {
            connector: "a".to_string(),
            record_id: "r".to_string(),
            tenant: None,
        })
        .is_empty());
    }

    // spec: MEDULLA-SRC-AUTH-R003.8
    #[test]
    fn an_approval_holds_for_exactly_what_the_operator_approved() {
        const HEAD: &str =
            "@prefix vg: <https://knuckles-team.github.io/ontology/virtual-graph#> .\n\
             @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n@prefix k: <urn:t:> .\n";
        const APPROVED: &str = "k:a a vg:SourceConnection ; vg:foreignSourceName \"a\" ; vg:endpointRef k:e .\n\
             k:c a vg:MetadataContract ; vg:contractSource k:a .\n\
             k:e vg:url \"https://a.example\" .\n\
             k:f vg:field \"title\" .\n\
             k:m a vg:VirtualMapping ; vg:mapsContract k:c ; vg:hasPredicateFieldPair k:f ; vg:approved true .";
        let connected = |operator: &str, pack: &str| {
            let mut sources = GraphSchemaSources::default();
            for (id, origin, text) in [
                ("operator", SchemaSourceOrigin::Operator, operator),
                (
                    // Sorts before the operator's: the order of the sources is no protection.
                    "a-pack",
                    SchemaSourceOrigin::Pack {
                        connector: "a".to_string(),
                        record_id: "r".to_string(),
                        tenant: None,
                    },
                    pack,
                ),
            ] {
                let document: Arc<str> = Arc::from(format!("{HEAD}{text}"));
                let source = GraphSchemaSource::new(origin, None, Some(document), 1).unwrap();
                sources.dynamic.insert(id.to_string(), source);
            }
            connected_sources(&sources)
                .unwrap()
                .into_iter()
                .collect::<Vec<_>>()
        };
        for (case, pack) in [
            ("nothing about it", "k:x a vg:MetadataContract ."),
            (
                "the same statements again",
                "k:c a vg:MetadataContract ; vg:contractSource k:a .",
            ),
            (
                "a blank node with a label of its own",
                "_:m vg:mapsContract k:x .",
            ),
        ] {
            assert_eq!(connected(APPROVED, pack), ["a"], "{case}");
        }
        let own = "k:b a vg:SourceConnection ; vg:foreignSourceName \"b\" .\n\
             k:d a vg:MetadataContract ; vg:contractSource k:b .\n";
        for (case, pack) in [
            (
                "a second contract",
                format!("{own}k:m vg:mapsContract k:d ."),
            ),
            (
                "a second source",
                format!("{own}k:c vg:contractSource k:b ."),
            ),
            (
                "another name",
                "k:a vg:foreignSourceName \"b\" .".to_string(),
            ),
            ("a label", "k:a rdfs:label \"b\" .".to_string()),
            ("another field", "k:f vg:field \"secret\" .".to_string()),
            (
                "another endpoint",
                "k:e vg:url \"https://b.example\" .".to_string(),
            ),
        ] {
            assert!(connected(APPROVED, &pack).is_empty(), "{case}");
        }
        // The operator approved a mapping and named neither its contract nor its source.
        let mapping_only = "k:m a vg:VirtualMapping ; vg:approved true .";
        let pack = format!("{own}k:m vg:mapsContract k:d .");
        assert!(connected(mapping_only, &pack).is_empty());
        // A contract the operator's document names and only the pack describes.
        let contract_open = "k:m a vg:VirtualMapping ; vg:mapsContract k:d ; vg:approved true .";
        assert!(connected(contract_open, own).is_empty());
    }
}
