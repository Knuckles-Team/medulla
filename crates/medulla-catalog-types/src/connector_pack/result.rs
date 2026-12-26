//! What each connector-pack operation answers with.
//!
//! An import has three outcomes and they are all RESULTS, not errors: it
//! landed, it was already the head, or it was rejected with every violation
//! named. Only a write-time conflict -- a stale head, a missing body, a
//! reserved id, an idempotency clash -- is an error response, because those
//! say the caller should retry or look elsewhere rather than fix the pack.

use serde::{Deserialize, Serialize};

use crate::connector_pack::{McpCatalogSnapshotBinding, PackHeadRef, PackSourceRegistration};
use medulla_method_contract::closed_error_codes;
use medulla_method_contract::{contract::BoundedVec, contract::Digest256, contract::ResourceId};

/// Why a pack was rejected. Screaming-snake on the wire, so the code a caller
/// reads is the code the design documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PackViolationCode {
    MalformedIndex,
    UnknownEntryKind,
    PackTooLarge,
    ArchiveMissing,
    ArchiveDigestMismatch,
    MalformedSections,
    PackDigestMismatch,
    DuplicateComponentId,
    ForbiddenEntryKind,
    MalformedBody,
    MissingToolSchema,
    UnknownCapabilityIri,
    InvalidAnnotation,
    InvalidFacts,
    OntologyInvalid,
    ShapesInvalid,
    OntologyInconsistent,
    ValidationBudgetExceeded,
    ShaclViolation,
    UnresolvedReference,
    ReferenceCycle,
    InvalidComponent,
    ImporterMismatch,
    PackMassWithdrawal,
    RetiredEntryReturned,
    // A pack ontology class has no subclass path to the parent catalog
    // (MEDULLA-TYPED-PACKS-R105.1); the import is refused.
    OntologyOrphan,
    // A pack ontology names the parent catalog in owl:imports; the builder
    // lifts the reference into an ontology-import: requirement instead
    // (MEDULLA-TYPED-PACKS-R105).
    OntologyPackImportsCore,
    // A skill graph layer refusal (MEDULLA-TYPED-PACKS-R701.4).
    SkillGraphLayerIriMismatch,
    SkillGraphLayerWithoutGraph,
    // Crosswalk refusals (MEDULLA-TYPED-PACKS-R071.1.4).
    CrosswalkSourceUnknown,
    CrosswalkSourceOutOfScope,
    CrosswalkTargetUnknown,
    CrosswalkConflict,
    CrosswalkCategoryConflict,
    CrosswalkLimitExceeded,
    // A stale source revision and a forged record (MEDULLA-TYPED-PACKS-R097.2.4).
    CrosswalkRevisionMismatch,
    CrosswalkEvidenceInvalid,
    // Concept path refusals (MEDULLA-TYPED-PACKS-R071.100).
    ConceptPathMalformed,
    ConceptPathDuplicateAlias,
    ConceptPathParentConflict,
    ConceptPathIriConflict,
    ConceptPathStaleRevision,
    // A nutrient amount whose identifier has no chemical-entity crosswalk entry
    // (MEDULLA-MEDIA-VOCAB-R655).
    NutrientIdUnmapped,
    // The connector declaration's ingest contract breaks the contract shapes
    // (MEDULLA-TYPED-PACKS-R101.2).
    ContractShaclViolation,
    // A pack ontology states an axiom about a core class it should only reuse
    // by IRI (MEDULLA-TYPED-PACKS-R102.3).
    OntologyCoreConflict,
    // A packaged prompt does not match the canonical blueprint
    // (MEDULLA-DECISION-ENGINE-R814.8).
    PromptBlueprintInvalid,
    // External schema import refusals (MEDULLA-TYPED-PACKS-R097.2.7.3).
    ExternalKindUnsupported,
    ExternalTermDuplicate,
    ExternalKindMismatch,
    ExternalMappingStale,
    ExternalSourceOutOfScope,
    ExternalReportForged,
    // A release breaks the active contract and is held behind a change request
    // (MEDULLA-TYPED-PACKS-R107.4).
    ContractBreakPending,
    // The change request of exactly this breaking release was rejected; it is not held again
    // (MEDULLA-TYPED-PACKS-R107.4).
    ContractBreakRejected,
    // A release withdraws a class that stored data still names
    // (MEDULLA-TYPED-PACKS-R107.4).
    ClassInUse,
    // A nested prompt or tool schema removes, retypes or changes the required
    // status of a field (MEDULLA-TYPED-PACKS-R001.100).
    PackSchemaIncompatible,
    // A schema names a base digest the active release no longer holds
    // (MEDULLA-TYPED-PACKS-R001.100).
    PackPlanStale,
    // An object-model declaration (value type, link type, interface) is malformed
    // (MEDULLA-TYPED-PACKS-R650.7).
    ObjectModelInvalid,
    // A class declares `:implementsInterface` and lacks a required property or link
    // (MEDULLA-TYPED-PACKS-R650.4).
    InterfaceUnimplemented,
    // Seed graph refusals (MEDULLA-TYPED-PACKS-R104.3, R104.4).
    SeedTooLarge,
    SeedBulkData,
    SeedShaclViolation,
    SeedDigestMismatch,
    SeedInvalid,
}

/// Something worth saying that did not stop the import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PackWarningCode {
    EmptyDescription,
    UnresolvedCapabilityIri,
    DuplicateShapeIri,
    // The import replaced stored head or member rows that no longer decode
    // (MEDULLA-TYPED-PACKS-R041.2).
    UndecodableRecordReplaced,
    // An external term no declared mapping covers; it is reported and never added as a
    // platform term (MEDULLA-TYPED-PACKS-R097.2.7.2).
    ExternalTermUnmapped,
    // A proof payload's digests do not verify against the registered prover
    // backend; the payload is refused and the pack imports without that
    // justification (MEDULLA-LEAN-JUSTIFICATION-R005). Reserved for actual
    // digest mismatches — a non-passing receipt never launders into this
    // code (MEDULLA-LEAN-JUSTIFICATION-R007 rule 5).
    ProofDigestMismatch,
    // The connector's check answered, but its receipt is not a passing,
    // sorry-free receipt (a failing verdict, a `sorry` marker or a malformed
    // receipt): the payload stays unverified and the pack imports without
    // that justification (MEDULLA-LEAN-JUSTIFICATION-R005/R007 rule 5).
    ProofNotProven,
    // The registered prover backend could not verify a proof payload
    // (absent or mismatched toolchain, crash, timeout): the payload stays
    // unverified and the pack imports without that justification
    // (MEDULLA-LEAN-JUSTIFICATION-R005).
    ProverUnavailable,
    // The prover backend work for a proof payload exhausted the derivation
    // budget; the payload stays unverified and the pack imports without that
    // justification (MEDULLA-LEAN-JUSTIFICATION-R005).
    ProverBudgetExceeded,
    // A prompt names a tool or a skill the pack does not hold: its agent template is stored
    // without it (MEDULLA-TYPED-PACKS-R106.14).
    PromptNameMissing,
    // The engine derives no agent template from a prompt that describes an agent; the detail
    // says why (MEDULLA-TYPED-PACKS-R106.14).
    TemplateNotDerived,
    // A prompt says something about its agent in a word the engine does not know: its agent
    // template is stored and starts nothing (MEDULLA-TYPED-PACKS-R106.14).
    TemplateBlocked,
    // A prompt gives its agent more limits than the pack before did: agents made of the earlier
    // template take no new work until they are made again (MEDULLA-TYPED-PACKS-R106.14).
    TemplateTightened,
}

/// One rejection, attributed to the entry that caused it where possible.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackViolation {
    pub code: PackViolationCode,
    #[serde(default)]
    pub uri: Option<String>,
    /// At most one kibibyte, so a rejection cannot become an exfiltration
    /// channel for the pack's own content.
    pub detail: String,
}

/// One warning, in the same shape as a violation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackWarning {
    pub code: PackWarningCode,
    #[serde(default)]
    pub uri: Option<String>,
    pub detail: String,
}

/// One verified proof payload the import recorded (MEDULLA-LEAN-
/// JUSTIFICATION-R005): a pack ontology individual whose claimed theorem-
/// statement and toolchain digests verified against the registered prover
/// backend at import. Only verified payloads are recorded; an unverified
/// payload never becomes a `PROVEN` justification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackProofJustification {
    /// The IRI of the claim the payload justifies.
    pub claim_iri: String,
    /// The verified theorem-statement digest (lowercase-hex SHA-256).
    pub theorem_digest: String,
    /// The verified toolchain digest (lowercase-hex SHA-256).
    pub toolchain_digest: String,
}

/// What an import did to each entry, counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackDispositionCounts {
    pub published: u32,
    pub revised: u32,
    pub unchanged: u32,
    pub withdrawn: u32,
    pub republished: u32,
}

/// Where the graph projection of this head stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "projection", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PackProjectionState {
    /// Nothing to project.
    None,
    /// Queued on the import outbox.
    Pending,
    Applied {
        graph: String,
        graph_version: u64,
    },
    Failed {
        code: String,
        /// What the code means, bounded to [`MAX_PROJECTION_FAILURE_DETAIL_BYTES`]. A refusal of
        /// what the pack holds names the terms of the pack at fault; every other one has a
        /// sentence that is always the same. The log mark finds the full error in the log of the
        /// server.
        #[serde(default)]
        detail: Option<String>,
    },
}

/// The longest projection failure detail a head records.
pub const MAX_PROJECTION_FAILURE_DETAIL_BYTES: usize = 1024;

/// The two fields that identify a stewardship change request, which has no id field of its
/// own (MEDULLA-TYPED-PACKS-R107.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ChangeRequestRef {
    /// The asset the change request governs.
    pub target: String,
    /// `sha256:` plus 64 lowercase hex characters of the proposed content.
    pub proposed_digest: String,
}

/// The contract diff of one import, as the answer reports it (MEDULLA-TYPED-PACKS-R107.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackReleaseEvidence {
    /// The contract digest of the release the head held; absent on a first release.
    #[serde(default)]
    pub previous_contract_digest: Option<String>,
    /// The contract digest of the release this import carries.
    pub contract_digest: String,
    /// The breaking changes found: zero for an additive release.
    pub break_count: u64,
    /// The change request a held breaking release waits behind.
    #[serde(default)]
    pub change_request: Option<ChangeRequestRef>,
}

/// The durable receipt of one landed import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackImportReceipt {
    pub schema_version: u16,
    pub tenant_id: String,
    pub connector: ResourceId,
    pub binding_revision: u64,
    pub pack_digest: Digest256,
    /// The digest of what the connector declares, without the catalog binding.
    pub content_digest: Digest256,
    pub catalog: McpCatalogSnapshotBinding,
    #[serde(default)]
    pub previous_pack_digest: Option<Digest256>,
    pub record_id: String,
    pub batch_id: String,
    pub committed_version: u64,
    pub counts: PackDispositionCounts,
    pub warnings: BoundedVec<PackWarning, 256>,
    /// The proof payloads whose digests verified against the registered prover
    /// backend at import (MEDULLA-LEAN-JUSTIFICATION-R005); empty when the pack
    /// carries none. Refused payloads are named by their warning code instead.
    #[serde(default)]
    pub proof_justifications: Vec<PackProofJustification>,
    pub projection: PackProjectionState,
    /// SHA-256 of the shapes compiled from the pack's object-model declarations;
    /// absent when the pack declares none (MEDULLA-TYPED-PACKS-R650.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_model_shape_digest: Option<Digest256>,
    /// What the import did to each seed part; absent when the pack carries none
    /// (MEDULLA-TYPED-PACKS-R104.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<super::SeedImportReceipt>,
    /// The contract diff the import applied (MEDULLA-TYPED-PACKS-R107.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<PackReleaseEvidence>,
    /// The skill graph conformance the import checked: every rule id and the violation
    /// list; absent when the pack holds no graph skill (MEDULLA-TYPED-PACKS-R700.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conformance: Option<super::skill_graph::ConformanceReport>,
}

/// What one import attempt produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PackImportResult {
    Imported {
        receipt: Box<PackImportReceipt>,
    },
    /// Byte-identical to the current head; nothing was written.
    Unchanged {
        pack_digest: Digest256,
        binding_revision: u64,
    },
    /// Validation refused the pack. Nothing was written, and every reason is
    /// named; `budget_exhausted` says the list is a prefix, not the whole set.
    Rejected {
        #[serde(default)]
        pack_digest: Option<Digest256>,
        violations: BoundedVec<PackViolation, 256>,
        budget_exhausted: bool,
        /// The diff of a breaking release held behind a change request; set only for
        /// that refusal (MEDULLA-TYPED-PACKS-R107.5).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        held: Option<PackReleaseEvidence>,
    },
}

/// The current head, as `status` reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackHeadView {
    pub binding_revision: u64,
    pub pack_digest: Digest256,
    /// The digest of what the connector declares, without the catalog binding.
    pub content_digest: Digest256,
    pub catalog: McpCatalogSnapshotBinding,
    #[serde(default)]
    pub server_contract_version: Option<String>,
    pub server_package_version: String,
    pub record_id: String,
    /// The record id the graph projection currently exposes, when it lags the
    /// committed one.
    #[serde(default)]
    pub visible_record_id: Option<String>,
    pub committed_at_ms: u64,
}

/// How many members the connector has, by lifecycle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackMemberCounts {
    pub published: u32,
    pub withdrawn: u32,
    pub retired: u32,
}

/// One connector's pack state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackStatus {
    pub schema_version: u16,
    pub tenant_id: String,
    pub connector: ResourceId,
    #[serde(default)]
    pub head: Option<PackHeadView>,
    pub members: PackMemberCounts,
    #[serde(default)]
    pub last_receipt: Option<PackImportReceipt>,
    pub warnings: BoundedVec<PackWarning, 256>,
    /// Who may publish this connector's packs. Served only to pack-control and
    /// administrative callers: to everyone else it is another tenant's
    /// operational detail.
    #[serde(default)]
    pub importer: Option<String>,
    pub projection: PackProjectionState,
    /// The breaking release that waits for its change request, and those that ended before they
    /// served, oldest first (MEDULLA-TYPED-PACKS-R107.2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held_releases: Vec<super::contract_version::HeldPackRelease>,
}

/// What a bind or unbind committed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackBindingResult {
    pub schema_version: u16,
    pub tenant_id: String,
    pub connector: ResourceId,
    #[serde(default)]
    pub importer: Option<String>,
    pub bound_by: String,
    pub bound_at_ms: u64,
    pub batch_id: String,
    pub committed_version: u64,
}

/// What approving one held source declaration committed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackSourceApprovalResult {
    pub schema_version: u16,
    pub tenant_id: String,
    pub connector: ResourceId,
    pub head: PackHeadRef,
    pub registration: PackSourceRegistration,
    pub contract_digest: Digest256,
    pub batch_id: String,
    pub committed_version: u64,
}

/// What a retire committed, entry by entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackRetireResult {
    pub schema_version: u16,
    pub tenant_id: String,
    pub connector: ResourceId,
    /// The retired components as ordered pages (MEDULLA-TYPED-PACKS-R023.1).
    pub retired_pages: Vec<super::PackRetiredPage>,
    pub batch_id: String,
    pub committed_version: u64,
    /// The published agents that take no new work any more, because one of the retired prompts
    /// frames them, as they are when the answer is made (MEDULLA-TYPED-PACKS-R106.14). Absent for
    /// a caller that may not read the Agent Library.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<PackRetiredAgents>,
    /// The entries are retired and the agents could not be listed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agents_unlisted: bool,
}

/// The agents a retired prompt framed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackRetiredAgents {
    pub count: u64,
    /// The first of them by id. The list of the Agent Library holds all.
    pub first: Vec<PackRetiredAgent>,
}

/// One agent a retired prompt framed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackRetiredAgent {
    pub agent_id: String,
    pub entry_revision: u64,
}

/// What one body-reconciliation sweep found and released.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackBodyReconcileReport {
    pub schema_version: u16,
    pub tenant_id: String,
    pub scanned: u64,
    pub orphaned: u64,
    pub released: u64,
    /// When the next sweep may usefully run. A sweep that is called back
    /// sooner does the same scan for nothing.
    pub next_run_after_ms: u64,
}

closed_error_codes! {
    /// Write-time refusals. Unlike a [`PackViolation`] these are not about the
    /// pack's content, so they travel as error responses rather than as part
    /// of a result a caller would otherwise store.
    pub enum PackWriteErrorCode {
        /// The head moved between the caller's read and its import.
        PackHeadConflict => "PACK_HEAD_CONFLICT",
        /// The projection plan the import was built against is stale.
        PackPlanStale => "PACK_PLAN_STALE",
        /// A section the index pins is not in the archive store.
        BodyMissing => "BODY_MISSING",
        /// The pack names a component id the engine owns.
        ReservedComponentId => "RESERVED_COMPONENT_ID",
        /// The same idempotency key was reused for different content.
        IdempotencyConflict => "IDEMPOTENCY_CONFLICT",
        /// The requested source declaration is absent from the current pack head.
        SourceRegistrationNotFound => "SOURCE_REGISTRATION_NOT_FOUND",
        /// The request's source body digest does not match the current member.
        SourceContractMismatch => "SOURCE_CONTRACT_MISMATCH",
        /// The connector's importer binding names no principal the engine resolves; it
        /// imports and projects nothing until an administrator rebinds it
        /// (MEDULLA-TYPED-PACKS-R074.2).
        ConnectorPackImporterUnresolved => "CONNECTOR_PACK_IMPORTER_UNRESOLVED",
        /// A statement names a pack digest that is not the one of the current head
        /// (MEDULLA-TYPED-PACKS-R106.10).
        PackDigestMismatch => "PACK_DIGEST_MISMATCH",
        /// Nobody may import the described pack any more.
        PackNotApproved => "PACK_NOT_APPROVED",
        /// A statement says that a tool does less than its pack says.
        EffectLooserThanPack => "EFFECT_LOOSER_THAN_PACK",
        /// A digest in a statement is the one of an empty value, so it proves nothing.
        EmptyEvidence => "EMPTY_EVIDENCE",
        /// The live MCP server registration is not the one the catalog attester observed: its
        /// registry revision or digest moved, or it is no longer enabled.
        McpRegistrationStale => "MCP_REGISTRATION_STALE",
        /// The live MCP server registration's URL or resources differ from the configuration
        /// the attester digested.
        McpRegistrationConfigChanged => "MCP_REGISTRATION_CONFIG_CHANGED",
    }
}
