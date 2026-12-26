//! Retrieval learning over the decision log (EH-394, EH-395, EH-396).
//!
//! A retrieval-plan decision (`QuestionKind::RetrievalPlan`, EH-029) is
//! committed to the log like any other. What the run then RETURNED and which
//! of those units the answer CITED is attested by the committing principal as
//! a [`RetrievalOutcome`] joined to that record. Nothing learned from it is a
//! label until an independent evaluation of the same record exists (EH-016):
//! an observation or better, produced by neither the selected agent, its lease
//! holder nor the principal that attested the outcome, traced at or above the
//! fidelity floor, not censored.
//!
//! From the joined log the engine derives, without any model, and serves as
//! reserved read-only SQL relations of the decision views (EH-066 pattern):
//! * durable hard negatives -- returned, uncited units that outranked a cited
//!   one in an independently judged successful run (EH-395);
//! * per content-class usage -- how often each class was returned and cited,
//!   k-anonymised by the policy's `min_support` (read by AU's admission
//!   feedback, EH-398);
//! * proven retrieval paths -- typed, data-independent plan templates keyed by
//!   task class and composed schema identity, with their judged successes and
//!   failures (EH-394). A template is a PLAN, never cached rows: row-level
//!   security is re-applied every time one runs.
//!
//! Every read filters by the joined record's own visibility first, so a
//! learned artefact never reveals a unit, a count or a path the reader could
//! not already see.

use serde::{Deserialize, Serialize};

use super::log::LogOpClass;
use super::retrieval_adapter::{AdapterFitRequest, AdapterFitted};
use medulla_decision_policy_types::decision::statistical::retrieval_pointer::PointerState;
use medulla_decision_types::decision::statistical::retrieval_generation::{
    GenerationEvalRequest, GenerationEvaluated,
};
use medulla_decision_types::decision::statistical::MAX_QUERY_DIMENSIONS;
use medulla_method_contract::contract::BoundedVec;

/// Format identity of every retrieval-learning body.
pub const RETRIEVAL_LEARNING_SCHEMA_VERSION: u16 = 1;
/// Most evidence units one outcome may report.
pub const MAX_RETURNED_EVIDENCE: usize = 256;
/// Most hops one path template may declare.
pub const MAX_PATH_EDGES: usize = 8;

/// One evidence unit a retrieval returned, in rank order (index 0 = rank 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ReturnedEvidence {
    pub evidence_id: String,
    /// The ingestion content class of the unit (AU's admission table), when
    /// known; read by the per-class usage aggregate.
    #[serde(default)]
    pub content_class: Option<String>,
    /// The unit's raw scorer output in parts per million, when the run
    /// recorded it; read by the rerank calibration fit (R822).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_score_ppm: Option<u32>,
    /// The retrieval source that produced the unit (a connector or index
    /// id); the per-source trust posterior is kept under it
    /// (MEDULLA-DECISION-ENGINE-R821).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// A fixed-point query vector: component `i` is `q16[i] / 2^16`, in the
/// embedding space whose `EmbeddingSpaceRef::digest` is `space_digest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct QueryVector {
    pub space_digest: String,
    pub q16: BoundedVec<i32, MAX_QUERY_DIMENSIONS>,
}

/// One hop sequence of a path template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PathEdge {
    pub relationship: String,
    pub min_hops: u8,
    pub max_hops: u8,
}

/// How a path template orders what it reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PathRank {
    /// Topology order only.
    Unranked,
    /// Vector similarity to the bound query.
    Vector,
    /// BM25 over the bound query text.
    Text,
    /// Reciprocal-rank fusion of the vector and text legs.
    FuseRrf,
}

/// The type of one slot a template binds at run time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SlotType {
    QueryText,
    QueryVector,
    AnchorId,
    ClassIri,
}

/// A typed, parameterised, data-independent retrieval plan (EH-394). It names
/// schema terms and slot types only -- never a row -- so it stays valid for as
/// long as the composed schema it was proven under (`composed_digest`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RetrievalPathTemplate {
    /// The task class the run served (an IRI).
    pub task_class: String,
    /// The composed GraphSchema identity the plan's terms resolve under.
    pub composed_digest: String,
    /// The retrieval policy version the run used.
    pub policy_version: String,
    pub anchor_class: String,
    #[serde(default)]
    pub edges: BoundedVec<PathEdge, MAX_PATH_EDGES>,
    pub rank: PathRank,
    #[serde(default)]
    pub slots: BoundedVec<SlotType, 8>,
    /// The skill component the run executed with (topology -> skill, read by
    /// AU's `graph.assemble()`).
    #[serde(default)]
    pub skill_ref: Option<String>,
}

/// What one retrieval run returned and cited, attested by the principal that
/// committed its plan decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RetrievalOutcome {
    /// The committed retrieval-plan record this run executed.
    pub record_id: String,
    #[serde(default)]
    pub returned: BoundedVec<ReturnedEvidence, MAX_RETURNED_EVIDENCE>,
    /// The returned units the answer used; a subset of `returned`.
    #[serde(default)]
    pub cited: BoundedVec<String, MAX_RETURNED_EVIDENCE>,
    /// The query vector the run ranked with, for adapter fitting (EH-396).
    #[serde(default)]
    pub query: Option<QueryVector>,
    /// The plan template the run executed, when it was a typed path.
    #[serde(default)]
    pub path: Option<RetrievalPathTemplate>,
    /// The scorer version whose raw scores `returned` carries (R822).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scorer_version: Option<String>,
}

fn unique<'a>(ids: impl Iterator<Item = &'a str>) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    ids.into_iter().all(|id| !id.is_empty() && seen.insert(id))
}

fn check_path(path: &RetrievalPathTemplate) -> Result<(), String> {
    let named = [
        &path.task_class,
        &path.composed_digest,
        &path.policy_version,
        &path.anchor_class,
    ];
    if named.iter().any(|value| value.is_empty()) {
        return Err("a path template names its task, schema, policy and anchor".to_string());
    }
    let bounded = path.edges.iter().all(|edge| {
        !edge.relationship.is_empty() && edge.min_hops <= edge.max_hops && edge.max_hops <= 8
    });
    if !bounded {
        return Err("a path edge is a named relationship with 0 <= min <= max <= 8".to_string());
    }
    Ok(())
}

impl RetrievalOutcome {
    /// The validating check: unique returned ids, cited within returned, a
    /// non-empty query in a named space, a well-formed template.
    pub fn check(&self) -> Result<(), String> {
        if self.record_id.is_empty() {
            return Err("a retrieval outcome names its record".to_string());
        }
        if !unique(self.returned.iter().map(|e| e.evidence_id.as_str())) {
            return Err("returned evidence ids must be non-empty and unique".to_string());
        }
        let returned: std::collections::BTreeSet<&str> = self
            .returned
            .iter()
            .map(|e| e.evidence_id.as_str())
            .collect();
        let cited_ok = unique(self.cited.iter().map(String::as_str))
            && self.cited.iter().all(|id| returned.contains(id.as_str()));
        if !cited_ok {
            return Err("cited ids must be unique and among the returned ids".to_string());
        }
        if let Some(query) = &self.query {
            if query.space_digest.is_empty() || query.q16.is_empty() {
                return Err("a query vector names its space and is non-empty".to_string());
            }
        }
        self.path.as_ref().map_or(Ok(()), check_path)
    }

    /// The 1-based rank of `evidence_id` among the returned units.
    pub fn rank_of(&self, evidence_id: &str) -> Option<u32> {
        let index = self
            .returned
            .iter()
            .position(|e| e.evidence_id == evidence_id)?;
        u32::try_from(index + 1).ok()
    }
}

/// A stored outcome and who attested it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StoredRetrievalOutcome {
    pub outcome: RetrievalOutcome,
    /// The verified principal that attested it: the record's committer.
    pub producer: String,
    pub recorded_at_ms: u64,
}

/// One returned, uncited unit that outranked a cited one in an independently
/// judged successful run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct HardNegative {
    pub record_id: String,
    pub evidence_id: String,
    /// Its 1-based rank in the run.
    pub rank: u32,
    /// How many cited units it outranked.
    pub outranked_cited: u32,
}

/// How often one content class was returned and cited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ClassUsage {
    pub content_class: String,
    pub returned: u64,
    pub cited: u64,
}

/// One template with its judged record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProvenPath {
    /// `sha256:<hex>` of the template (domain `eg/retrieval-path/v1`).
    pub template_digest: String,
    pub template: RetrievalPathTemplate,
    /// Independently judged successful runs; at least one, or it is absent.
    pub successes: u64,
    pub failures: u64,
}

/// Which governed pointer a move names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "pointer", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PointerRef {
    /// The query adapter a graph serves (EH-396).
    Adapter { graph: String },
    /// The adapter one scope of a graph serves (MEDULLA-DECISION-ENGINE-R174.7.1).
    ScopedAdapter {
        graph: String,
        scope: super::retrieval_adapter::AdapterScope,
    },
    /// The embedding generation a logical graph resolves to (EH-397).
    Generation { logical: String },
    /// The rerank calibration curve of one scorer version
    /// (MEDULLA-DECISION-ENGINE-R822).
    RerankCalibration { scorer_version: String },
    /// The champion of one revision subject, keyed `champion:<kind>:<ref>`
    /// (MEDULLA-DECISION-ENGINE-R805.3).
    Champion {
        subject: medulla_decision_policy_types::decision::held_out::RevisionSubject,
    },
}

/// How a pointer moves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "movement", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PointerMovement {
    /// To `target` (an adapter digest, a shadow graph), with the passing
    /// receipt that qualified exactly it.
    Activate {
        target: String,
        receipt_digest: String,
    },
    /// Back to the target active before the current one.
    Rollback,
}

/// The one retrieval-learning WRITE (`DecisionLog.learn`): each variant
/// records new decision or evaluation evidence -- an attested run outcome, a
/// fitted adapter with its held-out receipt, a generation receipt, an audited
/// pointer move. Every READ of what was learned is a reserved SQL relation of
/// the decision views (`decision_retrieval_outcomes`,
/// `decision_hard_negatives`, `decision_class_usage`, `decision_proven_paths`,
/// `decision_pointers`), never an op.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "write", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum LearningWrite {
    /// Attest what a committed retrieval run returned and cited.
    RecordOutcome { outcome: Box<RetrievalOutcome> },
    /// Fit a query-side adapter and receipt it on a held-out split.
    FitAdapter { request: Box<AdapterFitRequest> },
    /// Monitor the active adapter of a scope and roll it back when it hurts.
    MonitorAdapter {
        request: Box<super::retrieval_adapter::AdapterMonitorRequest>,
    },
    /// Dual-serve judged runs against a shadow generation and receipt it.
    EvaluateGeneration { request: Box<GenerationEvalRequest> },
    /// Run one re-embedding cycle: re-embed the shadow generation in
    /// checkpointed batches, evaluate it and activate it on a passing receipt.
    RunGenerationCycle {
        request: Box<medulla_decision_types::decision::statistical::retrieval_generation::GenerationCycleRequest>,
    },
    /// Refresh a logical graph from a search source.
    RefreshFreshness {
        request: Box<medulla_decision_policy_types::decision::statistical::retrieval_refresh::FreshnessRefresh>,
    },
    /// Record a delegated run's answer, cited rows and per-step rewards
    /// (MEDULLA-DECISION-ENGINE-R100.102.1).
    RunOutcome {
        outcome: Box<medulla_decision_types::decision::statistical::run_credit::RunOutcome>,
    },
    /// Store one batch of distilled teacher scores for a scorer revision
    /// (MEDULLA-DECISION-ENGINE-R147.3).
    UploadDistilledScores {
        upload: Box<medulla_decision_statistical_types::decision::statistical::distilled::DistilledUpload>,
    },
    /// Evaluate the drift monitors of a logical graph and schedule one refresh plan for the
    /// shards that fire (MEDULLA-DECISION-ENGINE-R174.8.3).
    EvaluateDrift {
        logical_graph: String,
        /// The capacity cell the background analytics lease is drawn from.
        capacity_cell: String,
        /// How soon the scheduled plan runs; `on_demand` is governance at
        /// schedule time too (MEDULLA-DECISION-ENGINE-R174.8.4).
        #[serde(
            default = "default_refresh_priority",
            skip_serializing_if = "is_default_refresh_priority"
        )]
        priority: medulla_decision_policy_types::decision::statistical::retrieval_drift::RefreshPriority,
    },
    /// Register or replace the drift policy of a logical graph
    /// (MEDULLA-DECISION-ENGINE-R174.8.4).
    RegisterDriftPolicy {
        logical_graph: String,
        region_budget: u32,
    },
    /// Execute a scheduled refresh plan: re-embed its regions and swap the
    /// generation of its shards (MEDULLA-DECISION-ENGINE-R174.8.4).
    RefreshDrift {
        logical_graph: String,
        plan_digest: String,
        /// The capacity cell the background analytics lease is drawn from.
        capacity_cell: String,
    },
    /// Fit the isotonic rerank calibration curve of one scorer version from
    /// judged outcomes (MEDULLA-DECISION-ENGINE-R822).
    FitCalibration {
        request: Box<super::retrieval_calibration::CalibrationFitRequest>,
    },
    /// Record one feedback event on a committed retrieval-plan record
    /// (MEDULLA-DECISION-ENGINE-R100.1.1).
    RecordFeedback {
        event: Box<medulla_decision_types::decision::statistical::feedback::FeedbackEvent>,
    },
    /// Record one run of a rendered skill package and whether it passed
    /// (MEDULLA-DECISION-ENGINE-R160.3).
    PackageRun {
        run: Box<medulla_decision_types::decision::package_validation::RunHistoryEntry>,
    },
    /// Record the paired rollouts of a skill-revision challenger against its
    /// champion; answers the held-out evidence they carry
    /// (MEDULLA-DECISION-ENGINE-R654.3).
    RecordRollouts {
        set: Box<medulla_decision_policy_types::decision::skill_evolution::RolloutSet>,
    },
    /// Record the runs of one skill's ablation: the identical runs set the noise band and the
    /// paired with-and-without runs are stored as rollout rows; answers the band, the verdict and
    /// the rollout evidence (MEDULLA-DECISION-ENGINE-R712.3).
    RecordAblation {
        record: Box<medulla_decision_policy_types::skill_eval::AblationRecord>,
    },
    /// Put a canary split in force after a `ramp` or `hold` verdict, or take it off after a
    /// `rollback`: the champion pointer read of the skill returns it
    /// (MEDULLA-DECISION-ENGINE-R712.3).
    RecordCanary {
        canary: Box<medulla_decision_policy_types::skill_eval::SkillCanary>,
        verdict: medulla_decision_policy_types::skill_eval::CanaryVerdict,
    },
    /// Record the program a skill was compiled into for one model. When the model revision
    /// differs from the one recorded, the other compiled rows of that model become stale and one
    /// draft revision per row is filed (MEDULLA-DECISION-ENGINE-R712.3).
    RecordModelCompile {
        /// The graph whose model catalog names `compile.model_ref`.
        graph: String,
        compile: Box<medulla_decision_policy_types::skill_eval::ModelCompile>,
        /// The revision of the model now in force.
        model_revision: String,
    },
    /// Fit the residual-quantization encoder of one item catalog: the embedded
    /// nodes of the graph `catalog_ref` names, as the caller may see them
    /// (MEDULLA-DECISION-ENGINE-R175.8).
    FitCatalogEncoder { catalog_ref: String },
    /// Store one session note of a successful run in `graph`, recalled by
    /// `MemoryRecall` (MEDULLA-DECISION-ENGINE-R150.3).
    RecordSessionNote {
        graph: String,
        note: Box<medulla_work_types::memory::SessionNoteBody>,
    },
    /// Record the review receipt of a policy candidate set: checked against the candidate
    /// nodes of `graph` and the invariant generation in force, stored once under its receipt
    /// digest, and answered as the `ReviewApproval` evidence a `GovernedSet` promotion reads
    /// (MEDULLA-ORCH-VOCAB-R012.8).
    RecordPolicyReview {
        graph: String,
        review: Box<medulla_types::policy_document::PolicyReview>,
    },
    /// Move a governed pointer.
    MovePointer {
        pointer: PointerRef,
        movement: PointerMovement,
    },
}

impl LearningWrite {
    /// The authorization class: attesting a run is the committer's own write;
    /// everything that can change what the engine serves is governance.
    pub fn class(&self) -> LogOpClass {
        match self {
            Self::RecordOutcome { .. }
            | Self::RunOutcome { .. }
            | Self::RecordFeedback { .. }
            | Self::PackageRun { .. }
            | Self::RecordSessionNote { .. }
            | Self::RecordRollouts { .. }
            | Self::RecordAblation { .. } => LogOpClass::Write,
            Self::FitAdapter { .. }
            | Self::MonitorAdapter { .. }
            | Self::FitCalibration { .. }
            | Self::FitCatalogEncoder { .. }
            | Self::RecordPolicyReview { .. }
            | Self::EvaluateGeneration { .. }
            | Self::RunGenerationCycle { .. }
            | Self::RefreshFreshness { .. }
            | Self::UploadDistilledScores { .. }
            | Self::EvaluateDrift { .. }
            | Self::RegisterDriftPolicy { .. }
            | Self::RefreshDrift { .. }
            | Self::RecordCanary { .. }
            | Self::RecordModelCompile { .. }
            | Self::MovePointer { .. } => LogOpClass::Govern,
        }
    }
}

fn default_refresh_priority(
) -> medulla_decision_policy_types::decision::statistical::retrieval_drift::RefreshPriority {
    medulla_decision_policy_types::decision::statistical::retrieval_drift::RefreshPriority::Downtime
}

fn is_default_refresh_priority(
    priority: &medulla_decision_policy_types::decision::statistical::retrieval_drift::RefreshPriority,
) -> bool {
    *priority == default_refresh_priority()
}

/// What one learning write recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "recorded", rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum LearningRecorded {
    Outcome(Box<StoredRetrievalOutcome>),
    Fitted(Box<AdapterFitted>),
    Monitored(Box<super::retrieval_adapter::AdapterMonitored>),
    Calibration(Box<super::retrieval_calibration::CalibrationFitted>),
    Generation(Box<GenerationEvaluated>),
    Cycle(Box<medulla_decision_types::decision::statistical::retrieval_generation::GenerationCycleJob>),
    Pointer(Box<PointerState>),
    Run(Box<medulla_decision_types::decision::statistical::run_credit::RunCreditReceipt>),
    Refreshed(Box<medulla_decision_policy_types::decision::statistical::retrieval_refresh::FreshnessReceipt>),
    /// The scorer manifest after a distilled score upload.
    DistilledScores(Box<medulla_decision_statistical_types::decision::statistical::distilled::DistilledScorerManifest>),
    Drift(Box<medulla_decision_policy_types::decision::statistical::retrieval_drift::DriftEvaluated>),
    /// The drift policy after a `RegisterDriftPolicy` write.
    DriftPolicy(Box<medulla_decision_policy_types::decision::statistical::retrieval_drift::DriftPolicyNode>),
    /// The receipt of an executed refresh plan.
    DriftRefreshed(Box<medulla_decision_policy_types::decision::statistical::retrieval_drift::DriftRefreshed>),
    /// The stored feedback event after a `RecordFeedback` write.
    Feedback(Box<medulla_decision_types::decision::statistical::feedback::StoredFeedback>),
    /// The package run row after a `PackageRun` write.
    PackageRun(Box<medulla_decision_types::decision::package_validation::RunHistoryEntry>),
    /// The held-out evidence of the rollout set a `RecordRollouts` write stored.
    Rollouts(Box<medulla_decision_policy_types::decision::held_out::HeldOutEvidence>),
    /// The noise band, verdict and rollout evidence of a `RecordAblation` write.
    Ablation(Box<medulla_decision_policy_types::skill_eval::AblationRecorded>),
    /// The canary split after a `RecordCanary` write.
    Canary(Box<medulla_decision_policy_types::skill_eval::CanaryRecorded>),
    /// The compile row and the stale rows of a `RecordModelCompile` write.
    ModelCompile(Box<medulla_decision_policy_types::skill_eval::ModelCompileRecorded>),
    /// The `ReviewApproval` evidence of the policy review a `RecordPolicyReview` write stored.
    PolicyReview(Box<medulla_decision_policy_types::decision::held_out::HeldOutEvidence>),
    /// The encoder a `FitCatalogEncoder` write stored.
    CatalogEncoder(Box<medulla_decision_statistical_types::decision::item_recommendation::CatalogEncoderFitted>),
    /// The session note a `RecordSessionNote` write stored.
    SessionNote(Box<medulla_work_types::memory::SessionNoteStored>),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(returned: &[&str], cited: &[&str]) -> RetrievalOutcome {
        RetrievalOutcome {
            record_id: "r1".to_string(),
            returned: BoundedVec::new(
                returned
                    .iter()
                    .map(|id| ReturnedEvidence {
                        evidence_id: id.to_string(),
                        content_class: None,
                        source: None,
                        raw_score_ppm: None,
                    })
                    .collect(),
            )
            .unwrap(),
            cited: BoundedVec::new(cited.iter().map(|id| id.to_string()).collect()).unwrap(),
            query: None,
            path: None,
            scorer_version: None,
        }
    }

    #[test]
    fn cited_units_are_unique_and_among_the_returned_ones() {
        assert!(outcome(&["a", "b"], &["b"]).check().is_ok());
        assert!(outcome(&["a", "a"], &[]).check().is_err());
        assert!(outcome(&["a"], &["z"]).check().is_err());
        assert!(outcome(&["a", "b"], &["b", "b"]).check().is_err());
        assert_eq!(outcome(&["a", "b"], &[]).rank_of("b"), Some(2));
    }

    #[test]
    fn a_path_template_bounds_its_hops() {
        let mut o = outcome(&["a"], &["a"]);
        o.path = Some(RetrievalPathTemplate {
            task_class: "urn:task:q".to_string(),
            composed_digest: "sha256:x".to_string(),
            policy_version: "1".to_string(),
            anchor_class: "Doc".to_string(),
            edges: BoundedVec::new(vec![PathEdge {
                relationship: "CITES".to_string(),
                min_hops: 2,
                max_hops: 1,
            }])
            .unwrap(),
            rank: PathRank::Vector,
            slots: BoundedVec::default(),
            skill_ref: None,
        });
        assert!(o.check().is_err());
    }
}
