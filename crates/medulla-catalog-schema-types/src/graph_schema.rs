//! Keyed schema sources on one request graph (X9).
//!
//! A graph's shapes and ontology stop being one anonymous blob and become a
//! keyed SET of sources, each with an origin. That is what makes a connector
//! pack's shapes and an operator's shapes composable without either one being
//! able to silently erase the other: attaching under a key replaces that key
//! and nothing else, and the composed digest says which set is in force.
//!
//! `pack:`, `ingest:` and `ontology:` are reserved key prefixes. A source under one of them
//! is owned by an importer, so an operator attaching there by hand would be
//! forging the provenance the key asserts. `approved:` is reserved the same
//! way: only [`GraphSchemaOp::AttachApproved`] writes it, and only with an
//! approval record naming the exact candidate (see [`approval`]).

use serde::{Deserialize, Serialize};

use medulla_method_contract::closed_error_codes;
use medulla_method_contract::{contract::BoundedVec, contract::Digest256, contract::ResourceId};

pub mod approval;
pub mod drift;
pub mod repair;
pub mod shadow_branch;
pub mod terms;
pub use terms::{
    term_local_name, validate_term_page_limit, GraphSchemaClassesView, GraphSchemaInterfaceView,
    GraphSchemaTermKind, GraphSchemaTermPosition, GraphSchemaTermView,
    MAX_GRAPH_SCHEMA_INTERFACE_REPORTS, MAX_GRAPH_SCHEMA_TERMS_PAGE,
};

/// Format identity (RF-ADR-006) of the schema-source views.
pub const GRAPH_SCHEMA_RESULT_SCHEMA_VERSION: u16 = 1;

/// Most schema sources one graph may carry.
pub const MAX_GRAPH_SCHEMA_SOURCES: usize = 32;
/// Largest immutable engine core catalog returned by list.
pub const MAX_CORE_GRAPH_SCHEMA_SOURCES: usize = 96;
/// Largest single shapes or ontology document.
pub const MAX_SCHEMA_DOCUMENT_BYTES: usize = 2 << 20;
/// Longest schema source key.
pub const MAX_SCHEMA_SOURCE_ID_BYTES: usize = 128;

/// Key prefixes only an importer may write.
pub const RESERVED_SCHEMA_SOURCE_PREFIXES: &[&str] =
    &["core:", "pack:", "ingest:", "approved:", "ontology:"];

/// The other side of an ontology diff (MEDULLA-TYPED-PACKS-R804.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DiffTarget {
    /// A stored revision of the same ontology.
    Revision(u64),
    /// A candidate ontology document that has not been imported.
    Candidate { turtle: String },
}

/// Attach, replace or detach one keyed schema source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum GraphSchemaOp {
    /// Attach or replace the documents under `source_id`. At least one
    /// document must be given; attaching nothing is a detach, and saying so
    /// explicitly is what stops an empty request from silently clearing a key.
    Attach {
        source_id: String,
        #[serde(default)]
        shapes_ttl: Option<String>,
        #[serde(default)]
        ontology_ttl: Option<String>,
        /// Compare-and-set against the composed digest the caller last saw.
        #[serde(default)]
        if_composed_digest: Option<String>,
    },
    /// Attach the current head of a connector's pack, under its reserved key.
    AttachPack {
        connector: ResourceId,
        #[serde(default)]
        if_composed_digest: Option<String>,
    },
    /// Import or revise one connector-owned ontology source
    /// (MEDULLA-TYPED-PACKS-R103.2). The importer is the authenticated request
    /// principal, never a body field.
    ImportOntology {
        connector: ResourceId,
        ontology_iri: String,
        version: String,
        ontology_ttl: String,
        #[serde(default)]
        shapes_ttl: Option<String>,
        content_digest: Digest256,
        #[serde(default)]
        expected_prior_revision: Option<u64>,
    },
    /// Withdraw the complete connector-owned ontology source at a known
    /// revision (MEDULLA-TYPED-PACKS-R103.2); only the bound importer may.
    WithdrawOntology {
        connector: ResourceId,
        ontology_iri: String,
        expected_revision: u64,
    },
    /// Read-only: diff the connector's ontology at `from_revision` against
    /// `to` and report what the change would break
    /// (MEDULLA-TYPED-PACKS-R804.1). Writes nothing.
    DiffOntology {
        connector: ResourceId,
        ontology_iri: String,
        from_revision: u64,
        to: DiffTarget,
    },
    /// Append the inversions of every edit of `subject_iri`, newest first
    /// (MEDULLA-TYPED-PACKS-R651.3). The edit chain records the revert; it
    /// never deletes an edit.
    RevertEdit { subject_iri: String },
    Detach {
        source_id: String,
        #[serde(default)]
        if_composed_digest: Option<String>,
    },
    /// EH-403: attach or replace a governed repair candidate under
    /// `approved:<name>`. The candidate is a TYPED record contract; EG renders
    /// its SHACL (AUD-27: callers never send RDF). The engine refuses it unless
    /// `approval_lease_id` names an approved (`consumed`), unexpired
    /// `action.approval` control lease of the caller's tenant whose grant binds
    /// this exact contract (see [`approval`]). A proposed schema change
    /// therefore never reaches the ontology without an approval record.
    AttachApproved {
        source_id: String,
        contract: repair::RecordContract,
        approval_lease_id: String,
        /// MEDULLA-TYPED-PACKS-R808: the digest (64 lowercase hex characters) of the
        /// rendered candidate the operator selected. The engine compares it with the
        /// candidate's own document digest before it attaches.
        #[serde(default)]
        expected_digest: Option<String>,
        #[serde(default)]
        if_composed_digest: Option<String>,
    },
    /// EH-403: render a repair candidate and run the full entering-schema
    /// validation (composition + the graph's data) against the request graph
    /// WITHOUT attaching it -- the shadow-graph check a proposal runs before an
    /// approval is requested. Answers `changed: false`.
    ValidateRepair {
        source_id: String,
        contract: repair::RecordContract,
        #[serde(default)]
        if_composed_digest: Option<String>,
    },
}

impl GraphSchemaOp {
    /// Every operation writes: even a detach that finds nothing has to be
    /// ordered against concurrent attaches.
    pub fn is_mutation(&self) -> bool {
        true
    }

    /// The audit token naming what was done.
    pub fn action_token(&self) -> &'static str {
        match self {
            Self::Attach { .. } => "attach",
            Self::AttachPack { .. } => "attach_pack",
            Self::ImportOntology { .. } => "import_ontology",
            Self::WithdrawOntology { .. } => "withdraw_ontology",
            Self::RevertEdit { .. } => "revert_edit",
            Self::DiffOntology { .. } => "diff_ontology",
            Self::Detach { .. } => "detach",
            Self::AttachApproved { .. } => "attach_approved",
            Self::ValidateRepair { .. } => "validate_repair",
        }
    }

    /// The audit token naming the source key it was done to.
    pub fn source_token(&self) -> &str {
        match self {
            Self::Attach { source_id, .. }
            | Self::Detach { source_id, .. }
            | Self::AttachApproved { source_id, .. }
            | Self::ValidateRepair { source_id, .. } => source_id,
            Self::AttachPack { connector, .. } => connector.as_str(),
            // The exact source key is available from [`ontology_source_key`].
            // This borrowed token preserves the existing audit-line API until
            // the runtime operation gets its dedicated result/wiring surface.
            Self::ImportOntology { connector, .. }
            | Self::WithdrawOntology { connector, .. }
            | Self::DiffOntology { connector, .. } => connector.as_str(),
            Self::RevertEdit { subject_iri } => subject_iri,
        }
    }

    /// The composed digest this operation is fenced on, if any.
    pub fn expected_composed_digest(&self) -> Option<&str> {
        match self {
            Self::Attach {
                if_composed_digest, ..
            }
            | Self::AttachPack {
                if_composed_digest, ..
            }
            | Self::Detach {
                if_composed_digest, ..
            }
            | Self::AttachApproved {
                if_composed_digest, ..
            }
            | Self::ValidateRepair {
                if_composed_digest, ..
            } => if_composed_digest.as_deref(),
            Self::ImportOntology { .. }
            | Self::WithdrawOntology { .. }
            | Self::DiffOntology { .. }
            | Self::RevertEdit { .. } => None,
        }
    }

    /// Bounds and the reserved-prefix rule.
    pub fn validate(&self) -> Result<(), String> {
        validate_expected_composed_digest(self)?;
        validate_operation_payload(self)
    }
}

fn validate_expected_composed_digest(operation: &GraphSchemaOp) -> Result<(), String> {
    let Some(expected) = operation.expected_composed_digest() else {
        return Ok(());
    };
    medulla_method_contract::contract::Digest256::parse(expected)
        .map(|_| ())
        .map_err(|error| format!("invalid if_composed_digest: {error}"))
}

fn validate_operation_payload(operation: &GraphSchemaOp) -> Result<(), String> {
    match operation {
        GraphSchemaOp::Attach {
            source_id,
            shapes_ttl,
            ontology_ttl,
            ..
        } => {
            validate_source_id(source_id)?;
            validate_documents(shapes_ttl.as_deref(), ontology_ttl.as_deref())
        }
        GraphSchemaOp::AttachPack { .. } => Ok(()),
        GraphSchemaOp::ImportOntology {
            connector,
            ontology_iri,
            version,
            ontology_ttl,
            shapes_ttl,
            ..
        } => {
            validate_ontology_identity(connector, ontology_iri)?;
            if version.is_empty() {
                return Err("ontology version must not be empty".to_string());
            }
            validate_document("ontology_ttl", Some(ontology_ttl))?;
            validate_document("shapes_ttl", shapes_ttl.as_deref())
        }
        GraphSchemaOp::WithdrawOntology {
            connector,
            ontology_iri,
            ..
        } => validate_ontology_identity(connector, ontology_iri),
        GraphSchemaOp::DiffOntology {
            connector,
            ontology_iri,
            to,
            ..
        } => {
            validate_ontology_identity(connector, ontology_iri)?;
            match to {
                DiffTarget::Revision(_) => Ok(()),
                DiffTarget::Candidate { turtle } => validate_document("turtle", Some(turtle)),
            }
        }
        GraphSchemaOp::RevertEdit { subject_iri } => validate_source_key_shape(subject_iri),
        GraphSchemaOp::Detach { source_id, .. } => validate_source_id(source_id),
        GraphSchemaOp::AttachApproved {
            source_id,
            contract,
            approval_lease_id,
            expected_digest,
            ..
        } => {
            approval::validate_approved_source_id(source_id)?;
            approval::validate_approval_lease_id(approval_lease_id)?;
            validate_expected_digest(expected_digest.as_deref())?;
            contract.validate()
        }
        GraphSchemaOp::ValidateRepair {
            source_id,
            contract,
            ..
        } => {
            approval::validate_approved_source_id(source_id)?;
            contract.validate()
        }
    }
}

/// `expected_digest` is 64 lowercase hexadecimal characters.
fn validate_expected_digest(expected: Option<&str>) -> Result<(), String> {
    let Some(expected) = expected else {
        return Ok(());
    };
    let canonical = expected.len() == 64
        && expected
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if canonical {
        Ok(())
    } else {
        Err("invalid expected_digest: 64 lowercase hexadecimal characters".to_string())
    }
}

fn validate_documents(shapes_ttl: Option<&str>, ontology_ttl: Option<&str>) -> Result<(), String> {
    validate_document("shapes_ttl", shapes_ttl)?;
    validate_document("ontology_ttl", ontology_ttl)?;
    if shapes_ttl.is_none() && ontology_ttl.is_none() {
        return Err("graph schema attach needs at least one document".to_string());
    }
    Ok(())
}

/// Whether `source_id` is owned by an importer rather than an operator.
pub fn is_reserved_schema_source(source_id: &str) -> bool {
    RESERVED_SCHEMA_SOURCE_PREFIXES
        .iter()
        .any(|prefix| source_id.starts_with(prefix))
}

/// The stable source key used for a connector-owned runtime ontology.
pub fn ontology_source_key(connector: &ResourceId, ontology_iri: &str) -> String {
    format!("ontology:{}/{}", connector.as_str(), ontology_iri)
}

fn validate_ontology_identity(connector: &ResourceId, ontology_iri: &str) -> Result<(), String> {
    if ontology_iri.is_empty() {
        return Err("INVALID_ARGUMENT: ontology IRI must not be empty".to_string());
    }
    validate_source_key_shape(&ontology_source_key(connector, ontology_iri))
}

fn validate_source_id(source_id: &str) -> Result<(), String> {
    validate_source_key_shape(source_id)?;
    validate_source_namespace(source_id)
}

/// Length and printability of any schema source key.
fn validate_source_key_shape(source_id: &str) -> Result<(), String> {
    if source_id.is_empty() || source_id.len() > MAX_SCHEMA_SOURCE_ID_BYTES {
        return Err(format!(
            "INVALID_ARGUMENT: graph schema source id must be 1..={MAX_SCHEMA_SOURCE_ID_BYTES} bytes"
        ));
    }
    if source_id.chars().any(char::is_control) {
        return Err(
            "INVALID_ARGUMENT: graph schema source id carries a control character".to_string(),
        );
    }
    Ok(())
}

fn validate_source_namespace(source_id: &str) -> Result<(), String> {
    if source_id == "operator" || is_reserved_schema_source(source_id) {
        return Err(format!(
            "{}: '{source_id}' is owned by an importer",
            GraphSchemaErrorCode::SourceReserved.as_str()
        ));
    }
    if source_id.strip_prefix("admin:").is_none_or(str::is_empty) {
        return Err(
            "INVALID_ARGUMENT: graph schema source id must use the admin:<name> namespace"
                .to_string(),
        );
    }
    Ok(())
}

fn validate_document(field: &str, document: Option<&str>) -> Result<(), String> {
    match document {
        None => Ok(()),
        Some(document) if document.len() <= MAX_SCHEMA_DOCUMENT_BYTES => Ok(()),
        Some(_) => Err(format!(
            "graph schema {field} exceeds {MAX_SCHEMA_DOCUMENT_BYTES} bytes"
        )),
    }
}

/// Who attached one source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "origin", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SchemaSourceOriginView {
    Core {
        module: String,
        version: u32,
        set_digest: String,
    },
    /// The pre-X9 integrity policy, lifted into a keyed source.
    Operator,
    Admin {
        name: String,
    },
    Pack {
        connector: String,
        record_id: String,
    },
    Ingestion {
        mapping: String,
        revision: u64,
    },
    /// EH-403: attached by `AttachApproved` under the named approval lease.
    Approved {
        name: String,
        approval_lease_id: String,
        /// Digest of the shadow-ingest report the attach was admitted under
        /// (MEDULLA-DECISION-ENGINE-R102.2).
        #[serde(default)]
        shadow_report_digest: Option<String>,
    },
    /// MEDULLA-TYPED-PACKS-R103.2: a connector-owned runtime ontology at its
    /// active revision, with the metadata-only revision history.
    Ontology {
        connector: String,
        ontology_iri: String,
        revision: u64,
        importer: String,
        history: Vec<OntologyRevisionEntry>,
    },
}

/// The newest runtime-ontology revisions kept as metadata on one source
/// record (MEDULLA-TYPED-PACKS-R103.2). A fixed limit, not a knob.
pub const MAX_ONTOLOGY_REVISION_HISTORY: usize = 256;

/// One accepted runtime-ontology revision. Metadata only: earlier Turtle and
/// shapes bodies are never kept, so the history is not a second store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct OntologyRevisionEntry {
    /// `Digest256::sha256` of the revision's ontology body.
    pub digest: Digest256,
    pub revision: u64,
    /// The authenticated request principal that imported the revision.
    pub importer: String,
    /// Acceptance time, unix milliseconds.
    pub at: u64,
    /// What this revision broke when it was accepted, if it was measured
    /// (MEDULLA-TYPED-PACKS-R804.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_impact: Option<medulla_catalog_source_types::ontology_diff::ChangeImpact>,
}

/// One attached source, without its documents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GraphSchemaSourceView {
    pub source_id: String,
    pub origin: SchemaSourceOriginView,
    #[serde(default)]
    pub shapes_sha256: Option<String>,
    #[serde(default)]
    pub ontology_sha256: Option<String>,
    pub shapes_bytes: u64,
    pub ontology_bytes: u64,
    pub attached_at_ms: u64,
    /// True when the answering scope was below `security:admin` and the origin's importer
    /// principals, approval lease ids and shadow-report digests were withheld
    /// (MEDULLA-TYPED-PACKS-R813.4). Absent on the wire when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub provenance_redacted: bool,
}

/// One attached schema source with its documents (answer of `Method::GraphSchemaGet`,
/// MEDULLA-TYPED-PACKS-R813). The documents are the stored Turtle of the one source the
/// request names, in the request graph only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GraphSchemaSourceDocumentsView {
    pub schema_version: u16,
    pub graph: String,
    /// Identity of the exact core+dynamic composition the source belongs to.
    pub composed_digest: String,
    /// The source's projection, the same row `GraphSchemaList` shows for it.
    pub source: GraphSchemaSourceView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shapes_ttl: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ontology_ttl: Option<String>,
}

/// What one attach or detach committed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GraphSchemaCommitted {
    pub schema_version: u16,
    pub graph: String,
    pub composed_digest: String,
    pub graph_version: u64,
    /// False when the request was a no-op against the current set.
    pub changed: bool,
    /// Digest of the newest ontology edit once the request committed
    /// (MEDULLA-TYPED-PACKS-R651.5); absent when the graph has no edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit_head: Option<Digest256>,
    /// The diff and impact a `DiffOntology` request computed
    /// (MEDULLA-TYPED-PACKS-R804.3); absent for every other operation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ontology_diff: Option<medulla_catalog_source_types::ontology_diff::OntologyDiffReport>,
    /// The active revision of the imported ontology after an `ImportOntology`
    /// request: the next revision when it committed, the unchanged active one
    /// for a same-digest repeat (MEDULLA-TYPED-PACKS-R103.2); absent for every
    /// other operation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
}

/// What a runtime ontology import or withdrawal returns once R103.2 wires the
/// operation to the graph-schema commit path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GraphSchemaOntologyCommitted {
    pub revision: u64,
    pub content_digest: Digest256,
    pub composed_digest: Digest256,
}

/// The graph's whole schema-source set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GraphSchemaSourcesView {
    pub schema_version: u16,
    pub graph: String,
    /// Identity of the binary-owned catalog, independent of graph attachments.
    pub core_catalog_digest: String,
    /// Identity of the exact core+dynamic composition.
    pub composed_digest: String,
    pub core_sources: BoundedVec<GraphSchemaSourceView, MAX_CORE_GRAPH_SCHEMA_SOURCES>,
    pub dynamic_sources: BoundedVec<GraphSchemaSourceView, MAX_GRAPH_SCHEMA_SOURCES>,
}

closed_error_codes! {
    /// Every typed refusal the schema-source surface can answer with.
    pub enum GraphSchemaErrorCode {
        /// The key is under a reserved importer prefix.
        SourceReserved => "SCHEMA_SOURCE_RESERVED",
        /// Two sources declare the same shape or term incompatibly.
        SourceConflict => "SCHEMA_SOURCE_CONFLICT",
        ShapesInvalid => "SHAPES_INVALID",
        OntologyInvalid => "ONTOLOGY_INVALID",
        /// A logical OWL construct is outside the certified native profile.
        OwlUnsupportedConstruct => "OWL_UNSUPPORTED_CONSTRUCT",
        /// The composed ontology has no model.
        OntologyInconsistent => "ONTOLOGY_INCONSISTENT",
        ValidationBudgetExceeded => "VALIDATION_BUDGET_EXCEEDED",
        /// The attach would make the graph's existing data invalid.
        SourceRegression => "SCHEMA_SOURCE_REGRESSION",
        SourcesTooLarge => "SCHEMA_SOURCES_TOO_LARGE",
        /// The compare-and-set digest did not match.
        ComposedDigestMismatch => "COMPOSED_DIGEST_MISMATCH",
        /// The engine has no snapshot-bound connector-pack body resolver.
        AttachPackResolverUnavailable => "ATTACH_PACK_RESOLVER_UNAVAILABLE",
        /// `AttachApproved` found no approved, unexpired approval lease.
        ApprovalRequired => "SCHEMA_APPROVAL_REQUIRED",
        /// The approval lease approves a different candidate or action.
        ApprovalMismatch => "SCHEMA_APPROVAL_MISMATCH",
        /// A `GraphSchemaClasses` cursor this surface did not mint.
        TermCursorInvalid => "SCHEMA_TERM_CURSOR_INVALID",
        /// A `GraphSchemaClasses` page size outside its bounds.
        TermPageInvalid => "SCHEMA_TERM_PAGE_INVALID",
        /// `AttachApproved` named a candidate that no approval lease of the caller covers.
        CandidateUnknown => "SCHEMA_CANDIDATE_UNKNOWN",
        /// The operator's expected digest is not the candidate's document digest.
        DigestMismatch => "SCHEMA_DIGEST_MISMATCH",
        /// A different candidate digest is already attached under the same key.
        SourceDrift => "SCHEMA_SOURCE_DRIFT",
        /// `AttachApproved` found no stored shadow-ingest report for the candidate.
        RepairShadowMissing => "SCHEMA_REPAIR_SHADOW_MISSING",
        /// The stored shadow-ingest report holds violations or ingested no node.
        RepairShadowViolations => "SCHEMA_REPAIR_SHADOW_VIOLATIONS",
        /// The approval lease was decided by the principal executing the repair, or records no
        /// verified decider: two-person approval is not met (every `action.approval` consumer).
        RepairSelfApproved => "REPAIR_SELF_APPROVED",
        /// A `vg:sourceRole` value outside the closed role set (MEDULLA-SRC-AUTH-R010.3).
        SourceRoleUnknown => "SOURCE_ROLE_UNKNOWN",
        /// `GraphSchemaGet` named a source the request graph does not carry (MEDULLA-TYPED-PACKS-R813).
        SourceNotFound => "SCHEMA_SOURCE_NOT_FOUND",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attach(source_id: &str, shapes_ttl: Option<String>) -> GraphSchemaOp {
        GraphSchemaOp::Attach {
            source_id: source_id.to_string(),
            shapes_ttl,
            ontology_ttl: None,
            if_composed_digest: None,
        }
    }

    #[test]
    fn operator_and_importer_owned_keys_are_not_generic_attach_targets() {
        for source_id in ["operator", "core:x@1", "pack:x", "ingest:x", "approved:x"] {
            let error = attach(source_id, Some("valid".to_string()))
                .validate()
                .unwrap_err();
            assert!(error.contains(GraphSchemaErrorCode::SourceReserved.as_str()));
        }
    }

    #[test]
    fn generic_attach_requires_the_admin_namespace() {
        let error = attach("free-form", Some("valid".to_string()))
            .validate()
            .unwrap_err();
        assert!(error.contains("admin:<name>"));
        attach("admin:local", Some("valid".to_string()))
            .validate()
            .unwrap();
    }

    #[test]
    fn a_document_one_byte_over_the_bound_is_refused() {
        let document = "x".repeat(MAX_SCHEMA_DOCUMENT_BYTES + 1);
        let error = attach("admin:oversized", Some(document))
            .validate()
            .unwrap_err();
        assert!(error.contains(&MAX_SCHEMA_DOCUMENT_BYTES.to_string()));
    }

    fn digest(byte: u8) -> Digest256 {
        Digest256::from_bytes([byte; 32])
    }

    fn ontology_import() -> GraphSchemaOp {
        GraphSchemaOp::ImportOntology {
            connector: ResourceId::new("example").unwrap(),
            ontology_iri: "https://example.test/ontology".to_string(),
            version: "1.0.0".to_string(),
            ontology_ttl: "<https://example.test/Thing> a <http://www.w3.org/2002/07/owl#Class> ."
                .to_string(),
            shapes_ttl: Some(
                "<https://example.test/ThingShape> a <http://www.w3.org/ns/shacl#NodeShape> ."
                    .to_string(),
            ),
            content_digest: digest(1),
            expected_prior_revision: None,
        }
    }

    #[test]
    // spec: MEDULLA-TYPED-PACKS-R103.1
    fn ontology_import_ops_round_trip() {
        let import = ontology_import();
        import.validate().unwrap();
        let wire = serde_json::to_value(&import).unwrap();
        let decoded: GraphSchemaOp = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(decoded, import);
        assert_eq!(wire["op"], "import_ontology");
        assert_eq!(import.action_token(), "import_ontology");
        assert_eq!(
            ontology_source_key(
                &ResourceId::new("example").unwrap(),
                "https://example.test/ontology"
            ),
            "ontology:example/https://example.test/ontology"
        );
        assert!(is_reserved_schema_source(
            "ontology:example/https://example.test/ontology"
        ));

        let withdraw = GraphSchemaOp::WithdrawOntology {
            connector: ResourceId::new("example").unwrap(),
            ontology_iri: "https://example.test/ontology".to_string(),
            expected_revision: 1,
        };
        withdraw.validate().unwrap();
        let withdraw_wire = serde_json::to_value(&withdraw).unwrap();
        assert_eq!(
            serde_json::from_value::<GraphSchemaOp>(withdraw_wire).unwrap(),
            withdraw
        );

        let result = GraphSchemaOntologyCommitted {
            revision: 1,
            content_digest: digest(1),
            composed_digest: digest(2),
        };
        assert_eq!(
            serde_json::from_value::<GraphSchemaOntologyCommitted>(
                serde_json::to_value(&result).unwrap()
            )
            .unwrap(),
            result
        );
    }
}
