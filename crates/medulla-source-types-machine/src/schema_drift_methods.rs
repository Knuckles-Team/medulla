//! The served schema drift records and repair approval (MEDULLA-TYPED-PACKS-R806).
//!
//! A delivery that breaks an approved contract is quarantined (R715). The quarantine node
//! keeps one [`DriftEvidence`] per drifted stream: the classification report and the inferred
//! record SHAPE (field names and JSON types, never a record value). The four served methods
//! read that evidence under the caller's tenant, derive the repair candidate from it, verify
//! the candidate against the graph without installing it, and activate it only on an approval
//! bound to the candidate digest.

use serde::{Deserialize, Serialize};

use medulla_catalog_types::graph_schema::drift::{DriftReport, InferredRecordShape};
use medulla_catalog_types::graph_schema::repair::RecordContract;
use medulla_catalog_types::graph_schema::shadow_branch::ShadowCheckSummary;
use medulla_types_contract::contract::ResourceId;

/// The node type of a quarantined delivery (MEDULLA-INGEST-WORKER-R003.10.1).
pub const SOURCE_QUARANTINE_TYPE: &str = "SourceQuarantine";
/// The quarantine node property holding the [`DriftEvidenceRecord`] of a drift quarantine.
pub const DRIFT_EVIDENCE_PROPERTY: &str = "drift_evidence";

/// No quarantined drift of this tenant has that id (or names that stream). One body for an
/// unknown drift and another tenant's drift.
pub const DRIFT_NOT_FOUND: &str = "DRIFT_NOT_FOUND";
/// The approval is absent, still pending, refused, expired or binds another candidate.
pub const REPAIR_APPROVAL_MISSING: &str = "REPAIR_APPROVAL_MISSING";
/// The approved digest is not the digest of the candidate the drift derives.
pub const REPAIR_DIGEST_MISMATCH: &str = "REPAIR_DIGEST_MISMATCH";

/// One drifted stream of a quarantined delivery: the classification and the inferred shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DriftEvidence {
    /// The stream that drifted.
    pub stream: ResourceId,
    /// The classification of the drift.
    pub report: DriftReport,
    /// The record shape the drifted delivery inferred.
    pub shape: InferredRecordShape,
}

/// The stored value of the `drift_evidence` property of a quarantine node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DriftEvidenceRecord {
    /// The connector the quarantined delivery came from.
    pub connector: ResourceId,
    /// The drifted streams of the delivery.
    pub streams: Vec<DriftEvidence>,
}

/// One stream of a drift as the served reads show it: the report, never the shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DriftStreamView {
    /// The drifted stream.
    pub stream: ResourceId,
    /// The classification of the drift.
    pub report: DriftReport,
}

/// One quarantined delivery with its drifted streams.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DriftRecordView {
    /// The id of the quarantine node.
    pub drift_id: String,
    /// The connector the quarantined delivery came from.
    pub connector: ResourceId,
    /// The delivery digest the quarantine was parked under.
    pub source_digest: String,
    /// The drifted streams of the delivery.
    pub streams: Vec<DriftStreamView>,
}

/// `SchemaDriftList`: the quarantined drifts of the caller's tenant.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SchemaDriftListRequest {
    /// Keep only the drifts of this stream.
    #[serde(default)]
    pub stream: Option<ResourceId>,
    /// The `next_cursor` of the previous page.
    #[serde(default)]
    pub cursor: Option<String>,
    /// How many entries the page holds, at most and without a word 500.
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
/// The answer of `SchemaDriftList`.
pub struct SchemaDriftListAnswer {
    /// The quarantined drifts, each with its drifted streams.
    pub drifts: Vec<DriftRecordView>,
    /// The cursor of the next page; there exactly when another entry follows.
    #[serde(default)]
    pub next_cursor: Option<String>,
}

/// `SchemaDriftGet`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
/// The reference of one drift: `SchemaDriftGet` reads it by id.
pub struct SchemaDriftRef {
    /// The id of the quarantine node.
    pub drift_id: String,
}

/// `SchemaRepairPropose` and the target of an approval: one stream of one drift.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SchemaRepairTarget {
    /// The id of the quarantine node.
    pub drift_id: String,
    /// The drifted stream the repair targets.
    pub stream: ResourceId,
}

/// The repair candidate a drift derives, with what the shadow check found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SchemaRepairPreview {
    /// The id of the quarantine node.
    pub drift_id: String,
    /// The drifted stream the candidate repairs.
    pub stream: ResourceId,
    /// The `approved:<stream>` key the candidate attaches under.
    pub source_id: String,
    /// The repair candidate the drift derives.
    pub candidate: RecordContract,
    /// The digest an approval grant must bind.
    pub candidate_digest: String,
    /// The composed schema digest after the shadow check: unchanged, nothing was applied.
    pub composed_digest: String,
    /// What the shadow check found in the graph's current data, as counts: a candidate with
    /// violations is shown with them here and refused at approval.
    pub shadow_check: ShadowCheckSummary,
    /// True when the candidate was applied; a preview never applies it.
    pub applied: bool,
}

/// `SchemaRepairApprove`: the approval receipt bound to the candidate digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SchemaRepairApproveRequest {
    /// The id of the quarantine node.
    pub drift_id: String,
    /// The drifted stream the approval covers.
    pub stream: ResourceId,
    /// The candidate digest the approval binds; must be the digest the drift derives.
    pub proposal_digest: String,
    /// The consumed `action.approval` lease of the caller's tenant.
    pub approval_lease_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
/// The answer of `SchemaRepairApprove`: the repair that was approved.
pub struct SchemaRepairApproved {
    /// The id of the quarantine node.
    pub drift_id: String,
    /// The drifted stream that was repaired.
    pub stream: ResourceId,
    /// The digest of the candidate the approval bound.
    pub candidate_digest: String,
    /// False when the candidate was already the contract in force: nothing was written.
    pub activated: bool,
    /// The composed schema digest after the approval.
    pub composed_digest: String,
}

impl SchemaRepairApproveRequest {
    /// Refuse a request that names no approval before anything is read.
    pub fn validate(&self) -> Result<(), String> {
        if self.approval_lease_id.trim().is_empty() {
            return Err(format!(
                "{REPAIR_APPROVAL_MISSING}: an activation names its approval receipt"
            ));
        }
        medulla_catalog_types::graph_schema::approval::validate_approval_lease_id(
            &self.approval_lease_id,
        )
    }
}
