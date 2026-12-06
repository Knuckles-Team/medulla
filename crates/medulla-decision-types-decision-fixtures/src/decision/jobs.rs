//! The two admin jobs behind a calibrated decision head: fitting one, and
//! evaluating a candidate before it may be published.
//!
//! Both follow the `AnalyticsJob` shape -- a `submit`/`status` op pair over a
//! durable job row -- because that is how every other long-running admin task
//! on this engine is already driven, and a second shape would mean a second
//! way to lose a job.

use serde::{Deserialize, Serialize};

use super::replay::{EvalMode, EvaluationRun};
use medulla_agent_types::agent_component::DecisionPolicyRef;
use medulla_decision_policy_types::decision::delegation_quality::DelegationQualityRequest;
use medulla_decision_policy_types::decision::statistical::dataset::LabelledDataset;
use medulla_decision_types::decision::rapid_r015::{HeadKindRefusal, StatisticalHeadKind};
use medulla_decision_types::decision::statistical::head::DecisionHeadBody;
use medulla_decision_types::decision::statistical::CalibrationMethod;
use medulla_decision_types::decision::statistical::CalibrationStatement;
use {
    medulla_decision_policy_types::decision::importance_penalty::ImportanceFeatures,
    medulla_decision_policy_types::decision::importance_penalty::PenaltyObjective,
    medulla_decision_policy_types::decision::importance_penalty::PenaltyReceipt,
};
use {
    medulla_decision_policy_types::decision::statistical::ranking_eval::RetrievalRankingReceipt,
    medulla_decision_policy_types::decision::statistical::ranking_eval::RetrievalRankingRequest,
};
use {
    medulla_decision_program_types::decision::statistical::grounded_eval::GroundedAnswerRequest,
    medulla_decision_program_types::decision::statistical::grounded_eval::GroundedEvalReceipt,
};
use {
    medulla_decision_statistical_types::decision::numeric::QuantisedValue,
    medulla_decision_statistical_types::decision::numeric::UnitRationalWire,
};

use medulla_agent_types::agent_component::ComponentDependency;
pub use medulla_decision_types::decision::statistical::head::HeadKind;
use medulla_types_contract::contract::BoundedVec;

/// What kind of labels the training records carry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "regime", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum LabelRegime {
    /// Every option's outcome is known, pinned by the gold set's digest.
    FullLabel { gold_set_digest: String },
    /// Only the acted-on option's outcome is known.
    BanditLabel,
}

/// The closed record window a job reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RecordWindow {
    pub from_ms: u64,
    pub to_ms: u64,
}

/// Deterministic optimiser limits. The seed is part of the request, so a fit
/// is reproducible from its record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct OptimiserSpec {
    pub max_iterations: u32,
    pub tolerance: QuantisedValue,
    pub seed: u64,
}

/// Fit a decision head into a draft artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionFitRequest {
    pub tenant_id: String,
    pub idempotency_key: String,
    pub head_kind: HeadKind,
    pub feature_schema: ComponentDependency,
    pub policy: DecisionPolicyRef,
    pub label_regime: LabelRegime,
    pub window: RecordWindow,
    pub optimiser: OptimiserSpec,
    /// Where the labelled items come from. A full-label regime's
    /// `gold_set_digest` must equal the inline dataset's digest.
    pub source: DatasetSource,
    /// The importance penalty pulling weighted coordinates toward the parent
    /// head (R151.1); absent means an unpenalised fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub penalty: Option<PenaltyObjective>,
    /// Caller-supplied importance per feature.
    #[serde(default, skip_serializing_if = "ImportanceFeatures::is_empty")]
    pub features: ImportanceFeatures,
    /// The published head the penalty anchors to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_head: Option<ComponentDependency>,
    /// The calibration method the fit applies (MEDULLA-DECISION-ENGINE-R032.2.1).
    /// `None` keeps the ladder's current choice (conformal over temperature
    /// scaling); only `Conformal`, `Temperature` and `Isotonic` are accepted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calibration_method: Option<CalibrationMethod>,
}

impl DecisionFitRequest {
    /// Construct a fit request, admitting `head_kind` only when it routes
    /// through the closed [`StatisticalHeadKind`] registry (R015.2.1).
    ///
    /// The resident `OptionAttention` scorer is a real fitted head, but this
    /// fit job trains only the two statistical heads the ladder calibrates
    /// (`weighted_features`, `listwise_logistic`); a request naming
    /// `OptionAttention` is refused here, at construction, rather than
    /// admitted and failing deep inside the ladder's own head registry.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tenant_id: String,
        idempotency_key: String,
        head_kind: HeadKind,
        feature_schema: ComponentDependency,
        policy: DecisionPolicyRef,
        label_regime: LabelRegime,
        window: RecordWindow,
        optimiser: OptimiserSpec,
        source: DatasetSource,
        calibration_method: Option<CalibrationMethod>,
    ) -> Result<Self, HeadKindRefusal> {
        StatisticalHeadKind::from_head_kind(head_kind).ok_or_else(|| {
            HeadKindRefusal::NotAStatisticalHead {
                name: format!("{head_kind:?}"),
            }
        })?;
        Ok(Self {
            tenant_id,
            idempotency_key,
            head_kind,
            feature_schema,
            policy,
            label_regime,
            window,
            optimiser,
            source,
            penalty: None,
            features: ImportanceFeatures::default(),
            parent_head: None,
            calibration_method,
        })
    }
}

/// Where a job's labelled items come from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DatasetSource {
    /// A submitted dataset pinned by digest. The digest proves byte identity,
    /// not independent labels: served inline fit/eval results are synthetic
    /// until a separately verified gold-set authority is implemented.
    Inline { dataset: Box<LabelledDataset> },
    /// The engine's own decision log: every committed, executed record of
    /// `question_id` the caller may read, with its independent evaluations.
    /// Bandit labels only.
    Logged { question_id: String },
    /// The tenant's stored paired-comparison verdicts of trajectory-ladder
    /// decisions (`RunRecord::PairedVerdict`, MEDULLA-DECISION-ENGINE-R134.12.1):
    /// one item per verdict, over the `[width, depth]` features of the rung
    /// and the baseline, labelled by the verdict's winner. The feature schema
    /// must name exactly `width` and `depth`.
    PairedVerdicts,
}

/// Which off-policy estimator an evaluation runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum OpeEstimatorKind {
    Ips,
    ClippedIps,
    Snips,
    Switch,
    DoublyRobust,
}

/// What is being evaluated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "candidate", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum EvalCandidate {
    /// A fit job's draft artifact, pinned by content digest.
    DraftArtifact { sha256: String, length: u64 },
    /// An already-published head.
    PublishedHead { head: ComponentDependency },
}

/// Evaluate a candidate head against recorded decisions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionEvalRequest {
    pub tenant_id: String,
    pub idempotency_key: String,
    pub candidate: EvalCandidate,
    pub policy: DecisionPolicyRef,
    pub estimators: BoundedVec<OpeEstimatorKind, 8>,
    #[serde(default)]
    pub gold_set_digest: Option<String>,
    pub window: RecordWindow,
    /// Where the labelled items the candidate is evaluated on come from.
    pub source: DatasetSource,
    /// Off-policy (the default) or a walk-forward replay (EH-528).
    #[serde(default)]
    pub mode: EvalMode,
    /// The gold-set guarantee the evaluation must also meet before the head
    /// may be promoted (MEDULLA-DECISION-ENGINE-R032.2.3). Omitted when none
    /// is asked, so existing requests keep their bytes and digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gold_guarantee: Option<GoldGuarantee>,
}

/// A guarantee a gold-labelled evaluation is held to, by the question the head
/// serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum GoldGuarantee {
    /// The `resolve_entity` pair decision: empirical coverage of at least
    /// `1 - resolve_entity.alpha` over at least `resolve_entity.gold_min_pairs`
    /// gold-labelled pairs.
    ResolveEntity,
}

/// What a gold-guarantee evaluation measured, recorded on the receipt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GoldGuaranteeEvidence {
    pub guarantee: GoldGuarantee,
    /// The miscoverage level the coverage was held to: `resolve_entity.alpha`
    /// of the evaluation's policy.
    pub alpha: UnitRationalWire,
    /// Gold-labelled pairs the evaluation read.
    pub n_gold: u64,
    /// The pairs floor of the evaluation's policy.
    pub min_pairs: u64,
    /// Pairs whose prediction set held an acceptable option.
    pub covered: u64,
    /// `sha256:<hex>` of the gold set the request pinned.
    pub gold_set_digest: String,
}

/// Ask after one submitted job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionJobStatusRequest {
    pub tenant_id: String,
    pub job_id: String,
}

/// Admin-only lookup of one persisted evaluation receipt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionReceiptGetRequest {
    pub tenant_id: String,
    pub receipt_digest: String,
}

/// Admin-only, key-ordered discovery. The cursor is the last receipt digest
/// returned by the preceding page; a page may contain at most 50 receipts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionReceiptListRequest {
    pub tenant_id: String,
    #[serde(default)]
    pub after: Option<String>,
    pub limit: u16,
}

/// Time-ordered discovery of independently labelled evaluation receipts.
/// The cursor is an opaque `<20-digit-ms>:<receipt-digest>` key suffix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionReceiptTimelineRequest {
    pub tenant_id: String,
    #[serde(default)]
    pub after: Option<String>,
    pub limit: u16,
}

/// One estimator's interval on the candidate head's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct OpeEstimateView {
    pub estimator: OpeEstimatorKind,
    pub value: QuantisedValue,
    pub lower: QuantisedValue,
    pub upper: QuantisedValue,
    pub effective_sample_size: QuantisedValue,
    /// Share of logged probability mass the candidate policy does not cover.
    pub unsupported_mass: UnitRationalWire,
}

/// Full-label metrics of a candidate head, each rate an exact fraction of the
/// admitted items and each interval a Clopper-Pearson interval at `delta`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct FullLabelMetrics {
    pub n_items: u64,
    /// Top-1 lands in the acceptability set.
    pub top1_hits: u64,
    pub log_loss: QuantisedValue,
    pub brier: QuantisedValue,
    pub expected_calibration_error: QuantisedValue,
    /// Prediction set meets the acceptability set.
    pub covered: u64,
    pub coverage_lower: UnitRationalWire,
    pub coverage_upper: UnitRationalWire,
    /// Items the act rule acted on, and how many of those were wrong.
    pub acted: u64,
    pub acted_wrong: u64,
    pub act_risk_upper: UnitRationalWire,
    /// Sum of prediction-set sizes; mean = this / n_items.
    pub set_size_total: u64,
}

/// One calibration class's share of a full-label evaluation (per domain).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ClassCoverage {
    pub class_key: String,
    pub n_items: u64,
    pub covered: u64,
    /// Historical class support floor. `None` on receipts produced before
    /// per-class interval reporting was added.
    #[serde(default)]
    pub n_min: Option<u64>,
    /// Bounds are withheld until this class meets its own `n_min`.
    #[serde(default)]
    pub metrics: Option<ClassLabelMetrics>,
}

/// Full-label evidence for one class, with marginal intervals at the pinned
/// policy's `delta`. These do not assert a simultaneous guarantee across
/// classes. Act risk is unavailable when no item in the class was acted on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ClassLabelMetrics {
    pub top1_hits: u64,
    /// The pinned policy's failure probability for these intervals.
    pub delta: UnitRationalWire,
    pub coverage_lower: UnitRationalWire,
    pub coverage_upper: UnitRationalWire,
    pub acted: u64,
    pub acted_wrong: u64,
    pub act_risk_upper: Option<UnitRationalWire>,
}

/// The promotion protocol's measurements beyond [`FullLabelMetrics`]
/// (EH-295): soft accuracy and score error, abstention and accuracy on what
/// was answered, cost, stability, drift over recorded time, and per-class
/// coverage. Every rate is an exact count; `soft_accuracy` and `score_mae`
/// are means on `Q32`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PromotionMetrics {
    /// Mean probability mass on the acceptability set.
    pub soft_accuracy: QuantisedValue,
    /// Mean `|p_top - [top is acceptable]|`.
    pub score_mae: QuantisedValue,
    /// Items the act rule answered, how many of those were right, and how
    /// many it abstained on (out of distribution or below its threshold).
    pub answered: u64,
    pub answered_hits: u64,
    pub abstained: u64,
    /// Multiply-accumulates the head spent over every item (the scorer
    /// counts them; a linear head costs `options x features`).
    pub macs_total: u64,
    /// Items whose two independent reads were byte-identical.
    pub stable_items: u64,
    /// Coverage of the earlier and the later half by `recorded_at_ms`;
    /// `None` when every item carries one time and drift is not measurable.
    #[serde(default)]
    pub early_coverage: Option<UnitRationalWire>,
    #[serde(default)]
    pub late_coverage: Option<UnitRationalWire>,
    pub per_class: BoundedVec<ClassCoverage, 64>,
}

/// Why items were refused as labels, by reason.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct LabelExclusions {
    pub outside_window: u64,
    pub wrong_regime: u64,
    pub llm_resolved: u64,
    pub self_reported: u64,
    pub not_observation: u64,
    pub censored: u64,
    pub below_fidelity_floor: u64,
    pub propensity_not_executed_policy: u64,
    pub pinned: u64,
    pub unapproved_principal: u64,
    pub zero_executed_propensity: u64,
}

/// One option's pooled success rate (Beta-Binomial, class -> option), reported
/// only when its own trials reach the policy's `min_support`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PooledRate {
    pub class_key: String,
    pub option_id: String,
    pub trials: u64,
    pub posterior_mean: QuantisedValue,
}

/// The receipt a head must carry before it may be published.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionEvalReceipt {
    pub receipt_digest: String,
    pub head_digest: String,
    pub policy_digest: String,
    pub n_records: u64,
    pub estimates: BoundedVec<OpeEstimateView, 8>,
    #[serde(default)]
    pub calibration: Option<CalibrationStatement>,
    #[serde(default)]
    pub metrics: Option<FullLabelMetrics>,
    /// The promotion protocol's further measurements (full-label only).
    /// Omitted when absent, so bandit receipts keep their bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promotion: Option<Box<PromotionMetrics>>,
    pub exclusions: LabelExclusions,
    /// Bandit regime only: pooled per-option success rates at min support.
    #[serde(default)]
    pub pooled: BoundedVec<PooledRate, 64>,
    /// Every promotion gate that failed, by name. Empty exactly when `passed`.
    #[serde(default)]
    pub failed_gates: BoundedVec<String, 16>,
    /// Per-feature predictive power (MEDULLA-DECISION-ENGINE-R117.1.2). Omitted
    /// when empty, so a receipt that measured none keeps its bytes.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub feature_power: BoundedVec<super::replay::FeaturePowerReport, 32>,
    /// The premises the evaluation rests on beyond its dataset, such as
    /// `penalty:<digest>` for a penalised draft (R151.5). Omitted when empty.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub premises: BoundedVec<String, 8>,
    pub passed: bool,
    pub synthetic: bool,
    /// The gold-set guarantee the evaluation was held to and what it measured
    /// (MEDULLA-DECISION-ENGINE-R032.2.3). Omitted when none was asked, so
    /// every other receipt keeps its bytes and digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gold_guarantee: Option<GoldGuaranteeEvidence>,
}

/// A bounded page of persisted receipts. Listing alone does not establish
/// real-world calibration: each receipt carries its own synthetic/metrics flags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionReceiptPage {
    pub receipts: BoundedVec<DecisionEvalReceipt, 50>,
    #[serde(default)]
    pub next_after: Option<String>,
}

/// A full-label, non-synthetic receipt with the authoritative submission time
/// of the job that committed it. Failed promotion gates remain visible.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionReceiptTimelineEntry {
    pub submitted_at_ms: u64,
    pub receipt: DecisionEvalReceipt,
    /// Assessment against the policy pinned by this evaluation. Older receipts
    /// have no stored assessment and never inherit the tenant's current policy.
    #[serde(default)]
    pub threshold_alert: Option<DecisionThresholdAssessment>,
}

/// Historical policy thresholds applied to one independently labelled receipt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionThresholdAssessment {
    pub policy_digest: String,
    pub alpha: UnitRationalWire,
    pub epsilon: UnitRationalWire,
    pub delta: UnitRationalWire,
    pub n_min: u64,
    pub insufficient_support: bool,
    pub coverage_below_policy: Option<bool>,
    pub act_risk_above_policy: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionReceiptTimelinePage {
    pub entries: BoundedVec<DecisionReceiptTimelineEntry, 50>,
    #[serde(default)]
    pub next_after: Option<String>,
}

/// What a finished job produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "output", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DecisionJobOutput {
    Fit {
        draft_sha256: String,
        draft_length: u64,
        head_digest: String,
        training_records_digest: String,
        synthetic: bool,
        /// The draft body itself; publishing it as a `DecisionHead` needs a
        /// passed evaluation receipt naming `draft_sha256`.
        draft: Box<DecisionHeadBody>,
        exclusions: LabelExclusions,
        /// The evidence of a penalised fit (R151.5); absent for a plain fit.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        penalty: Option<Box<PenaltyReceipt>>,
    },
    /// Boxed: a receipt is several times the size of every other arm.
    Eval { receipt: Box<DecisionEvalReceipt> },
    /// A replay evaluation's sealed run (EH-528).
    Replay { run: Box<EvaluationRun> },
    /// A memory rewrite's fidelity-gated evaluation (R141.100).
    MemoryRewrite {
        evaluation: Box<
            medulla_decision_statistical_types::decision::memory_rewrite::MemoryRewriteEvaluation,
        >,
    },
    /// A memory change's benchmark receipt (R141.101).
    MemoryBenchmark {
        receipt: Box<
            medulla_decision_statistical_types::decision::memory_benchmark::MemoryBenchmarkReceipt,
        >,
    },
    /// A pinned retrieval ranking evaluation's receipt (R100.100.2).
    RankingEval {
        receipt: Box<RetrievalRankingReceipt>,
    },
    /// A grounded evaluation's receipt (R100.101.3).
    GroundedEval { receipt: Box<GroundedEvalReceipt> },
    /// A local-model skill certification's attestation (R142.101).
    Certification {
        attestation: Box<
            medulla_decision_types::decision::local_certification::LocalCertificationAttestation,
        >,
    },
}

/// How a job ended: written once with its output or its failure code
/// (MEDULLA-DECISION-ENGINE-R830.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DecisionJobOutcome {
    /// Boxed: the output carries a whole head or receipt.
    Succeeded {
        output: Box<DecisionJobOutput>,
    },
    Failed {
        code: String,
    },
}

/// Which of the two jobs a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DecisionJobKind {
    Fit,
    Eval,
    MemoryRewrite,
    MemoryBenchmark,
}

/// One durable decision-job row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionJobRecord {
    pub schema_version: u16,
    pub job_id: String,
    pub kind: DecisionJobKind,
    pub tenant_id: String,
    pub request_digest: String,
    pub submitted_at_ms: u64,
    /// The job's recorded outcome, written once by the job's one writer
    /// (MEDULLA-DECISION-ENGINE-R830.3). The wire key stays `state`.
    #[serde(rename = "state")]
    pub outcome: DecisionJobOutcome,
}

/// Declare one `{ submit, status }` decision-job op enum.
///
/// The two jobs differ only in their submission body and their authz action.
/// Writing the enum, the read/write classifier and the tenant accessor twice
/// would be two copies of the same three-line answer, so the shape is declared
/// once here and instantiated twice below.
macro_rules! decision_job_op {
    (
        $(#[$op_meta:meta])*
        $name:ident submits $request:ident under $action:literal
    ) => {
        $(#[$op_meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
        #[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
        pub enum $name {
            /// Enqueue the job. The only mutating op. Boxed: a submission
            /// carries its whole labelled dataset.
            Submit { request: Box<$request> },
            /// Read one submitted job's row.
            Status { request: DecisionJobStatusRequest },
        }

        impl $name {
            /// Whether this operation commits durable state. The ONE
            /// classifier: `medulla_server::access::requires_write` and the capability
            /// policy both delegate here, so they cannot disagree.
            pub fn is_mutation(&self) -> bool {
                matches!(self, Self::Submit { .. })
            }

            /// Both operations are administrative; reading another tenant's
            /// fit history is as privileged as starting one.
            pub fn authz_action(&self) -> &'static str {
                $action
            }

            /// The tenant this operation names, compared against the verified
            /// request tenant in the handler.
            pub fn tenant_id(&self) -> &str {
                match self {
                    Self::Submit { request } => &request.tenant_id,
                    Self::Status { request } => &request.tenant_id,
                }
            }
        }
    };
}

decision_job_op! {
    /// Fit a decision head.
    DecisionFitOp submits DecisionFitRequest under "admin:decision-fit"
}

/// Evaluate a head or read its receipts. Every variant requires the same
/// administrative scope and tenant match; only submission mutates state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DecisionEvalOp {
    Submit {
        request: Box<DecisionEvalRequest>,
    },
    Status {
        request: DecisionJobStatusRequest,
    },
    Receipt {
        request: DecisionReceiptGetRequest,
    },
    Receipts {
        request: DecisionReceiptListRequest,
    },
    Timeline {
        request: DecisionReceiptTimelineRequest,
    },
    /// Judge a delegation quality window and seal the admission as the scope's
    /// job artifact (MEDULLA-DECISION-ENGINE-R157.3).
    DelegationQuality {
        request: Box<DelegationQualityRequest>,
    },
    /// Evaluate one memory rewrite (R141.100); writes the decision job only.
    MemoryRewriteSubmit {
        request: Box<medulla_decision_statistical_types::decision::memory_rewrite::MemoryRewriteProposal>,
    },
    /// Score one memory change against a benchmark dataset (R141.101); writes
    /// the decision job only.
    MemoryChangeBenchmarkSubmit {
        request: Box<medulla_decision_statistical_types::decision::memory_benchmark::MemoryChangeBenchmarkRequest>,
    },
    /// Score pinned retrieval algorithm runs with hits-at-k and seal the
    /// receipt (R100.100.2).
    RetrievalRankingSubmit {
        request: Box<RetrievalRankingRequest>,
    },
    /// Score grounded topic coverage and unsupported-claim Brier and seal the
    /// receipt (R100.101.3).
    GroundedAnswerSubmit {
        request: Box<GroundedAnswerRequest>,
    },
    /// Attest one local-model skill certification and store the attestation by digest
    /// (MEDULLA-DECISION-ENGINE-R142.101).
    CertifyLocalSkill {
        request: Box<medulla_decision_types::decision::local_certification::LocalCertificationRequest>,
    },
    /// Record the critique of one run output proposal on its node
    /// (MEDULLA-DECISION-ENGINE-R038.6).
    HeldItemCritique {
        request: medulla_decision_types::decision::held_item::HeldItemCritiqueRequest,
    },
    /// Read the current attestation of one skill revision
    /// (MEDULLA-DECISION-ENGINE-R142.103).
    Certification {
        request: medulla_decision_types::decision::local_certification::CertificationReadRequest,
    },
    /// Evaluate one skill's suite of cases and store the results and the report
    /// (MEDULLA-DECISION-ENGINE-R711.3).
    SkillEval {
        request: Box<medulla_decision_policy_types::skill_eval::SkillEvalRequest>,
    },
    /// Add one case to a skill's suite (MEDULLA-DECISION-ENGINE-R711.7).
    SkillEvalCaseAdd {
        request: Box<medulla_decision_policy_types::skill_eval::SkillEvalCaseAddRequest>,
    },
    /// Read the latest suite report and judge calibration of one skill
    /// (MEDULLA-DECISION-ENGINE-R711.7).
    SkillEvalReport {
        request: medulla_decision_policy_types::skill_eval::SkillEvalReportRequest,
    },
    /// Record the calibration of the judge of one skill's suite (MEDULLA-DECISION-ENGINE-R711.7).
    SkillEvalCalibrate {
        request: Box<medulla_decision_policy_types::skill_eval::SkillEvalCalibrateRequest>,
    },
}

impl DecisionEvalOp {
    pub fn is_mutation(&self) -> bool {
        matches!(
            self,
            Self::Submit { .. }
                | Self::DelegationQuality { .. }
                | Self::MemoryRewriteSubmit { .. }
                | Self::MemoryChangeBenchmarkSubmit { .. }
                | Self::RetrievalRankingSubmit { .. }
                | Self::GroundedAnswerSubmit { .. }
                | Self::CertifyLocalSkill { .. }
                | Self::HeldItemCritique { .. }
                | Self::SkillEval { .. }
                | Self::SkillEvalCaseAdd { .. }
                | Self::SkillEvalCalibrate { .. }
        )
    }

    pub fn authz_action(&self) -> &'static str {
        "admin:decision-eval"
    }

    pub fn tenant_id(&self) -> &str {
        match self {
            Self::Submit { request } => &request.tenant_id,
            Self::Status { request } => &request.tenant_id,
            Self::Receipt { request } => &request.tenant_id,
            Self::Receipts { request } => &request.tenant_id,
            Self::Timeline { request } => &request.tenant_id,
            Self::DelegationQuality { request } => &request.tenant_id,
            Self::MemoryRewriteSubmit { request } => &request.tenant_id,
            Self::MemoryChangeBenchmarkSubmit { request } => &request.tenant_id,
            Self::RetrievalRankingSubmit { request } => &request.tenant_id,
            Self::GroundedAnswerSubmit { request } => &request.tenant_id,
            Self::CertifyLocalSkill { request } => &request.tenant_id,
            Self::Certification { request } => &request.tenant_id,
            Self::HeldItemCritique { request } => &request.tenant_id,
            Self::SkillEval { request } => &request.tenant_id,
            Self::SkillEvalCaseAdd { request } => &request.tenant_id,
            Self::SkillEvalReport { request } => &request.tenant_id,
            Self::SkillEvalCalibrate { request } => &request.tenant_id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_agent_types::agent_component::AgentComponentKind;
    use medulla_decision_statistical_types::decision::numeric::QuantScaleTag;

    fn feature_schema() -> ComponentDependency {
        ComponentDependency {
            component_id: "feature-schema-a".to_string(),
            kind: AgentComponentKind::FeatureSchema,
            definition_digest: "digest-a".to_string(),
        }
    }

    fn optimiser() -> OptimiserSpec {
        OptimiserSpec {
            max_iterations: 500,
            tolerance: QuantisedValue {
                scale: QuantScaleTag::Pico,
                value: 1_000_000,
            },
            seed: 42,
        }
    }

    fn window() -> RecordWindow {
        RecordWindow {
            from_ms: 1_600_000_000_000,
            to_ms: 1_700_000_000_000,
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R015.2.2
    #[test]
    fn admits_a_closed_statistical_head_kind() {
        let request = DecisionFitRequest::new(
            "tenant-a".to_string(),
            "fit-1".to_string(),
            HeadKind::ListwiseLogistic,
            feature_schema(),
            DecisionPolicyRef::Default,
            LabelRegime::BanditLabel,
            window(),
            optimiser(),
            DatasetSource::Logged {
                question_id: "question-a".to_string(),
            },
            None,
        )
        .expect("ListwiseLogistic is a closed statistical head");
        assert_eq!(request.head_kind, HeadKind::ListwiseLogistic);
    }

    // spec: MEDULLA-DECISION-ENGINE-R015.2.2
    #[test]
    fn refuses_a_fit_request_naming_option_attention() {
        let refusal = DecisionFitRequest::new(
            "tenant-a".to_string(),
            "fit-1".to_string(),
            HeadKind::OptionAttention,
            feature_schema(),
            DecisionPolicyRef::Default,
            LabelRegime::BanditLabel,
            window(),
            optimiser(),
            DatasetSource::Logged {
                question_id: "question-a".to_string(),
            },
            None,
        )
        .unwrap_err();
        assert_eq!(
            refusal,
            HeadKindRefusal::NotAStatisticalHead {
                name: "OptionAttention".to_string()
            }
        );
    }

    // spec: MEDULLA-DECISION-ENGINE-R830.3
    #[test]
    fn no_writer_sets_state_outside_apply() {
        // A stored failed record decodes unchanged under the wire key `state`.
        let record: DecisionJobRecord = serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "job_id": "job",
            "kind": "fit",
            "tenant_id": "tenant",
            "request_digest": "digest",
            "submitted_at_ms": 0,
            "state": {"state": "failed", "code": "REFUSED"}
        }))
        .expect("a stored failed record decodes");
        assert_eq!(
            record.outcome,
            DecisionJobOutcome::Failed {
                code: "REFUSED".to_string()
            }
        );
        let wire = serde_json::to_value(&record).unwrap();
        assert_eq!(wire["state"]["state"], "failed");
        // `succeeded` is still a known tag: it is refused for its missing output, not its name.
        let error =
            serde_json::from_value::<DecisionJobOutcome>(serde_json::json!({"state": "succeeded"}))
                .unwrap_err()
                .to_string();
        assert!(error.contains("output"), "{error}");
        // The unwritten variants are gone.
        for word in ["queued", "running", "cancelled"] {
            let error =
                serde_json::from_value::<DecisionJobOutcome>(serde_json::json!({ "state": word }))
                    .unwrap_err()
                    .to_string();
            assert!(error.contains("unknown variant"), "{word}: {error}");
        }
        let source = include_str!("jobs.rs");
        let production = source.split("#[cfg(test)]").next().unwrap();
        assert!(!production.contains(".outcome ="));
    }
}
