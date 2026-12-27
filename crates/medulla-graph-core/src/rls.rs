//! Row-level security vocabulary (CONCEPT:MEDULLA-KG.sharding.row-level-security): the
//! reserved RLS property keys, a row's decoded [`RowVisibility`] and the
//! [`row_visibility`] parser. The graph core's row-visibility index and the isolation
//! layer's row filter both read these, so they sit below both.

/// Per-row owner/visibility derived from a node's property blob (CONCEPT:MEDULLA-KG.sharding.row-level-security).
/// The reserved property keys (`_owner` / `_visibility` / `_grants`) form this
/// crate's own native RLS convention, enforced by [`IsolationLayer::filter_view`].
///
/// **BUG-052 / GOC-61 read-both compatibility.** `agent-utilities`' independent
/// governed-write chokepoint (`knowledge_graph/core/tenant_sharing.py`) stamps a
/// DIFFERENTLY-NAMED but semantically equivalent pair — `_owner_id` (owner) and
/// `_shared_scope` (`private`/`org`/`commons`, superset of this crate's binary
/// `_visibility`) — and is, in practice, the authority that decides ownership for
/// virtually all traffic that reaches the engine through `agent-utilities` (that
/// caller's connection is provisioned as `AgentRole::System`, which bypasses
/// `can_see_row` before a single row is inspected — see
/// `plans/graph-os-completion-program/decisions/GOC-61-ownership-property-convention.md`
/// for the full analysis of which layer actually decides a live access). Any
/// caller that reaches THIS engine directly — Bolt/pgwire/mysql-wire/GraphQL/
/// SPARQL/AMQP/MQTT/STOMP, none of which route through `tenant_sharing.py` — sees
/// ONLY this crate's own `row_visibility` decision, so a node `agent-utilities`
/// stamped `_owner_id`/`_shared_scope='private'` was, before this change,
/// invisible to `can_see_row` as an *owner* row and fell through to the
/// untagged/tagged-public branches instead — a real, not cosmetic, visibility gap
/// for any direct caller. `row_visibility` below now falls back to `_owner_id`/
/// `_shared_scope` whenever `_owner`/`_visibility` are absent, so a node tagged by
/// EITHER convention resolves to the same [`RowVisibility`] regardless of which
/// wire path reads it. This is READ-ONLY compatibility: nothing in this crate
/// writes `_owner`/`_visibility`/`_grants` in production (grep-confirmed — every
/// production write path that could stamp RLS properties is `agent-utilities`',
/// which already writes only `_owner_id`/`_shared_scope`), so there is no
/// persisted-format migration here, and the two decision records intentionally
/// name `_owner_id`/`_shared_scope` the canonical convention going forward — this
/// crate's own `_owner`/`_visibility`/`_grants` constants stay as a read-side
/// fallback for any pre-existing/direct-write data, not the preferred write shape.
#[cfg(feature = "security")]
#[derive(Debug, Clone, Default)]
pub struct RowVisibility {
    /// Owning agent_id (`_owner`, falling back to `_owner_id`); `None` requires
    /// both [`Self::tagged`] and [`Self::public`] under the default-deny posture.
    pub owner: Option<String>,
    /// `true` when visible beyond the owner alone. Derived from `_visibility`
    /// (absent-or-`"public"` ⇒ true, `"private"` ⇒ false) when present; else from
    /// `_shared_scope` (`"org"`/`"commons"` ⇒ true, `"private"` ⇒ false) when
    /// present; else `true` (the pre-existing bare-absent default).
    ///
    /// **BUG-064 trust boundary.** A `_visibility='public'` reading is NOT
    /// taken at face value when it cannot legitimately have been written: a
    /// row also carrying `_owner_id`/`_shared_scope` defers to that
    /// convention's own value instead (only it has a known production
    /// writer), and a fully unowned row treats a bare
    /// `_visibility` tag alone as uncorroborated. See [`row_visibility`]'s
    /// doc comment for the full incident this closes.
    pub public: bool,
    /// The readers the row names ([`named_readers`]): agent ids, or `team:<name>`. A row that
    /// names readers is not [`Self::public`] through its scope or for lack of one.
    pub grants: Vec<String>,
    /// Whether this row carried ANY explicit RLS metadata at all, under EITHER
    /// convention — i.e. the decoded property blob contained at least one of
    /// `_owner` / `_visibility` / `_grants` / `_owner_id` / `_shared_scope`.
    /// `false` for an undecodable blob OR a blob that decoded fine but declares
    /// none of the five keys. Untagged rows fail the default-deny decision.
    pub tagged: bool,
    /// A18 TBox/ABox RLS distinction: `true` when the row's property blob
    /// carries [`RLS_SCHEMA_KEY`] — an OWL/RDFS axiom/class/property-definition
    /// node stamped by `medulla_rdf`'s lowering, structurally, never a name
    /// convention. [`IsolationLayer::can_see_row`] treats a schema row as
    /// visible regardless of `owner`/`public`/`tagged`/`grants` — see
    /// [`RLS_SCHEMA_KEY`]'s doc comment for the full ABox/TBox reasoning and
    /// why graph-level ACL (unaffected by this field) remains the real gate.
    /// An ABox row (`schema: false`, the default) is completely unaffected:
    /// default-deny applies exactly as it did before this field existed.
    pub schema: bool,
}

/// Reserved RLS property keys (this crate's own native convention).
pub const RLS_OWNER_KEY: &str = "_owner";

#[cfg(feature = "security")]
pub const RLS_VISIBILITY_KEY: &str = "_visibility";

pub const RLS_GRANTS_KEY: &str = "_grants";

/// The row key that says what a name in [`RLS_GRANTS_KEY`] may do besides reading the row: a map
/// from the name to the stored form of a [`GrantRight`] (MEDULLA-IDENTITY-R760.35).
pub const RLS_GRANT_RIGHTS_KEY: &str = "_grant_rights";

/// What a name in `_grants` may do with the row, each step including the ones before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GrantRight {
    /// Read the row. This holds for a name without a stated right, too.
    Read,
    /// Change the row, its links and its vector. Whose it is and who shares it stay as they are.
    Write,
    /// Remove the row, too: the right of a team whose member wrote the row for it.
    WriteAndRemove,
}

impl GrantRight {
    /// The stored spelling.
    pub fn stored(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::WriteAndRemove => "write_and_remove",
        }
    }

    /// The right a stored spelling names.
    pub fn from_stored(stored: &str) -> Option<Self> {
        [Self::Read, Self::Write, Self::WriteAndRemove]
            .into_iter()
            .find(|right| right.stored() == stored)
    }

    /// The right the stored `row` states for `name`. What is not stated or can not be read gives
    /// reading only.
    pub fn of(row: &serde_json::Map<String, serde_json::Value>, name: &str) -> Self {
        row.get(RLS_GRANT_RIGHTS_KEY)
            .and_then(|rights| rights.get(name)?.as_str())
            .and_then(Self::from_stored)
            .unwrap_or(Self::Read)
    }
}

/// The name in [`RLS_GRANT_RIGHTS_KEY`] that stands for everybody a row without named readers is
/// open to (MEDULLA-IDENTITY-R760.45).
pub const EVERY_READER: &str = "*";

/// Refuse a row whose stated rights can not be read: each is one of the closed list and belongs to
/// a name the row is shared with. A row without named readers states at most what everybody it is
/// open to may do, and that is never to remove it.
pub fn refuse_unreadable_rights(
    row: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    use serde_json::Value;
    let rights = match row.get(RLS_GRANT_RIGHTS_KEY) {
        None | Some(Value::Null) => return Ok(()),
        Some(rights) => rights,
    };
    let names = named_readers(row.get(RLS_GRANTS_KEY));
    let readable = rights.as_object().is_some_and(|rights| {
        rights.iter().all(|(name, right)| {
            let right = right.as_str().and_then(GrantRight::from_stored);
            match &names {
                Some(names) => names.contains(name) && right.is_some(),
                None => {
                    name == EVERY_READER
                        && matches!(right, Some(GrantRight::Read | GrantRight::Write))
                }
            }
        })
    });
    if readable {
        Ok(())
    } else {
        Err(
            "INVALID_ARGUMENT: '_grant_rights' states read, write or write_and_remove for names \
             in '_grants', and read or write for '*' where the row names no reader"
                .to_string(),
        )
    }
}

/// `agent-utilities`' `tenant_sharing.py` convention (BUG-052 / GOC-61
/// read-both compatibility — see [`RowVisibility`]'s doc comment). Named
/// canonical going forward by
/// `decisions/GOC-61-ownership-property-convention.md`; read here as a
/// fallback, never written by this crate.
pub const RLS_OWNER_ID_KEY: &str = "_owner_id";

#[cfg(feature = "security")]
pub const RLS_SHARED_SCOPE_KEY: &str = "_shared_scope";

/// Reserved node-property key marking a row as ontology SCHEMA (TBox) rather
/// than instance data (ABox) — CONCEPT:MEDULLA-KG.sharding.row-level-security, A18 TBox/ABox RLS
/// distinction.
///
/// Row-level default-deny ([`IsolationLayer::can_see_row`]) exists to protect
/// ABox rows — a row ABOUT someone/something whose owner should control its
/// visibility. An OWL axiom / class / property-definition node is SCHEMA, not
/// a row about anyone; applying row-level default-deny to it is a category
/// error, and doing so made an entire graph's schema invisible to every
/// non-`System` actor (see `tests/pgwire_roundtrip.rs::wire_reason_iri_bridges_string_typed_node`).
/// Schema is already protected at the correct granularity by GRAPH-level ACL
/// (`server::access::check_graph_access`, enforced upstream of every read
/// that reaches row filtering, UNCHANGED by this key's existence): if a
/// caller may read the graph at all, it may see the graph's schema; if it may
/// not, [`IsolationLayer::filter_view`] is never reached for that caller in
/// the first place.
///
/// This key is stamped ONLY by the RDF/OWL lowering layer (`medulla_rdf::mapping`,
/// `medulla_rdf::update`) on a node that is STRUCTURALLY a class/property/axiom
/// reference — the subject or object of a recognized RDFS/OWL schema
/// predicate (`rdfs:subClassOf`, `owl:equivalentClass`, `owl:onProperty`, …),
/// or the subject of an explicit `rdf:type owl:Class`/`rdfs:Class`/
/// `owl:ObjectProperty`/… declaration — NEVER a name convention on the node
/// id. `medulla-core` deliberately does not know RDF/OWL vocabulary (`medulla-rdf`
/// depends on `medulla-core`, not the reverse); this crate only trusts this ONE
/// narrow, explicit marker set by the layer that DOES know the vocabulary,
/// and does nothing to widen visibility for any row that lacks it — an
/// untagged ABox row is denied exactly as it was before this key existed.
///
/// Deliberately NOT gated on feature `security` (unlike the other `RLS_*_KEY`
/// constants below) — `medulla-rdf`'s lowering (feature `rdf`, which does not
/// itself depend on `medulla-core/security`) must be able to name this key
/// whenever RDF/OWL lowering compiles at all, independent of whether THIS
/// build additionally happens to enable row-level enforcement. Only the
/// constant is unconditional; every place that INTERPRETS it
/// ([`RowVisibility`], [`row_visibility`], [`IsolationLayer::can_see_row`])
/// stays exactly as gated as it always was.
pub const RLS_SCHEMA_KEY: &str = "_schema";

/// The readers a stored `_grants` value names: a list of names, or one text with commas.
///
/// `None` when the row names no list (no key, or null). A list without a name and a value that
/// cannot be read are `Some` and empty: such a row is shared with nobody.
pub fn named_readers(stored: Option<&serde_json::Value>) -> Option<Vec<String>> {
    use serde_json::Value;
    match stored? {
        Value::Null => None,
        Value::String(names) => Some(
            names
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .collect(),
        ),
        Value::Array(names) => {
            let read: Option<Vec<String>> = names
                .iter()
                .map(|name| name.as_str().map(str::to_string))
                .collect();
            Some(read.unwrap_or_default())
        }
        _ => Some(Vec::new()),
    }
}

/// Parse a node's msgpack property blob into its [`RowVisibility`].
///
/// A blob that cannot be decoded as a string-keyed map, or that declares none of
/// the RLS keys (under EITHER naming convention — see [`RowVisibility`]), yields
/// `tagged = false` and is denied. Explicit ownership, visibility, and grants
/// remain the only row authorization inputs.
#[cfg(feature = "security")]
pub fn row_visibility(blob: &[u8]) -> RowVisibility {
    use serde_json::Value;
    let map: std::collections::BTreeMap<String, Value> =
        match medulla_types::msgpack::decode_bounded(
            blob,
            medulla_types::msgpack::MsgpackLimits::new(
                medulla_types::msgpack::MAX_PROPERTY_BYTES,
                medulla_types::msgpack::MAX_PROPERTY_ITEMS,
                medulla_types::msgpack::DEFAULT_MAX_DEPTH,
            ),
        ) {
            Ok(m) => m,
            // Nobody can say whose such a row is, so no field of the answer opens it.
            Err(_) => {
                return RowVisibility {
                    public: false,
                    ..RowVisibility::default_public()
                }
            }
        };
    // A redacted row in a copy made for one reader: its visibility was decided when the copy
    // was made, and the notice holds no content.
    if is_redaction_notice(&map) {
        return RowVisibility {
            tagged: true,
            ..RowVisibility::default_public()
        };
    }
    let owner = map
        .get(RLS_OWNER_KEY)
        .or_else(|| map.get(RLS_OWNER_ID_KEY))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    // BUG-064: whether an au (`tenant_sharing.py`) convention key is present
    // on this row at all — `_owner_id` or `_shared_scope`. Used below to
    // decide how much to trust a native `_visibility` key on the SAME row.
    let au_tagged = map.contains_key(RLS_OWNER_ID_KEY) || map.contains_key(RLS_SHARED_SCOPE_KEY);
    let named = named_readers(map.get(RLS_GRANTS_KEY));
    // A row that names its readers is shared with them and nobody else, whatever its scope.
    let shared_scope_public = map
        .get(RLS_SHARED_SCOPE_KEY)
        .and_then(|v| v.as_str())
        .map(|v| {
            named.is_none() && (v.eq_ignore_ascii_case("org") || v.eq_ignore_ascii_case("commons"))
        });
    let public = match map.get(RLS_VISIBILITY_KEY).and_then(|v| v.as_str()) {
        Some(v) => {
            let native_public = !v.eq_ignore_ascii_case("private");
            // BUG-064: no writer of the platform sets the native `_visibility` key, so a bulk
            // write of it must not open owned or untagged rows. `_visibility='public'` is
            // trusted only when there is a
            // legitimate story for how it could have been written:
            // * a row also tagged by the au convention (`_owner_id` /
            //   `_shared_scope`) is decided by THAT convention's own
            //   `_shared_scope` instead — the one write chokepoint proven to
            //   write these keys in production (`tenant_sharing.stamp_ownership`).
            //   A `_visibility` key can only have arrived out-of-band on
            //   such a row.
            // * a row with NO owner at all has no
            //   tenant/ACL context establishing WHO decided it should be
            //   public, so a bare tag alone is not corroboration — see the
            //   BUG-064 disposition: "a bare `_visibility='public'` with no
            //   real owner/tenant must not by itself grant a non-System
            //   caller anything".
            // A genuinely NATIVE `_owner`-tagged row (no au tagging) keeps
            // trusting `_visibility` as before: the incident's writer never
            // sets `_owner`, so that combination cannot be its output, and
            // this is the only pre-existing "owner marks own row public"
            // path this crate itself ever exercises.
            // `_visibility='private'` is always honored outright — fewer
            // false grants is the safe direction and needs no override.
            //
            // BUG-193 follow-up (found during review, before landing —
            // `bug193_stamped_visibility_interaction` pins it): the
            // `unwrap_or` default below only fires when `_shared_scope` is
            // ABSENT (`shared_scope_public == None`) despite `au_tagged`
            // being true via `_owner_id` alone. Before BUG-193, that
            // combination could not occur in production: the only known
            // `_owner_id` writer (`tenant_sharing.stamp_ownership`) ALWAYS
            // sets `_shared_scope` in the same write (§7 of
            // `decisions/GOC-61-ownership-property-convention.md` measures
            // this as a live invariant — 24,414/24,414). `unwrap_or(false)`
            // was therefore a defensive default for a combination that
            // "shouldn't happen" for that population, not a load-bearing
            // decision. BUG-193's own write-side stamp
            // (`stamp_owner_id_if_absent`) breaks that invariant on
            // purpose: it stamps `_owner_id` from the caller's identity but
            // deliberately never invents a `_shared_scope` (visibility
            // breadth is caller-supplied content, not an identity fact the
            // stamp has authority to invent — see that fn's doc). So a
            // native caller who explicitly writes `_visibility: "public"`
            // with no ownership key of their own now ALSO ends up
            // `au_tagged` (via the stamp) with `_shared_scope` still
            // absent — and `unwrap_or(false)` would silently downgrade
            // their explicit "public" declaration to visible-to-owner-only
            // for every other caller, a real regression this exact edit
            // closes. `unwrap_or(native_public)` instead: when there is no
            // au `_shared_scope` to contradict it, trust the row's own
            // explicit native `_visibility` value — exactly the same
            // "trust the caller's stated visibility absent a corroborating,
            // more-authoritative signal" posture the `None` arm below
            // already takes for a row with no `_visibility` key at all.
            // Does NOT reopen BUG-064: every BUG-064 incident row has
            // `_owner_id IS NULL` (confirmed live, `decisions/
            // GOC-61-ownership-property-convention.md` §7 and
            // `BUG-LEDGER.md#BUG-064`), so `au_tagged` is `false` for that
            // population — it never reaches this branch at all and keeps
            // hitting the `owner.is_none()` branch below unchanged
            // (`unowned_bare_visibility_tag_alone_is_no_longer_trusted`
            // pins that). And whenever `_shared_scope` IS present (the
            // ordinary au-mediated-write shape), `shared_scope_public` is
            // `Some(..)` and this default is never consulted — the
            // `au_shared_scope_private_still_overrides_a_conflicting_
            // native_public_tag` test pins that a real, explicit
            // `_shared_scope: private` still wins over a conflicting native
            // tag, unaffected by this change.
            if native_public && au_tagged {
                shared_scope_public.unwrap_or(native_public)
            } else if native_public && owner.is_none() {
                // Its names, if it has any, are admitted by `grants`.
                false
            } else {
                native_public
            }
        }
        // `tenant_sharing.SCOPE_ORG`/`SCOPE_COMMONS` — visible beyond the
        // owner (tenant/graph-level isolation already happened upstream of
        // this row, at graph selection, so "org" here correctly maps to
        // "public within this graph" exactly as `visibility_predicate`
        // treats it). `SCOPE_PRIVATE` ⇒ false. Absent ⇒ public, unless the row
        // names its readers.
        None => shared_scope_public.unwrap_or(named.is_none()),
    };
    let grants = named.unwrap_or_default();
    let tagged = map.contains_key(RLS_OWNER_KEY)
        || map.contains_key(RLS_VISIBILITY_KEY)
        || map.contains_key(RLS_GRANTS_KEY)
        || map.contains_key(RLS_OWNER_ID_KEY)
        || map.contains_key(RLS_SHARED_SCOPE_KEY);
    // A18: schema (TBox) is a SEPARATE dimension from the owner/visibility/
    // grants tagging above — an axiom node is neither owned nor "tagged
    // public" in the ABox sense, it is simply not a row RLS should be
    // deciding at all. See `RLS_SCHEMA_KEY` for the full reasoning.
    //
    // BUG A3 (2026-08-12): `schema` is UNCONDITIONALLY `false` here, never
    // decoded from the blob. It used to read a `_schema: true` property this
    // crate stamped once (`medulla_rdf`'s lowering) and never cleared on axiom
    // deletion, so an IRI once used as a schema term stayed schema-visible
    // forever, even after being repurposed as an ordinary ABox individual.
    // Schema-ness is now DERIVED from `GraphCore::schema_refs` (a live
    // reverse index: `iri -> count of live schema-defining triples`),
    // consulted by node id, not decoded from this function's blob-only
    // input. A caller with a live snapshot must set `.schema` on the
    // returned value itself — see `IsolationLayer::filter_view` (the bulk
    // row-filtering path, via `GraphView::schema_node_ids`) and
    // `GraphReadAuthority::can_see_node` (the single-row fallback, via
    // `GraphCore::is_schema_node`) for the two call sites that do.
    let schema = false;
    RowVisibility {
        owner,
        public,
        grants,
        tagged,
        schema,
    }
}

#[cfg(feature = "security")]
impl RowVisibility {
    /// `pub(crate)` (not private) so `crate::graph`'s row-visibility-index
    /// maintenance (`GraphCore::visibility_index_set`, perf/row-visibility-index)
    /// can produce the IDENTICAL fallback value `can_see_node` used to compute
    /// inline for a node with no property blob at all, before that index existed.
    pub fn default_public() -> Self {
        RowVisibility {
            owner: None,
            public: true,
            grants: Vec::new(),
            tagged: false,
            schema: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Source access gate (MEDULLA-IDENTITY-R706)
// ---------------------------------------------------------------------------

/// Node property: whether a source record is readable by everyone the row-level rules admit.
pub const SOURCE_ACCESS_PUBLIC_KEY: &str = "source_access_public";
/// Node property: principals, role names and `group:<id>` references that may read the record.
pub const SOURCE_ACCESS_READ_ROLES_KEY: &str = "source_access_read_roles";
/// Node property: the record's classification (`public`, `internal`, `confidential`, `restricted`).
pub const SOURCE_CLASSIFICATION_KEY: &str = "source_classification";
/// Node property: when the record's access was last synced, in milliseconds.
pub const SOURCE_ACL_SYNCED_KEY: &str = "acl_synced_at_ms";
/// Prefix that marks a group reference inside `source_access_read_roles`.
pub const SOURCE_GROUP_REF_PREFIX: &str = "group:";
/// Prefix of the node id of a source group.
pub const SOURCE_GROUP_NODE_PREFIX: &str = "source_group:";

/// The label of a link between two tenants, which widens what the first one reads.
pub const TENANT_PARENT_LABEL: &str = "TenantParent";

/// Whether the row `id` stored as `blob` gives rights on other rows: a source group, or a row that
/// names a stewardship assignment or a link between tenants. Such a row counts only as long as the graph has it, also for a
/// request that reads an older image (MEDULLA-DURABLE-KERNEL-R064.10).
pub fn gives_rights(id: &str, blob: &[u8]) -> bool {
    use medulla_catalog_source_types::stewardship::ASSIGNMENT_LABEL;
    id.starts_with(SOURCE_GROUP_NODE_PREFIX)
        || [ASSIGNMENT_LABEL, TENANT_PARENT_LABEL]
            .iter()
            .any(|label| memchr::memmem::find(blob, label.as_bytes()).is_some())
}

/// The registry default of knob `ingest.acl_stale_after_s`, used only where no loader ran.
const DEFAULT_SOURCE_ACL_STALE_AFTER_S: u64 = 3_600;

static SOURCE_ACL_STALE_AFTER_S: std::sync::OnceLock<u64> = std::sync::OnceLock::new();

/// Hand the startup-resolved value of knob `ingest.acl_stale_after_s` to the read gate;
/// the first install wins.
pub fn install_source_acl_stale_after_s(seconds: u64) {
    let _ = SOURCE_ACL_STALE_AFTER_S.set(seconds);
}

/// The resolved staleness bound in seconds.
pub fn source_acl_stale_after_s() -> u64 {
    SOURCE_ACL_STALE_AFTER_S
        .get()
        .copied()
        .unwrap_or(DEFAULT_SOURCE_ACL_STALE_AFTER_S)
}

/// The node key that holds the markings a promoted classification claim stamped
/// (MEDULLA-TYPED-PACKS-R652.3).
pub const MARKINGS_KEY: &str = "_markings";
/// The node key that holds the markings a connector sent with a source record.
pub const SOURCE_ACCESS_MARKINGS_KEY: &str = "source_access_markings";
/// The keys of a stored row that say whose it is, who wrote it and who may read it. A write in a language
/// that has no word for them, and a save of a memory document, leaves them as they are.
pub const HELD_KEYS: [&str; 14] = [
    "_owner_id",
    "_owner",
    "_shared_scope",
    "_grants",
    RLS_GRANT_RIGHTS_KEY,
    "_visibility",
    medulla_types::tenant_identity::NODE_TENANT_PROPERTY,
    MARKINGS_KEY,
    SOURCE_ACCESS_MARKINGS_KEY,
    AUTHOR_KIND_KEY,
    AUTHOR_AGENT_KEY,
    AUTHOR_RUN_KEY,
    AUTHOR_STATED_KEY,
    KEPT_FOR_KEY,
];
/// The property a redacted node keeps in place of its stored properties.
pub const REDACTED_KEY: &str = "_redacted";
/// The property of a redacted node that names the markings the reader lacks.
pub const MISSING_MARKINGS_KEY: &str = "_missing_markings";
/// The property of a redacted node whose stored markings can not be read.
pub const MARKINGS_UNREADABLE_KEY: &str = "_markings_unreadable";

/// The scope prefix that grants one marking to a caller: a scope `marking:<name>`
/// grants the marking `<name>`. A wildcard scope grants none, so a marking is
/// always an explicit grant.
pub const MARKING_SCOPE_PREFIX: &str = "marking:";

/// The markings a verified request holds by its scopes: one per scope `marking:<name>`.
pub fn markings_of_scopes(scopes: &[String]) -> std::collections::BTreeSet<String> {
    scopes
        .iter()
        .filter_map(|scope| scope.strip_prefix(MARKING_SCOPE_PREFIX))
        .map(str::to_owned)
        .collect()
}

/// The markings a reader must hold to read the content of one row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequiredMarkings {
    /// The union of the markings of a claim and of a connector; empty for an unmarked row.
    Names(std::collections::BTreeSet<String>),
    /// The row states markings in a form that is not a list of names. Nobody holds them.
    Unreadable,
}

/// The markings of a stored row. A key that is absent or an empty list requires nothing; any
/// other value than a list of names closes the row for everyone.
pub fn required_markings(blob: &[u8]) -> RequiredMarkings {
    use serde_json::Value;
    let named = |key: &str| {
        blob.windows(key.len())
            .any(|window| window == key.as_bytes())
    };
    let mut names = std::collections::BTreeSet::new();
    if !named(MARKINGS_KEY) && !named(SOURCE_ACCESS_MARKINGS_KEY) {
        return RequiredMarkings::Names(names);
    }
    let Ok(row) = medulla_types::msgpack::decode_bounded::<std::collections::BTreeMap<String, Value>>(
        blob,
        medulla_types::msgpack::MsgpackLimits::new(
            medulla_types::msgpack::MAX_PROPERTY_BYTES,
            medulla_types::msgpack::MAX_PROPERTY_ITEMS,
            medulla_types::msgpack::DEFAULT_MAX_DEPTH,
        ),
    ) else {
        return RequiredMarkings::Unreadable;
    };
    for value in [MARKINGS_KEY, SOURCE_ACCESS_MARKINGS_KEY]
        .iter()
        .filter_map(|key| row.get(*key))
    {
        let Some(entries) = value.as_array() else {
            return RequiredMarkings::Unreadable;
        };
        for entry in entries {
            match entry.as_str() {
                Some(name) if !name.trim().is_empty() => names.insert(name.to_string()),
                _ => return RequiredMarkings::Unreadable,
            };
        }
    }
    RequiredMarkings::Names(names)
}

/// Whether `blob` is the notice a reader gets in place of a row whose markings it lacks. Such a
/// row is there, and it is no hit of a search.
pub fn is_withheld(blob: &[u8]) -> bool {
    blob.windows(REDACTED_KEY.len())
        .any(|window| window == REDACTED_KEY.as_bytes())
        && medulla_types::msgpack::decode_property_object(blob)
            .is_ok_and(|row| is_redaction_notice(&row.into_iter().collect()))
}

/// Whether `row` is what a reader without the markings gets: the notice and nothing else.
fn is_redaction_notice(row: &std::collections::BTreeMap<String, serde_json::Value>) -> bool {
    row.get(REDACTED_KEY) == Some(&serde_json::Value::Bool(true))
        && row.keys().all(|key| {
            [REDACTED_KEY, MISSING_MARKINGS_KEY, MARKINGS_UNREADABLE_KEY].contains(&key.as_str())
        })
}

/// The source access properties of one record node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceAccess {
    pub public: bool,
    pub read_roles: Vec<String>,
    /// The classification is `restricted` or `confidential`: a stale ACL fails closed.
    pub fail_closed_when_stale: bool,
    pub acl_synced_at_ms: Option<u64>,
    /// Who first brought the record in: the groups of this identity count for it.
    pub brought_in_by: Option<String>,
}

/// The property of a row of an ingest that names the identity which first brought it in. Only
/// the ingest writes it, and it opens the row to no reader (MEDULLA-IDENTITY-R944).
pub const BROUGHT_IN_BY_KEY: &str = "_brought_in_by";

/// The row keys whose change is a change of access: every key the row rule reads.
pub const ACCESS_KEYS: [&str; 6] = [
    "_owner_id",
    "_owner",
    "_shared_scope",
    "_grants",
    RLS_GRANT_RIGHTS_KEY,
    "_visibility",
];

/// Give `written` the access keys of the row `stored` that it replaces, for an operation of the
/// engine that builds a stored record anew. A key it names itself stays as written.
pub fn carry_access(
    stored: Option<&[u8]>,
    written: &mut serde_json::Map<String, serde_json::Value>,
) {
    let Some(row) = stored.and_then(|row| medulla_types::msgpack::decode_property_object(row).ok())
    else {
        return;
    };
    for key in ACCESS_KEYS.into_iter().chain([KEPT_FOR_KEY]) {
        if let Some(value) = row.get(key) {
            written.entry(key).or_insert_with(|| value.clone());
        }
    }
}

/// The property of a record the engine keeps for a conversation: a participant, the membership edge
/// to it, a memory scope, an observation setting, a derivation checkpoint. Only the operation that
/// keeps the record writes it, and a record without it counts for nothing
/// (MEDULLA-IDENTITY-R760.18).
pub const ENGINE_RECORD_KEY: &str = "_engine_record";

/// The author of a memory beside its owner: the kind, the agent and its run. Only
/// `MemoryRemember` writes them, from the verified request (MEDULLA-DECISION-ENGINE-R651.14).
pub const AUTHOR_KIND_KEY: &str = "_author_kind";
/// The agent that wrote a memory.
pub const AUTHOR_AGENT_KEY: &str = "_author_agent";
/// The run in which an agent wrote a memory.
pub const AUTHOR_RUN_KEY: &str = "_author_run";
/// Set when the host of an engine without sign-in stated the author and nothing verified it.
pub const AUTHOR_STATED_KEY: &str = "_author_stated";
/// Every key that says who wrote a memory.
pub const AUTHOR_KEYS: [&str; 4] = [
    AUTHOR_KIND_KEY,
    AUTHOR_AGENT_KEY,
    AUTHOR_RUN_KEY,
    AUTHOR_STATED_KEY,
];

/// The row key that keeps a row for one agent of its owner (MEDULLA-DECISION-ENGINE-R651.15). Only
/// `MemoryRemember` sets it, and the engine on what it makes of such a row.
pub const KEPT_FOR_KEY: &str = "_kept_for";

/// Whom a row is kept for among the agents of its owner. It only narrows what the other row rules
/// let somebody read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeptFor {
    /// One agent, and the person.
    Agent(String),
    /// The person alone: the row is made of rows of several agents.
    Person,
}

impl KeptFor {
    const PERSON: &str = "person";
    const AGENT: &str = "agent:";

    /// The stored spelling.
    pub fn stored(&self) -> String {
        match self {
            Self::Agent(agent) => format!("{}{agent}", Self::AGENT),
            Self::Person => Self::PERSON.to_string(),
        }
    }

    /// Whom the stored `row` is kept for; `None` for every agent. A value nobody can read keeps the
    /// row for the person alone.
    pub fn of(row: &serde_json::Map<String, serde_json::Value>) -> Option<Self> {
        let stored = row.get(KEPT_FOR_KEY).filter(|value| !value.is_null())?;
        let agent = stored
            .as_str()
            .and_then(|stored| stored.strip_prefix(Self::AGENT));
        Some(agent.map_or(Self::Person, |agent| Self::Agent(agent.to_string())))
    }

    /// [`Self::of`] for a stored row. A row without the key pays no decode.
    pub fn of_blob(blob: &[u8]) -> Option<Self> {
        let key = KEPT_FOR_KEY.as_bytes();
        if !blob.windows(key.len()).any(|at| at == key) {
            return None;
        }
        medulla_types::msgpack::decode_property_object(blob)
            .map_or(Some(Self::Person), |row| Self::of(&row))
    }

    /// Whom a row is kept for that is made of rows kept for `sources`: for their one agent, or for
    /// the person when they name several.
    pub fn of_all(sources: impl IntoIterator<Item = Option<Self>>) -> Option<Self> {
        sources
            .into_iter()
            .flatten()
            .reduce(|all, one| if all == one { all } else { Self::Person })
    }
}

/// Who reads, as the rows kept for one agent see it. Every way that can not say it is
/// [`Self::Unknown`], so a forgotten one hides such a row (MEDULLA-DECISION-ENGINE-R651.15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reader {
    /// A person in a session of their own, outside of any run.
    Person,
    /// The agent with this id.
    Agent(String),
    /// Nobody said who reads.
    Unknown,
}

/// The reader of work that names none.
pub static UNKNOWN_READER: Reader = Reader::Unknown;

impl Reader {
    /// Whether the reader sees a row kept for `kept`, as far as this rule goes.
    pub fn sees(&self, kept: Option<&KeptFor>) -> bool {
        let Some(kept) = kept else {
            return true;
        };
        match (self, kept) {
            (Self::Person, _) => true,
            (Self::Agent(reader), KeptFor::Agent(agent)) => reader == agent,
            (Self::Agent(_), KeptFor::Person) | (Self::Unknown, _) => false,
        }
    }

    /// [`Self::sees`] for a stored row.
    pub fn sees_blob(&self, blob: &[u8]) -> bool {
        self.sees(KeptFor::of_blob(blob).as_ref())
    }

    /// The part of the key of a kept result that names the reader. Two readers with one key see
    /// the same rows.
    pub fn key(&self) -> String {
        match self {
            Self::Person => "person".to_string(),
            Self::Agent(agent) => format!("agent:{agent}"),
            Self::Unknown => "unknown".to_string(),
        }
    }
}

/// The identity that first brought a row in, read through `get`. A row with an owner was written
/// by somebody else than an ingest, so a name in it counts for nothing.
pub fn bringer<'a>(get: impl Fn(&str) -> Option<&'a serde_json::Value>) -> Option<&'a str> {
    if get("_owner_id").or(get("_owner")).is_some() {
        return None;
    }
    get(BROUGHT_IN_BY_KEY)?.as_str()
}

/// Decode the source access properties of a node; `None` when the node is not a governed
/// source record (it carries no `source_access_public`).
pub fn source_access(blob: &[u8]) -> Option<SourceAccess> {
    use serde_json::Value;
    let map: std::collections::BTreeMap<String, Value> = medulla_types::msgpack::decode_bounded(
        blob,
        medulla_types::msgpack::MsgpackLimits::new(
            medulla_types::msgpack::MAX_PROPERTY_BYTES,
            medulla_types::msgpack::MAX_PROPERTY_ITEMS,
            medulla_types::msgpack::DEFAULT_MAX_DEPTH,
        ),
    )
    .ok()?;
    let public = map.get(SOURCE_ACCESS_PUBLIC_KEY)?.as_bool()?;
    let read_roles = map
        .get(SOURCE_ACCESS_READ_ROLES_KEY)
        .and_then(Value::as_array)
        .map(|roles| {
            roles
                .iter()
                .filter_map(|role| role.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let fail_closed_when_stale = map
        .get(SOURCE_CLASSIFICATION_KEY)
        .and_then(Value::as_str)
        .is_some_and(|name| name == "restricted" || name == "confidential");
    Some(SourceAccess {
        public,
        read_roles,
        fail_closed_when_stale,
        acl_synced_at_ms: map.get(SOURCE_ACL_SYNCED_KEY).and_then(Value::as_u64),
        brought_in_by: bringer(|key| map.get(key)).map(str::to_string),
    })
}

/// The members of one group by who brought the group in; `None` is `System`.
type MembersByBringer =
    std::collections::HashMap<Option<String>, std::collections::HashSet<String>>;

/// The member sets of the source groups held by one graph view, keyed by group id. A group
/// counts for the records of the identity that brought it in, and one of `System` for every
/// record; a group that names nobody counts for none (MEDULLA-IDENTITY-R944).
#[derive(Debug, Default, Clone)]
pub struct SourceGroups {
    members: std::collections::HashMap<String, MembersByBringer>,
}

impl SourceGroups {
    /// Read every `source_group:` node of the view. `is_system` says whether an identity is one
    /// of `System`.
    pub fn from_view(view: &crate::graph::GraphView, is_system: &dyn Fn(&str) -> bool) -> Self {
        Self::from_nodes(
            view.node_properties
                .iter()
                .filter(|(id, _)| id.starts_with(SOURCE_GROUP_NODE_PREFIX))
                .map(|(_, blob)| blob.as_slice()),
            is_system,
        )
    }

    /// Build the index from group node blobs.
    pub fn from_nodes<'a>(
        blobs: impl IntoIterator<Item = &'a [u8]>,
        is_system: &dyn Fn(&str) -> bool,
    ) -> Self {
        use serde_json::Value;
        let mut groups = Self::default();
        for blob in blobs {
            let Ok(map) = medulla_types::msgpack::decode_bounded::<
                std::collections::BTreeMap<String, Value>,
            >(
                blob,
                medulla_types::msgpack::MsgpackLimits::new(
                    medulla_types::msgpack::MAX_PROPERTY_BYTES,
                    medulla_types::msgpack::MAX_PROPERTY_ITEMS,
                    medulla_types::msgpack::DEFAULT_MAX_DEPTH,
                ),
            ) else {
                continue;
            };
            let Some(group_id) = map.get("group_id").and_then(Value::as_str) else {
                continue;
            };
            let Some(bringer) = bringer(|key| map.get(key)) else {
                continue;
            };
            let members = map
                .get("members")
                .and_then(Value::as_array)
                .map(|members| {
                    members
                        .iter()
                        .filter_map(|member| member.as_str().map(str::to_string))
                        .collect::<std::collections::HashSet<_>>()
                })
                .unwrap_or_default();
            groups
                .members
                .entry(group_id.to_string())
                .or_default()
                .entry((!is_system(bringer)).then(|| bringer.to_string()))
                .or_default()
                .extend(members);
        }
        groups
    }

    /// Whether `principal` belongs to the group `group_id` that a record brought in by
    /// `bringer` names.
    pub fn is_member(&self, group_id: &str, bringer: Option<&String>, principal: &str) -> bool {
        let of = |by: Option<String>| {
            self.members
                .get(group_id)
                .and_then(|group| group.get(&by))
                .is_some_and(|members| members.contains(principal))
        };
        of(None) || (bringer.is_some() && of(bringer.cloned()))
    }
}

/// The outcome of the source access gate for one record and one caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceAccessVerdict {
    Allowed,
    /// The record is not public and the caller matches none of its read entries.
    NotListed,
    /// A restricted or confidential record whose ACL sync is older than the bound.
    AclStale,
}

impl SourceAccessVerdict {
    pub fn allows(self) -> bool {
        self == Self::Allowed
    }
}

/// The millisecond from which the source access gate closes the row to everyone because its last
/// synchronization is too old; `None` for a row time alone does not close. An answer that tells
/// something of the row is kept no longer (MEDULLA-IDENTITY-R944).
pub fn source_access_ends_at_ms(blob: &[u8], stale_after_s: u64) -> Option<u64> {
    access_ends_at_ms(&source_access(blob)?, stale_after_s)
}

/// [`source_access_ends_at_ms`] of a decoded access.
pub fn access_ends_at_ms(access: &SourceAccess, stale_after_s: u64) -> Option<u64> {
    let synced = access
        .acl_synced_at_ms
        .filter(|_| access.fail_closed_when_stale)?;
    Some(
        synced
            .saturating_add(stale_after_s.saturating_mul(1_000))
            .saturating_add(1),
    )
}

/// Whether the record's ACL sync is older than `stale_after_s` at `now_ms`.
pub fn source_acl_is_stale(access: &SourceAccess, now_ms: u64, stale_after_s: u64) -> bool {
    access
        .acl_synced_at_ms
        .is_some_and(|synced| now_ms.saturating_sub(synced) > stale_after_s.saturating_mul(1_000))
}

/// Decide one record for one caller. A caller matches by principal, role or group.
/// `groups` is consulted only when a `group:` reference has to be expanded.
pub fn source_access_verdict(
    access: &SourceAccess,
    principal: &str,
    roles: &[String],
    groups: &mut dyn FnMut() -> std::sync::Arc<SourceGroups>,
    now_ms: u64,
    stale_after_s: u64,
) -> SourceAccessVerdict {
    if access.fail_closed_when_stale && source_acl_is_stale(access, now_ms, stale_after_s) {
        return SourceAccessVerdict::AclStale;
    }
    if access.public {
        return SourceAccessVerdict::Allowed;
    }
    let mut expanded: Option<std::sync::Arc<SourceGroups>> = None;
    for entry in &access.read_roles {
        if entry == principal || roles.iter().any(|role| role == entry) {
            return SourceAccessVerdict::Allowed;
        }
        if let Some(group_id) = entry.strip_prefix(SOURCE_GROUP_REF_PREFIX) {
            let index = expanded.get_or_insert_with(&mut *groups);
            if index.is_member(group_id, access.brought_in_by.as_ref(), principal) {
                return SourceAccessVerdict::Allowed;
            }
        }
    }
    SourceAccessVerdict::NotListed
}
