//! Connector MCP pack import: the wire contract (RF-ADR-009).
//!
//! A connector publishes its whole served surface as ONE pack -- an index over
//! one content-addressed archive -- and the engine imports it atomically. That
//! is the point: a partially-imported connector is a connector whose tools and
//! the schemas they were reviewed against disagree, and nothing downstream can
//! tell which half it is looking at.
//!
//! Three properties hold throughout:
//!
//! * **Content decides identity.** Entry, annotation and pack digests are pure
//!   functions of what the connector published, so re-packing identical
//!   content is a no-op rather than a new revision.
//! * **A declaration is a claim.** Costs, latencies and capability IRIs are
//!   recorded with their provenance, never promoted to measurements.
//! * **Disappearing is reversible; retiring is not.** An entry missing from a
//!   later pack is WITHDRAWN and can come back; permanent removal is a
//!   separate, administrative operation.

pub mod annotations;
pub mod catalog_authority;
pub mod catalog_machine;
pub mod concept_path;
pub mod conformance_evidence;
pub mod contract_version;
pub mod describe;
pub mod digest;
pub mod ids;
pub mod index;
pub mod joined_import;
pub mod namespace;
pub mod ops;
pub mod overview;
pub mod pack_graphs;
pub mod page;
pub mod previous_release;
pub mod rapid_r075;
pub mod record;
pub mod release_machine;
pub mod result;
pub mod seed_graph;
pub mod self_served_catalog;
pub mod skill_graph;
pub mod source;
pub use source::{PackSourceApproval, PackSourceKind, PackSourceRegistration};

/// Format identity (RF-ADR-006) of [`index::ConnectorPackIndex`].
pub const CONNECTOR_PACK_SCHEMA_VERSION: u16 = 3;
/// Format identity of [`record::PackImportRecord`].
pub const PACK_IMPORT_RECORD_SCHEMA_VERSION: u16 = 3;

/// Most outgoing references one entry may declare.
pub const MAX_PACK_REFERENCES: usize = 64;
/// Most IRIs one annotation list may carry.
pub const MAX_PACK_IRI_ITEMS: usize = 64;
/// Most violations one rejection may name.
pub const MAX_PACK_VIOLATIONS: usize = 256;
/// Largest encoded index the engine will read.
pub const MAX_PACK_INDEX_BYTES: usize = 32 << 20;
/// Largest archive one pack may reference.
pub const MAX_PACK_ARCHIVE_BYTES: u64 = 32 << 20;
/// Largest single entry body.
pub const MAX_PACK_BODY_BYTES: u64 = 2 << 20;
/// Largest single schema section.
pub const MAX_PACK_SCHEMA_SECTION_BYTES: u64 = 1 << 20;
/// Largest encoded import record.
pub const MAX_PACK_RECORD_BYTES: usize = 16 << 20;

/// Why `part` of the pack of `connector` is refused for its size, or none when it is within
/// `bound`.
pub fn too_large(
    connector: &medulla_types_contract::contract::ResourceId,
    part: &str,
    size: u64,
    bound: u64,
) -> Option<String> {
    let name = connector.as_str();
    (size > bound).then(|| {
        format!(
            "the {part} of connector '{name}' has {size} bytes, more than the {bound} of one pack"
        )
    })
}

/// The outbox topic one committed import publishes on.
pub const CONNECTOR_PACK_IMPORT_TOPIC: &str = "medulla.connector-pack.import.v1";
/// The outbox topic one applied surface projection publishes on
/// (MEDULLA-DECISION-ENGINE-R172.12.3).
pub const CONNECTOR_PACK_SURFACE_TOPIC: &str = "medulla.connector-pack.surface.v1";
/// Typed mutation-result schema carried by a committed import receipt.
pub const CONNECTOR_PACK_RESULT_SCHEMA_ID: &str = "connector-pack-import-result.v1";

/// Closed mapping selected from a connector pack's authoritative `connector://resources` declaration.
/// Ingestion consumes this type and never parses caller-supplied mapping text.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorSchemaMapping {
    pub ontology_class: String,
    pub fields: std::collections::BTreeMap<String, String>,
    /// Datatype for a declared source field; target names remain in `fields`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub datatypes: std::collections::BTreeMap<String, String>,
    /// Entity IRI prefix of an alignment mapping (MEDULLA-DECISION-ENGINE-R099.2):
    /// an entity document whose IRI is this prefix followed by its key matches
    /// the mapping. Omitted when absent, so a stored mapping keeps its bytes and
    /// digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_iri_prefix: Option<String>,
}

/// Datatypes supported by authoritative connector source mappings.
pub fn source_datatype_supported(value: &str) -> bool {
    matches!(
        value,
        "xsd:string"
            | "xsd:date"
            | "xsd:dateTime"
            | "xsd:anyURI"
            | "xsd:boolean"
            | "xsd:integer"
            | "xsd:int"
            | "xsd:long"
            | "xsd:nonNegativeInteger"
            | "xsd:decimal"
            | "xsd:double"
            | "xsd:float"
    )
}

/// One relationship declared by a pack ontology object property.
/// Source ingestion resolves this projection by exact reference path; callers
/// cannot mint an edge predicate that the imported pack did not publish.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorRelationshipMapping {
    pub source_resource: String,
    pub relationship: String,
    pub target_resource: String,
    pub lpg_rel_type: String,
}

pub use annotations::{
    PackAnnotations, PackCost, PackEntryOrigin, PackModelFacts, PackPromptRole, PackToolMode,
};
pub use catalog_authority::{
    reconcile_catalog_authority, reconcile_joined_configuration, tenant_reconciliation_receipt,
    McpCatalogAttestation, McpCatalogAuthorityCandidate, McpCatalogAuthorityRow,
    McpCatalogAuthorityStatusRequest, McpCatalogReconcileRequest, McpCatalogReconciliationReceipt,
    McpCatalogReconciliationReceiptRequest, McpJoinedConfigurationRow, CATALOG_FAMILIES,
};
pub use ids::{
    connector_instance_iri, escape_pack_name, pack_component_id, seed_receipt_iri,
    seed_revision_iri, validate_connector, PACK_COMPONENT_ID_PREFIX,
};
pub use index::{chunked_section_digest, PackChunk, SECTION_CHUNKS_DIGEST_DOMAIN};
pub use index::{
    ConnectorPackIndex, McpCatalogSnapshotBinding, PackArchiveRef, PackEntry, PackEntryKind,
    PackProducer, PackRef, PackSection,
};
pub use ops::{
    ClassOfGraph, ConnectorPackBindRequest, ConnectorPackConformanceEvidenceRequest,
    ConnectorPackImportRequest, ConnectorPackOp, ConnectorPackReconcileRequest,
    ConnectorPackReprojectRequest, ConnectorPackRetireRequest, ConnectorPackRevokeEvidenceRequest,
    ConnectorPackSourceApprovalRequest, ConnectorPackStatusRequest, ConnectorPackUnbindRequest,
    PackHeadRef,
};
pub use page::{
    count_pages, first_page_predecessor, flatten_pages, paginate, verify_pages, PackEntryPage,
    PackEntryRecordPage, PackPage, PackRetiredPage, PackUriPage, MAX_PACK_PAGE_ENTRIES,
};
pub use record::{
    PackArchiveFacts, PackDisposition, PackEntryRecord, PackImportRecord, PackServerRecord,
};
pub use result::{
    ChangeRequestRef, ConnectorPackBindingResult, ConnectorPackSourceApprovalResult,
    ConnectorPackStatus, PackBodyReconcileReport, PackDispositionCounts, PackHeadView,
    PackImportReceipt, PackImportResult, PackMemberCounts, PackProjectionState,
    PackProofJustification, PackReleaseEvidence, PackRetireResult, PackRetiredAgent,
    PackRetiredAgents, PackViolation, PackViolationCode, PackWarning, PackWarningCode,
    PackWriteErrorCode, MAX_PROJECTION_FAILURE_DETAIL_BYTES,
};
pub use seed_graph::{SeedGraphImport, SeedImportReceipt, SeedPart, SeedPartKey, SeedPartOutcome};
pub use self_served_catalog::{
    check_self_served_import, self_served_candidate, self_served_component_revision,
    McpSelfServedCatalogAttestRequest, SelfServedAttester,
};
pub use skill_graph::{
    ConformanceReport, SkillCandidate, SkillCandidateState, SkillGraphEntry, SkillGraphLayer,
    SkillGraphManifest, SkillGraphTypeError, SKILL_GRAPH_LAYER_MAX_CLASSES, SKILL_GRAPH_LAYER_NS,
};

/// The declared surface links of one pack member, as the projection read them
/// from the pack ontologies (`cp:appliesTo`, `cp:operatesOn`, `cp:executes`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackSurfaceFacts {
    /// The Agent Library component of the member.
    pub component_id: String,
    /// Classes the member applies to or operates on.
    #[serde(default)]
    pub applies_to: std::collections::BTreeSet<String>,
    /// Classes of the methods the member executes.
    #[serde(default)]
    pub executes: std::collections::BTreeSet<String>,
}

/// What one applied surface projection tells the capability feed: the pack
/// head it projected and the declared surface links of its members
/// (MEDULLA-DECISION-ENGINE-R172.12.3). Published on
/// [`CONNECTOR_PACK_SURFACE_TOPIC`] in the same commit as the projection.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackSurfaceEvent {
    pub tenant_id: String,
    pub connector: String,
    pub binding_revision: u64,
    pub pack_digest: String,
    pub members: Vec<PackSurfaceFacts>,
}
