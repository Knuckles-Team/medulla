# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: shared bounded.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import (
    AgentGraphEntryRef,
    BoundedVec_AbstainReason_64,
    BoundedVec_PremiseRef_1024,
    BoundedVec_string_8,
    BoundedVec_string_16,
    BoundedVec_string_32,
    BoundedVec_string_64,
    BoundedVec_string_256,
    CandidateSourceRecord,
    CapacityHeadroom,
    ComponentDependency,
    DecisionPolicyRef,
    Digest256,
    EvidenceClass,
    EvidenceStreamRef,
    LeasePriority,
    LimitMetric,
    ObjectiveLevelKind,
    ObjectiveValue,
    ObservationRef,
    PremiseRef,
    QuantisedValue,
    QuantScaleTag,
    QuestionKind,
    ResolutionKind,
    Scalar,
    SideEffectClass,
    TopologyInputs,
    TopologyPlan,
    TopologyRequirements,
    TraceFidelity,
    TrustTier,
    UnitRationalWire,
)
from ..fleet_catalog import BoundedVec_Digest256_64
from ..policy_evolution import TieredSkill


class ActionSpace(str, Enum):
    TOOL_SET = "tool_set"
    SHELL_ONLY = "shell_only"


class AllocationRule(str, Enum):
    PROPORTIONAL = "proportional"


class AuditDraw(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    inclusion_probability: UnitRationalWire
    sampled: bool


class BeliefPoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of_ms: Annotated[int, Field(ge=0)]
    probabilities: BoundedVec_QuantisedValue_64 | None = None


class BeliefSliceInputs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of_ms: Annotated[int, Field(ge=0)]
    rows_digest: str | None = None
    values: BoundedVec_int64_2048 = Field(default_factory=list)


class CalibrationStatement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alpha: UnitRationalWire | None = None
    coverage_lower: UnitRationalWire | None = None
    coverage_upper: UnitRationalWire | None = None
    method: CalibrationMethod
    n_calibration: Annotated[int, Field(ge=0)]
    synthetic: bool


class CandidatePool(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_digest: str
    exploitation: list[str]
    exploration: list[str]
    matched_records: list[str]


class ClassCoverage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_key: str
    covered: Annotated[int, Field(ge=0)]
    metrics: ClassLabelMetrics | None = None
    n_items: Annotated[int, Field(ge=0)]
    n_min: Annotated[int, Field(ge=0)] | None = None


class ClassLabelMetrics(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    act_risk_upper: UnitRationalWire | None = None
    acted: Annotated[int, Field(ge=0)]
    acted_wrong: Annotated[int, Field(ge=0)]
    coverage_lower: UnitRationalWire
    coverage_upper: UnitRationalWire
    delta: UnitRationalWire
    top1_hits: Annotated[int, Field(ge=0)]


class ContextPolicy(str, Enum):
    NONE = "none"
    ELIDE = "elide"
    ELIDE_THEN_SUMMARIZE = "elide_then_summarize"


class ChangeKind(str, Enum):
    ADD = "add"
    EDIT = "edit"
    DELETE = "delete"
    REWRITE = "rewrite"
    CONSOLIDATE = "consolidate"


class SkillClassification(str, Enum):
    ATOMIC = "atomic"
    WORKFLOW = "workflow"


class PinnedSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    revision: Annotated[int, Field(ge=0)]
    digest: str


class LocalSkillPins(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model: ComponentDependency
    dataset: PinnedSet
    criteria_policy: ComponentDependency


class CriterionResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    criterion_id: str
    passed: bool
    evidence_digest: str


class LocalCertificationBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    schema_version: Annotated[int, Field(ge=0)]
    skill: ComponentDependency
    classification: SkillClassification
    dependencies: list[ComponentDependency]
    pins: LocalSkillPins
    run_id: str
    results: list[CriterionResult]
    completion_revision: Annotated[int, Field(ge=0)]


class LocalCertificationAttestation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    body: LocalCertificationBody
    digest: str
    premises: list[str] = Field(default_factory=list)


class HistoryEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fidelity_q4: Annotated[int, Field(ge=0)]
    revision: Annotated[int, Field(ge=0)]


class MemoryRewriteProposal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    active: RevisionRef
    active_signals: list[str]
    candidate: RevisionRef
    candidate_signals: list[str]
    graph: str
    history: RewriteHistory
    idempotency_key: str
    metric_id: str
    policy: str
    policy_ref: DecisionPolicyRef
    record_id: str
    schema_version: Annotated[int, Field(ge=0)]
    tenant_id: str
    token_count: Annotated[int, Field(ge=0)]


class RevisionRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    revision: Annotated[int, Field(ge=0)]


class RewriteHistory(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: BoundedVec_HistoryEntry_50
    history_digest: str


BoundedVec_HistoryEntry_50 = Annotated[list[HistoryEntry], Field(max_length=50)]


class DecisionEvalReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calibration: CalibrationStatement | None = None
    estimates: BoundedVec_OpeEstimateView_8
    exclusions: LabelExclusions
    failed_gates: BoundedVec_string_16 = Field(default_factory=list)
    head_digest: str
    metrics: FullLabelMetrics | None = None
    n_records: Annotated[int, Field(ge=0)]
    passed: bool
    policy_digest: str
    pooled: BoundedVec_PooledRate_64 = Field(default_factory=list)
    promotion: PromotionMetrics | None = None
    receipt_digest: str
    synthetic: bool
    feature_power: Annotated[list[FeaturePowerReport], Field(max_length=32)] = Field(
        default_factory=list
    )
    premises: Annotated[list[str], Field(max_length=8)] = Field(default_factory=list)
    gold_guarantee: GoldGuaranteeEvidence | None = None


class DecisionHeadBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calibration: HeadCalibration | None = None
    feature_schema_digest: str
    kind: HeadKind
    n_training: Annotated[int, Field(ge=0)]
    regime: FittedRegime
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    scorer: OptionAttentionParams | None = None
    standardisation: BoundedVec_FeatureStandardisation_32
    synthetic: bool
    training_records_digest: str
    weights: BoundedVec_QuantisedValue_32


class DecisionJobKind(str, Enum):
    FIT = "fit"
    EVAL = "eval"
    MEMORY_REWRITE = "memory_rewrite"
    MEMORY_BENCHMARK = "memory_benchmark"


class DecisionJobOutputFit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    draft: DecisionHeadBody
    draft_length: Annotated[int, Field(ge=0)]
    draft_sha256: str
    exclusions: LabelExclusions
    head_digest: str
    output: Literal["fit"]
    synthetic: bool
    training_records_digest: str
    penalty: PenaltyReceipt | None = None


class DecisionJobOutputEval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    output: Literal["eval"]
    receipt: DecisionEvalReceipt


class DecisionJobOutputReplay(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    output: Literal["replay"]
    run: EvaluationRun


class DecisionJobOutputCertification(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attestation: LocalCertificationAttestation
    output: Literal["certification"]


class DecisionJobOutputMemoryRewrite(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    output: Literal["memory_rewrite"]
    evaluation: MemoryRewriteEvaluation


class DecisionJobOutputMemoryBenchmark(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    output: Literal["memory_benchmark"]
    receipt: MemoryBenchmarkReceipt


class DecisionJobOutputRankingEval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    output: Literal["ranking_eval"]
    receipt: RetrievalRankingReceipt


class DecisionJobOutputGroundedEval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    output: Literal["grounded_eval"]
    receipt: GroundedEvalReceipt


DecisionJobOutput = Annotated[
    DecisionJobOutputFit
    | DecisionJobOutputEval
    | DecisionJobOutputReplay
    | DecisionJobOutputCertification
    | DecisionJobOutputMemoryRewrite
    | DecisionJobOutputMemoryBenchmark
    | DecisionJobOutputRankingEval
    | DecisionJobOutputGroundedEval,
    Field(discriminator="output"),
]


class DecisionJobRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    job_id: str
    kind: DecisionJobKind
    request_digest: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    state: DecisionJobOutcome
    submitted_at_ms: Annotated[int, Field(ge=0)]
    tenant_id: str


class DecisionJobOutcomeSucceeded(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    output: DecisionJobOutput
    state: Literal["succeeded"]


class DecisionJobOutcomeFailed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: str
    state: Literal["failed"]


DecisionJobOutcome = Annotated[
    DecisionJobOutcomeSucceeded | DecisionJobOutcomeFailed,
    Field(discriminator="state"),
]


class StepOutcome(str, Enum):
    OK = "ok"
    ERROR = "error"


class DeclaredNumber(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    key: str
    q32: int


class DeclaredOption(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    classification: BoundedVec_string_16 = Field(default_factory=list)
    numbers: BoundedVec_DeclaredNumber_32 = Field(default_factory=list)
    option_id: str
    texts: BoundedVec_DeclaredText_8 = Field(default_factory=list)


class DeclaredText(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    key: str
    text: str


class EvalCandidateDraftArtifact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate: Literal["draft_artifact"]
    length: Annotated[int, Field(ge=0)]
    sha256: str


class EvalCandidatePublishedHead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate: Literal["published_head"]
    head: ComponentDependency


EvalCandidate = Annotated[
    EvalCandidateDraftArtifact | EvalCandidatePublishedHead,
    Field(discriminator="candidate"),
]


class EvaluationRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    contributions: BoundedVec_OptionContribution_256
    dataset_digest: str
    folds: BoundedVec_ReplayFoldView_256
    head_digest: str
    path: BoundedVec_QuantisedValue_4096
    policy_digest: str
    run_digest: str
    spec: ReplaySpec
    synthetic: bool
    validation: ReplayValidation
    event_receipt: DecisionReplayReceipt | None = None


class ExplorationRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    budget_digest: str
    pool: CandidatePool | None = None
    revealed_seed: str | None = None
    seed_commitment: str


class FeatureMatrixRefInline(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_ids: BoundedVec_string_64
    feature_names: BoundedVec_string_32
    matrix: Literal["inline"]
    scale: QuantScaleTag
    values: BoundedVec_int64_2048


class FeatureMatrixRefBlob(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    columns: Annotated[int, Field(ge=0)]
    length: Annotated[int, Field(ge=0)]
    matrix: Literal["blob"]
    rows: Annotated[int, Field(ge=0)]
    sha256: str


FeatureMatrixRef = Annotated[
    FeatureMatrixRefInline | FeatureMatrixRefBlob,
    Field(discriminator="matrix"),
]


class FeatureStandardisation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    center: QuantisedValue
    lower: QuantisedValue
    scale: QuantisedValue
    upper: QuantisedValue


class FittedRegime(str, Enum):
    FULL_LABEL = "full_label"
    BANDIT_LABEL = "bandit_label"


class FullLabelMetrics(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    act_risk_upper: UnitRationalWire
    acted: Annotated[int, Field(ge=0)]
    acted_wrong: Annotated[int, Field(ge=0)]
    brier: QuantisedValue
    coverage_lower: UnitRationalWire
    coverage_upper: UnitRationalWire
    covered: Annotated[int, Field(ge=0)]
    expected_calibration_error: QuantisedValue
    log_loss: QuantisedValue
    n_items: Annotated[int, Field(ge=0)]
    set_size_total: Annotated[int, Field(ge=0)]
    top1_hits: Annotated[int, Field(ge=0)]


class GraphNodeClass(str, Enum):
    OBSERVATION = "observation"
    CLAIM = "claim"


class GraphRowProvenance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    graph_version: Annotated[int, Field(ge=0)]
    node_class: GraphNodeClass
    node_id: str
    source_iri: str | None = None


class HarnessConfigAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action_space: HarnessPart_ActionSpace
    context_policy: HarnessPart_ContextPolicy
    hard_threshold: HarnessPart_UnitRationalWire
    plan_scaffold: HarnessPart_PlanScaffold
    recent_window_fraction: HarnessPart_UnitRationalWire
    soft_threshold: HarnessPart_UnitRationalWire
    tool_subset: HarnessPart_BoundedVec_string_256


class HarnessConfigEvaluationEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer: HarnessConfigAnswer
    model_profile: ComponentDependency
    request: HarnessConfigRequestBody
    tool_subset_certificate: HarnessSolverCertificate | None = None
    declared_options: Annotated[list[DeclaredOption], Field(max_length=64)] = Field(
        default_factory=list
    )
    plan_scaffold_no_gain_run: ObservationRef | None = None


class HarnessConfigRequestBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_trajectory_tokens: Annotated[int, Field(ge=0)] | None = None
    model_profile_ref: str
    priority: LeasePriority
    task_class: str
    usable_context_budget_tokens: Annotated[int, Field(ge=0)]
    required_capabilities: Annotated[list[str], Field(max_length=64)] = Field(
        default_factory=list
    )
    assistant_profile_ref: str | None = None


class HarnessContrast(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    conditions_digest: str
    cost_delta: int
    eval_score_delta: int
    retry_delta: int
    run_a_trace_id: str
    run_b_trace_id: str
    task_ref: str
    tool_selection_delta: int


class HarnessContrastAbstainReason(str, Enum):
    NO_IMPROVEMENT = "no_improvement"
    TRACE_MISMATCH = "trace_mismatch"
    INSUFFICIENT_EVIDENCE = "insufficient_evidence"


class HarnessContrastDecision(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    abstain_reason: HarnessContrastAbstainReason | None = None
    adopted_version_ref: str | None = None
    candidate_version_refs: BoundedVec_string_8
    conditions_digest: str
    deltas: BoundedVec_HarnessContrast_8
    probe_trace_ids: BoundedVec_Nullable_string_8
    task_class: str
    task_ref: str


class HarnessPart_ActionSpaceDecided(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: Literal["decided"]
    value: ActionSpace


class HarnessPart_ActionSpaceAbstained(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    conservative_default: ActionSpace
    missing_fact: BoundedVec_string_64
    decision: Literal["abstained"]


HarnessPart_ActionSpace = Annotated[
    HarnessPart_ActionSpaceDecided | HarnessPart_ActionSpaceAbstained,
    Field(discriminator="decision"),
]


class HarnessPart_BoundedVec_string_256Decided(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: Literal["decided"]
    value: BoundedVec_string_256


class HarnessPart_BoundedVec_string_256Abstained(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    conservative_default: BoundedVec_string_256
    missing_fact: BoundedVec_string_64
    decision: Literal["abstained"]


HarnessPart_BoundedVec_string_256 = Annotated[
    HarnessPart_BoundedVec_string_256Decided
    | HarnessPart_BoundedVec_string_256Abstained,
    Field(discriminator="decision"),
]


class HarnessPart_ContextPolicyDecided(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: Literal["decided"]
    value: ContextPolicy


class HarnessPart_ContextPolicyAbstained(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    conservative_default: ContextPolicy
    missing_fact: BoundedVec_string_64
    decision: Literal["abstained"]


HarnessPart_ContextPolicy = Annotated[
    HarnessPart_ContextPolicyDecided | HarnessPart_ContextPolicyAbstained,
    Field(discriminator="decision"),
]


class HarnessPart_PlanScaffoldDecided(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: Literal["decided"]
    value: PlanScaffold


class HarnessPart_PlanScaffoldAbstained(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    conservative_default: PlanScaffold
    missing_fact: BoundedVec_string_64
    decision: Literal["abstained"]


HarnessPart_PlanScaffold = Annotated[
    HarnessPart_PlanScaffoldDecided | HarnessPart_PlanScaffoldAbstained,
    Field(discriminator="decision"),
]


class HarnessPart_UnitRationalWireDecided(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: Literal["decided"]
    value: UnitRationalWire


class HarnessPart_UnitRationalWireAbstained(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    conservative_default: UnitRationalWire
    missing_fact: BoundedVec_string_64
    decision: Literal["abstained"]


HarnessPart_UnitRationalWire = Annotated[
    HarnessPart_UnitRationalWireDecided | HarnessPart_UnitRationalWireAbstained,
    Field(discriminator="decision"),
]


class HeadCalibration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    act_threshold: QuantisedValue | None = None
    alpha: UnitRationalWire
    coverage_lower: UnitRationalWire
    coverage_upper: UnitRationalWire
    inverse_temperature: QuantisedValue
    n_calibration: Annotated[int, Field(ge=0)]
    risk: RiskStatement | None = None
    set_threshold: QuantisedValue
    synthetic: bool
    isotonic: IsotonicTable | None = None


class HeadKind(str, Enum):
    WEIGHTED_FEATURES = "weighted_features"
    LISTWISE_LOGISTIC = "listwise_logistic"
    OPTION_ATTENTION = "option_attention"


class LabelExclusions(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    below_fidelity_floor: Annotated[int, Field(ge=0)]
    censored: Annotated[int, Field(ge=0)]
    llm_resolved: Annotated[int, Field(ge=0)]
    not_observation: Annotated[int, Field(ge=0)]
    outside_window: Annotated[int, Field(ge=0)]
    pinned: Annotated[int, Field(ge=0)]
    propensity_not_executed_policy: Annotated[int, Field(ge=0)]
    self_reported: Annotated[int, Field(ge=0)]
    unapproved_principal: Annotated[int, Field(ge=0)]
    wrong_regime: Annotated[int, Field(ge=0)]
    zero_executed_propensity: Annotated[int, Field(ge=0)]


class LinearExplanation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    contributions: BoundedVec_QuantisedValue_32
    option_id: str


class NlBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    params: BoundedVec_TypedParam_16
    source: NlChoiceSource
    target: NlTarget
    template: ComponentDependency
    unfilled: BoundedVec_string_16 = Field(default_factory=list)


class NlChoiceSourceEngine(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    by: Literal["engine"]


class NlChoiceSourceLlmProposal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    by: Literal["llm_proposal"]
    producer: str
    prompt_digest: str


NlChoiceSource = Annotated[
    NlChoiceSourceEngine | NlChoiceSourceLlmProposal,
    Field(discriminator="by"),
]


class NlTargetDecide(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    question: StatisticalQuestion
    target: Literal["decide"]


class NlTargetAgentAssemble(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    target: Literal["agent_assemble"]


class NlTargetNamedQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query_id: str
    target: Literal["named_query"]


NlTarget = Annotated[
    NlTargetDecide | NlTargetAgentAssemble | NlTargetNamedQuery,
    Field(discriminator="target"),
]


class OpeEstimateView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    effective_sample_size: QuantisedValue
    estimator: OpeEstimatorKind
    lower: QuantisedValue
    unsupported_mass: UnitRationalWire
    upper: QuantisedValue
    value: QuantisedValue


class OpeEstimatorKind(str, Enum):
    IPS = "ips"
    CLIPPED_IPS = "clipped_ips"
    SNIPS = "snips"
    SWITCH = "switch"
    DOUBLY_ROBUST = "doubly_robust"


class OptimiserSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_iterations: Annotated[int, Field(ge=0)]
    seed: Annotated[int, Field(ge=0)]
    tolerance: QuantisedValue


class OptionAttentionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_weight: BoundedVec_int64_16
    embed: BoundedVec_int64_512
    embed_bias: BoundedVec_int64_16
    key: BoundedVec_int64_256
    query: BoundedVec_int64_256
    self_weight: BoundedVec_int64_16
    shortlist: Annotated[int, Field(ge=0, le=255)]
    value: BoundedVec_int64_256
    width: Annotated[int, Field(ge=0, le=255)]


class OptionContribution(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    applied: QuantisedValue
    option_id: str
    utility: QuantisedValue


class PlanScaffold(str, Enum):
    ON = "on"
    OFF = "off"


class PooledRate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_key: str
    option_id: str
    posterior_mean: QuantisedValue
    trials: Annotated[int, Field(ge=0)]


class PromotionMetrics(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    abstained: Annotated[int, Field(ge=0)]
    answered: Annotated[int, Field(ge=0)]
    answered_hits: Annotated[int, Field(ge=0)]
    early_coverage: UnitRationalWire | None = None
    late_coverage: UnitRationalWire | None = None
    macs_total: Annotated[int, Field(ge=0)]
    per_class: BoundedVec_ClassCoverage_64
    score_mae: QuantisedValue
    soft_accuracy: QuantisedValue
    stable_items: Annotated[int, Field(ge=0)]


class QueryVectorF32(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dim: Annotated[int, Field(ge=0, le=65535)]
    embedding_version: str
    f32le_b64: str


class QuestionSafety(str, Enum):
    ORDINARY = "ordinary"
    SECURITY = "security"
    POLICY = "policy"
    WRITE_BACK = "write_back"
    IRREVERSIBLE = "irreversible"


class RefitSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    head_kind: HeadKind
    optimiser: OptimiserSpec


class ReplayEnvironment(str, Enum):
    POLICY_INDEPENDENT = "policy_independent"
    POLICY_DEPENDENT = "policy_dependent"


class ReplayFoldView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    abstained: Annotated[int, Field(ge=0)]
    first_test_ms: Annotated[int, Field(ge=0)]
    head_digest: str
    incumbent_utility: QuantisedValue
    last_test_ms: Annotated[int, Field(ge=0)]
    max_drawdown: QuantisedValue
    test_items: Annotated[int, Field(ge=0)]
    train_items: Annotated[int, Field(ge=0)]
    utility: QuantisedValue


class ReplaySpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    budget: SharedCap
    env: ReplayEnvironment
    events: BoundedVec_ReplayEvent_4096 | None = None
    folds: WalkForward
    incumbent: EvalCandidate | None = None
    refit: RefitSpec | None = None
    resume_cursor: str | None = None
    supersedes: str | None = None
    trials: TrialLog


class ReplayValidation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    deflated_sharpe: QuantisedValue
    diebold_mariano: QuantisedValue
    diebold_mariano_p: QuantisedValue
    n_trials: Annotated[int, Field(ge=0)]
    observed_sharpe: QuantisedValue
    probability_backtest_overfit: QuantisedValue


class RetrievalProviderBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    config_digest: str
    provider: ComponentDependency
    reasoning_model: ComponentDependency | None = None
    request_digest: str
    tenant_id: str


class RiskMethod(str, Enum):
    LEARN_THEN_TEST = "learn_then_test"
    CONFORMAL_RISK_CONTROL = "conformal_risk_control"


class RiskStatement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    delta: UnitRationalWire
    epsilon: UnitRationalWire
    method: RiskMethod
    n_calibration: Annotated[int, Field(ge=0)]


class ScoredOption(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    option_id: str
    probability: UnitRationalWire | None = None
    score: QuantisedValue


class SharedCap(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cap: QuantisedValue
    rule: AllocationRule


class ShortlistProvenance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ann_recall_mode: str | None = None
    embedder_model_digest: str | None = None
    now_ms: Annotated[int, Field(ge=0)]


class StatisticalDecisionRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer: FamilyAnswer | None = None
    audit: AuditDraw | None = None
    belief: BoundedVec_BeliefPoint_8 | None = None
    calibration: CalibrationStatement | None = None
    caller_principal: str
    candidate_source: CandidateSourceRecord
    created_at_ms: Annotated[int, Field(ge=0)]
    evidence_class: EvidenceClass
    explanation: LinearExplanation | None = None
    inputs: StatisticalInputs
    inputs_digest: str
    logging_propensities: BoundedVec_UnitRationalWire_64 = Field(default_factory=list)
    nl_binding: NlBinding | None = None
    outcome: StatisticalOutcome
    premises: BoundedVec_PremiseRef_1024
    question: StatisticalQuestion
    record_digest: str
    record_id: str
    refused_entries: BoundedVec_RefusedEntry_64 | None = None
    resolution_kind: ResolutionKind
    retrieval_binding: RetrievalProviderBinding | None = None
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    synthetic_evidence: bool
    tenant_id: str
    trace_fidelity: TraceFidelity


class MeasuredU64(BaseModel):
    """`Measured<u64>`: a measured number, or the reason it is unknown."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    state: Literal["measured", "unknown"]
    value: Annotated[int, Field(ge=0)] | str


class MeasuredU32(BaseModel):
    """`Measured<u32>`."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    state: Literal["measured", "unknown"]
    value: Annotated[int, Field(ge=0, le=4294967295)] | str


class MeasuredString(BaseModel):
    """`Measured<String>`."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    state: Literal["measured", "unknown"]
    value: str


class MeasuredU64List(BaseModel):
    """`Measured<Vec<u64>>`."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    state: Literal["measured", "unknown"]
    value: list[Annotated[int, Field(ge=0)]] | str


class WindowCost(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    amount_minor: int
    currency: str
    price_table_revision: str


class MeasuredWindowCost(BaseModel):
    """`Measured<WindowCost>`."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    state: Literal["measured", "unknown"]
    value: WindowCost | str


class WindowUsage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    input_tokens: MeasuredU64
    output_tokens: MeasuredU64
    cache_read_tokens: MeasuredU64
    cache_write_tokens: MeasuredU64


class RunObservationWindow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    run_id: str
    run_revision: Annotated[int, Field(ge=0)]
    window_id: str
    window_revision: Annotated[int, Field(ge=0)]
    start_ms: Annotated[int, Field(ge=0)]
    end_ms: Annotated[int, Field(ge=0)]
    latency_samples_ms: MeasuredU64List
    error_count: MeasuredU64
    eligible_attempts: MeasuredU64
    usage: WindowUsage
    cost: MeasuredWindowCost
    model_ref: MeasuredString
    profile_revision: MeasuredString
    width: MeasuredU32
    budget_consumed: MeasuredU64
    budget_remaining: MeasuredU64
    capacity_receipt_ref: MeasuredString


class StatisticalInputs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    belief_slices: BoundedVec_BeliefSliceInputs_8 | None = None
    classification_rules: str | None = None
    context_digest: str | None = None
    exploration: ExplorationRecord | None = None
    feature_matrix: FeatureMatrixRef
    feature_schema: ComponentDependency
    graph_rows: BoundedVec_GraphRowProvenance_64 | None = None
    harness_contrast: HarnessContrastDecision | None = None
    harness_evaluation: HarnessConfigEvaluationEvidence | None = None
    head: ComponentDependency | None = None
    params: BoundedVec_TypedParam_64 = Field(default_factory=list)
    policy: DecisionPolicyRef
    policy_digest: str
    shortlist: ShortlistProvenance
    evidence_streams: Annotated[list[EvidenceStreamRef], Field(max_length=16)] = Field(
        default_factory=list
    )
    declared_options: BoundedVec_DeclaredOption_64 = Field(default_factory=list)
    observation_windows: Annotated[
        list[RunObservationWindow], Field(max_length=256)
    ] = Field(default_factory=list)


class StatisticalOutcomeActed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    option_id: str
    outcome: Literal["acted"]
    prediction_set: BoundedVec_string_64
    propensity: UnitRationalWire
    risk: RiskStatement


class StatisticalOutcomeExplored(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    option_id: str
    outcome: Literal["explored"]
    propensity: UnitRationalWire


class StatisticalOutcomeAdvisory(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calibrated: bool
    outcome: Literal["advisory"]
    ranked_total: Annotated[int, Field(ge=0, le=4294967295)]
    scores: BoundedVec_ScoredOption_64


class StatisticalOutcomeAbstained(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: Literal["abstained"]
    reasons: BoundedVec_AbstainReason_64


StatisticalOutcome = Annotated[
    StatisticalOutcomeActed
    | StatisticalOutcomeExplored
    | StatisticalOutcomeAdvisory
    | StatisticalOutcomeAbstained,
    Field(discriminator="outcome"),
]


class StatisticalQuestion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: QuestionKind
    question_id: str
    safety: QuestionSafety


class ContextSection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str
    text: str
    title: str


class TaskContext(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    contracts: list[ContextSection]
    data_model: ContextSection | None
    neighbourhood: list[str]
    plan_sections: list[ContextSection]
    row_id: str
    row_text: str
    truncated: bool


class TaskPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context: TaskContext | None = None
    critical_chain: CriticalChain | None = None
    final_artifact: FinalArtifactDecl | None = None
    horizons: HorizonPartition | None = None
    input_digest: str
    max_concurrency: Annotated[int, Field(ge=0, le=65535)]
    max_steps: Annotated[int, Field(ge=0, le=65535)]
    output_task_id: str
    plan_digest: str
    policy_digest: str
    policy_revision: str
    skill_trees: BoundedVec_TaskSkillTree_64 | None = None
    tasks: BoundedVec_TaskPlanTask_64
    total_tasks: Annotated[int, Field(ge=0, le=65535)]
    trajectory: TrajectoryDecision | None = None


class FamilyAnswerTaskPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["task_plan"]
    value: TaskPlan


class AgentStart(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_iri: str
    model_profile: str
    prompt_iri: str


class CapabilityDesignation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_pool_size: Annotated[int, Field(ge=0)]
    capability_filtered: Annotated[int, Field(ge=0)]
    closures: list[ClosureProjection] = Field(default_factory=list)
    designations: list[DesignatedCapability]
    embedding_version: str
    index_epoch: Annotated[int, Field(ge=0)]
    schema_digest: str = Field(default="")


class CapabilityEligibility(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capabilities: list[str]
    capabilities_matched: bool
    eligible: bool
    missing_caps: list[str]
    missing_policy_tags: list[str]
    ontology_type: str | None = Field(default=None)
    policy_matched: bool
    policy_tags: list[str]
    required_caps: list[str]
    required_policy_tags: list[str]
    required_tenant: Annotated[str, Field(min_length=1)]
    reward: int
    subsumption_paths: list[list[str]] = Field(default_factory=list)
    target_paths: list[list[str]] = Field(default_factory=list)
    targets_matched: bool = Field(default=True)
    tenant: Annotated[str, Field(min_length=1)] | None = Field(default=None)
    tenant_match: TenantMatch


class ClosureProjection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capability_id: Annotated[str, Field(min_length=1)]
    members: list[Annotated[str, Field(min_length=1)]]
    ontology_digest: str
    request_id: Annotated[str, Field(min_length=1)]
    tenant: Annotated[str, Field(min_length=1)]


class ComparativeAnalysisPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidates: BoundedVec_ComparativeCandidate_64
    extraction_importance_threshold: QuantisedValue
    plan_digest: str
    policy_digest: str
    query_vector_digest: str
    schema_version: Annotated[int, Field(ge=0)]
    space_id: str
    space_revision: Annotated[int, Field(ge=0)]
    stage_budgets: BoundedVec_ComparativeStageBudget_3
    synthesis_importance_threshold: QuantisedValue
    tenant_id: str
    total_call_ceiling: Annotated[int, Field(ge=0)]
    unified_query_result_digest: str


class ComparativeAnalysisStage(str, Enum):
    DISCOVERY = "discovery"
    SYNTHESIS = "synthesis"
    EXTRACTION = "extraction"


class ComparativeCandidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_id: str
    candidate_revision: Annotated[int, Field(ge=0)]
    importance: QuantisedValue
    score: QuantisedValue


class ComparativeStageBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_calls: Annotated[int, Field(ge=0)]
    stage: ComparativeAnalysisStage


class DesignDifference(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    container: str
    feature_id: str
    missing: MissingKind


class CapabilityLocality(str, Enum):
    SAME_HOST = "same_host"
    SAME_REGION = "same_region"
    NETWORK = "network"


class CapabilityApprovalClass(str, Enum):
    NONE = "none"
    LOW = "low"
    MEDIUM = "medium"
    HIGH = "high"


class CapabilityDataPort(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    data_type: Annotated[str, Field(min_length=1)]
    name: Annotated[str, Field(min_length=1)]


class CapabilityDescriptor(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approval_class: CapabilityApprovalClass
    capability_id: Annotated[str, Field(min_length=1)]
    cost: Annotated[int, Field(ge=0)]
    inputs: list[CapabilityDataPort]
    latency_ms: Annotated[int, Field(ge=0)]
    locality: CapabilityLocality
    outputs: list[CapabilityDataPort]
    reliability: Annotated[int, Field(ge=0)]
    scopes: list[str]
    side_effect_class: SideEffectClass
    tenant: Annotated[str, Field(min_length=1)]
    version: Annotated[int, Field(ge=0)]


class DesignatedCapability(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alternatives: list[Annotated[str, Field(min_length=1)]] = Field(
        default_factory=list
    )
    applies_to: list[str] = Field(default_factory=list)
    capabilities: list[str]
    cosine_q32: int
    descriptors: list[CapabilityDescriptor] = Field(default_factory=list)
    eligibility: CapabilityEligibility
    entity_id: Annotated[str, Field(min_length=1)]
    executes: list[str] = Field(default_factory=list)
    ontology_type: str | None = Field(default=None)
    pack: PackOrigin | None = Field(default=None)
    prior_q32: int
    record_revision: Annotated[int, Field(ge=0)] = Field(default=0)
    reward_q32: int
    score_q32: int


class FamilyAnswerCapabilityDesignation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["capability_designation"]
    value: CapabilityDesignation


class FamilyAnswerComparativeAnalysis(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["comparative_analysis"]
    value: ComparativeAnalysisPlan


class FamilyAnswerLoadSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["load_set"]
    value: LoadSetAnswer


class FamilyAnswerPlanningAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["planning_admission"]
    value: PlanningAdmissionAnswer


class FamilyAnswerSkillUpgrade(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["skill_upgrade"]
    value: SkillUpgradeReceipt


class FamilyAnswerThoughtSearch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["thought_search"]
    value: ThoughtSearchAnswer


class FamilyAnswerTopology(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["topology"]
    value: TopologyPlan


class FamilyAnswerUsageGuidance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["usage_guidance"]
    value: UsageGuidance


class LoadSetAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agents: list[AgentStart]
    graph_revision: Annotated[int, Field(ge=0)]
    premises: list[PremiseRef]
    skills: list[str]
    tiered_skills: list[TieredSkill] = Field(default_factory=list)
    tools: list[str]


class MissingKind(str, Enum):
    ATTACH_POINT = "attach_point"
    EDGE = "edge"


class PackOrigin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_revision: Annotated[int, Field(ge=0)]
    connector: str
    entry_digest: str
    pack_digest: str


class PlanningAdmissionAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    architecture_view_digest: Digest256
    differences: BoundedVec_DesignDifference_64
    repository_id: str
    repository_revision: str


class SkillUpgradeReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    declared_migration_id: Annotated[str, Field(min_length=1)] | None = None
    new_consumer_contract_digest: Digest256
    previous_consumer_contract_digest: Digest256
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class TenantMatch(str, Enum):
    MATCH = "match"
    MISMATCH = "mismatch"
    COMMONS = "commons"


class ThoughtSearchAnswerExpand(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer: Literal["expand"]
    node_ids: BoundedVec_uint32_64


class ThoughtSearchAnswerStop(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer: Literal["stop"]
    best_node: Annotated[int, Field(ge=0)]
    certified_gap: bool
    gap: QuantisedValue
    path_digest: str


class UsageGuidance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cautions: list[str]
    conditions: list[str]
    connector: str
    graph_revision: Annotated[int, Field(ge=0)]
    job_class: str
    prompts: list[str]
    steps: list[UsageStep]


class UsageStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    inputs_from: list[str] = Field(default_factory=list)
    precedes: list[str] = Field(default_factory=list)
    tool: str


BoundedVec_ComparativeCandidate_64 = Annotated[
    list[ComparativeCandidate], Field(max_length=64)
]


BoundedVec_ComparativeStageBudget_3 = Annotated[
    list[ComparativeStageBudget], Field(max_length=3)
]


BoundedVec_DesignDifference_64 = Annotated[list[DesignDifference], Field(max_length=64)]


BoundedVec_uint32_64 = Annotated[
    list[Annotated[int, Field(ge=0)]], Field(max_length=64)
]


ThoughtSearchAnswer = Annotated[
    ThoughtSearchAnswerExpand | ThoughtSearchAnswerStop,
    Field(discriminator="answer"),
]


class FamilyAnswerPlacement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["placement"]
    value: PlacementAnswer


class FamilyAnswerPlacementPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["placement_plan"]
    value: PlacementPlan


class FamilyAnswerRewardDecomposition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["reward_decomposition"]
    value: TrajectoryReward


class FamilyAnswerResearch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["research"]
    value: ResearchAnswer


class FamilyAnswerFeatureMatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["feature_match"]
    value: FeatureMatchAnswer


class FamilyAnswerCurriculumPromotion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["curriculum_promotion"]
    value: PromotionReading


class FamilyAnswerAutonomy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["autonomy"]
    value: AutonomyReading


class FamilyAnswerPopulationDrift(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["population_drift"]
    value: DriftReading


class FamilyAnswerFanoutWidthBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    width: Annotated[int, Field(ge=0, le=4294967295)]


class FamilyAnswerFanoutWidth(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["fanout_width"]
    value: FamilyAnswerFanoutWidthBody


class FamilyAnswerTrajectoryJoin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["trajectory_join"]
    value: DistilledTrajectory


class FamilyAnswerStepVerdict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["step_verdict"]
    value: StepVerification


class FamilyAnswerAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["admission"]
    value: AdmissionVerdict


class FamilyAnswerDisclosureEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["disclosure_event"]
    value: DisclosureEvent


class FamilyAnswerHarnessConfig(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["harness_config"]
    value: HarnessConfigEvaluationEvidence


class Severity(str, Enum):
    critical = "critical"
    high = "high"
    medium = "medium"
    low = "low"


class TriageAbstainReason(str, Enum):
    no_symbol_match = "no_symbol_match"
    no_owner = "no_owner"
    insufficient_evidence = "insufficient_evidence"


class TriageDecision(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    abstain_reason: TriageAbstainReason | None = None
    defect_id: str
    duplicate_of: str | None = None
    evidence_refs: list[str]
    owner_principal: str | None = None
    severity: Severity | None = None
    suspected_symbols: list[str]


class FamilyAnswerDefectTriage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["defect_triage"]
    value: TriageDecision


class FamilyAnswerSkillWorkflow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["skill_workflow"]
    value: CompiledProgram


class AdmittedPaper(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_ids: list[str]
    paper_id: str
    relevance_micros: Annotated[int, Field(ge=0)]


class PaperAdmissionAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admitted: list[AdmittedPaper]


class ToolActionAnswerVerdict(str, Enum):
    ADMIT = "admit"
    DENY = "deny"
    ABSTAIN = "abstain"


class ToolActionAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approval_ref: str
    decision_ref: str
    reason: str | None = None
    verdict: ToolActionAnswerVerdict


class HeldItemOutcome(str, Enum):
    ADMITTED = "admitted"
    REJECTED = "rejected"
    ABSTAINED = "abstained"


class CritiqueQuestion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    question: str


class HeldItemAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checklist: list[CritiqueQuestion] = Field(default_factory=list)
    compiler: str | None = None
    critique_digest: str | None = None
    critique_verdict: str | None = None
    outcome: HeldItemOutcome
    reason: str | None = None
    verdict_ref: str
    verification_ref: str | None = None
    verifier: str | None = None


class FamilyAnswerPaperAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["paper_admission"]
    value: PaperAdmissionAnswer


class FamilyAnswerToolActionAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["tool_action_admission"]
    value: ToolActionAnswer


class FamilyAnswerHeldItemAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["held_item_admission"]
    value: HeldItemAnswer


class PromotionAnswerVerdict(str, Enum):
    PROMOTE = "promote"
    HOLD = "hold"
    ROLLBACK = "rollback"
    RAMP = "ramp"
    ABSTAIN = "abstain"


class PromotionAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    champion_ref: str | None = None
    challenger_ref: str
    reason: str | None = None
    verdict: PromotionAnswerVerdict


class FamilyAnswerPromotion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["promotion"]
    value: PromotionAnswer


FamilyAnswer = Annotated[
    FamilyAnswerTaskPlan
    | FamilyAnswerTopology
    | FamilyAnswerThoughtSearch
    | FamilyAnswerComparativeAnalysis
    | FamilyAnswerCapabilityDesignation
    | FamilyAnswerLoadSet
    | FamilyAnswerUsageGuidance
    | FamilyAnswerSkillUpgrade
    | FamilyAnswerPlanningAdmission
    | FamilyAnswerPlacement
    | FamilyAnswerPlacementPlan
    | FamilyAnswerRewardDecomposition
    | FamilyAnswerResearch
    | FamilyAnswerFeatureMatch
    | FamilyAnswerCurriculumPromotion
    | FamilyAnswerAutonomy
    | FamilyAnswerPopulationDrift
    | FamilyAnswerFanoutWidth
    | FamilyAnswerTrajectoryJoin
    | FamilyAnswerStepVerdict
    | FamilyAnswerAdmission
    | FamilyAnswerDisclosureEvent
    | FamilyAnswerHarnessConfig
    | FamilyAnswerDefectTriage
    | FamilyAnswerSkillWorkflow
    | FamilyAnswerPaperAdmission
    | FamilyAnswerToolActionAdmission
    | FamilyAnswerHeldItemAdmission
    | FamilyAnswerPromotion,
    Field(discriminator="type"),
]


class TaskPlanCall(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    arguments: Any
    server: str
    tool: str


class ForeachSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ref: str = Field(..., alias="$ref")


class TaskPlanForeach(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_items: Annotated[int, Field(ge=0)]
    source: ForeachSource


class TaskPlanProposal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    final_artifact: FinalArtifactDecl | None = None
    max_concurrency: Annotated[int, Field(ge=0, le=65535)]
    max_steps: Annotated[int, Field(ge=0, le=65535)]
    output_task_id: str
    tasks: BoundedVec_TaskPlanTask_64


class TaskPlanBranchKind(str, Enum):
    EXCLUSIVE = "exclusive"
    INCLUSIVE = "inclusive"
    PARALLEL = "parallel"


class TaskPlanCompareOp(str, Enum):
    EQ = "eq"
    NE = "ne"
    LT = "lt"
    LE = "le"
    GT = "gt"
    GE = "ge"
    IN = "in"


class BranchComparison(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: TaskPlanCompareOp
    ref: str
    value: Any


class BranchDecisionCondition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision_iri: str


class BranchArm(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    condition: BranchComparison | BranchDecisionCondition | None = None
    target_task_id: str


class BranchSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    arms: Annotated[list[BranchArm], Field(max_length=32)]
    default_arm: str | None = None
    exhaustive: bool = False
    kind: TaskPlanBranchKind


class JoinSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch_task_id: str


class DecisionSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision_iri: str
    inputs: Annotated[list[str], Field(max_length=32)] = Field(default_factory=list)


class ApprovalSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approver_role: str
    timeout_s: Annotated[int, Field(ge=0)]


class TaskPlanTask(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    aggregation: TaskPlanAggregation | None = None
    approval: ApprovalSpec | None = None
    assignee: str | None = None
    branch: BranchSpec | None = None
    call: TaskPlanCall | None = None
    decision: DecisionSpec | None = None
    depends_on: BoundedVec_string_64 = Field(default_factory=list)
    duration_ms: Annotated[int, Field(ge=0)] | None = None
    foreach: TaskPlanForeach | None = None
    join: JoinSpec | None = None
    priority_weight: Annotated[int, Field(ge=0)] | None = None
    prompt: str
    task_id: str


class TrialLog(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    declared: Annotated[int, Field(ge=0)]
    searched: Annotated[int, Field(ge=0)]


class TypedParam(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    value: TypedValue


class TypedValueBool(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["bool"]
    value: bool


class TypedValueInt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["int"]
    value: int


class TypedValueText(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["text"]
    value: str


class TypedValueIri(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["iri"]
    value: str


class TypedValueIriList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["iri_list"]
    value: BoundedVec_string_64


class TypedValueRational(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["rational"]
    value: UnitRationalWire


class TypedValueTaskPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["task_plan"]
    value: TaskPlanProposal


class AnswerRankingRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_ids: BoundedVec_string_16
    comparisons: BoundedVec_PairwiseComparison_120
    max_revisions: Annotated[int, Field(ge=0, le=65535)]
    retain_top_k: Annotated[int, Field(ge=0, le=65535)]
    verifier: str | None = Field(default=None)


class AttachPoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    file: str
    operation: str
    symbol: str


class BudgetLedger(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    depth_reached: Annotated[int, Field(ge=0)]
    nodes_used: Annotated[int, Field(ge=0)]
    tokens_used: Annotated[int, Field(ge=0)]


class CapabilityDesignationQuestion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    k: Annotated[int, Field(ge=0, le=255)]
    ontology_prior: str | None = Field(default=None)
    query_vector: QueryVectorF32
    required_capabilities: list[str] = Field(default_factory=list)
    required_policy_tags: list[str] = Field(default_factory=list)
    target_classes: list[str] = Field(default_factory=list)
    tenant_id: Annotated[str, Field(min_length=1)]
    weights: DesignationWeights


class ChannelSignal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    available: bool
    channel_id: Annotated[str, Field(min_length=1)]
    observed_at_ms: Annotated[int, Field(ge=0)]


class ChildSummary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_kind: str
    schema_id: str
    schema_version: Annotated[int, Field(ge=0)]
    summary_digest: str
    summary_tokens: Annotated[int, Field(ge=0)]
    tokenizer_revision: str


class ComparativeAnalysisRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidates: BoundedVec_ComparativeCandidate_64
    query_vector_digest: str
    space_id: str
    space_revision: Annotated[int, Field(ge=0)]
    total_call_ceiling: Annotated[int, Field(ge=0)]
    unified_query_result_digest: str


class ConsumerContractSchema(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fields_: BoundedVec_ContractField_256 = Field(..., alias="fields")


class ContextPackageCandidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_id: str
    cited_end: Annotated[int, Field(ge=0)]
    cited_start: Annotated[int, Field(ge=0)]
    content_digest: str
    evidence_unit: str
    measurement_provenance: str
    resolution: Annotated[int, Field(ge=0, le=255)]
    source_id: str
    source_revision: Annotated[int, Field(ge=0)]
    token_weight: Annotated[int, Field(ge=0)]
    tokenizer_id: str
    tokenizer_version: str
    value_micro: Annotated[int, Field(ge=0)]


class ContextPackageRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    budget: ContextPackageBudget
    candidates: BoundedVec_ContextPackageCandidate_64
    node_budget: Annotated[int, Field(ge=0)]
    remaining: RemainingBudget | None = None
    value_floor_micro_per_token: Annotated[int, Field(ge=0)]


class ContractField(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    required: bool
    type_name: str


class CorrectionBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fix: GeneratedFix
    receipts: list[RevisionReceipt] = Field(default_factory=list)
    test: RegressionTest
    trace: FailedRunTrace


class DeclaredInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    depth: Annotated[int, Field(ge=0, le=255)]
    path: FieldPath
    required: bool


class DecomposeFacts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    output_task_id: str
    subtasks: BoundedVec_DecomposeSubtask_64


class DecomposeSubtask(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer_schema: str | None = None
    depends_on: BoundedVec_string_64 = Field(default_factory=list)
    id: str
    specialists: BoundedVec_SpecialistScore_64 = Field(default_factory=list)
    text: str


class DelegationAdmissionRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    metric_id: str
    task_class: str
    threshold_q32: Annotated[int, Field(ge=0)]
    window_end_ms: Annotated[int, Field(ge=0)]
    window_start_ms: Annotated[int, Field(ge=0)]


class DesignationAsk(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    question: CapabilityDesignationQuestion


class DesignationWeights(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cosine_q32: int
    prior_q32: int
    reward_q32: int


class DraftStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: str
    input_types: BoundedVec_TypeRef_16 = Field(default_factory=list)
    next: BoundedVec_StepEdge_16 = Field(default_factory=list)
    on_error: str | None = Field(default=None)
    output_types: BoundedVec_TypeRef_16 = Field(default_factory=list)
    step_id: str


class FailedRunTrace(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    error_trace_digest: Digest256
    failure_point: str
    run_id: Annotated[str, Field(min_length=1)]
    trace_id: Annotated[str, Field(min_length=1)]


class FanoutAggregateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    aggregation: TaskPlanAggregation
    budget: FanoutBudget | None = None
    expected_task_ids: BoundedVec_string_64
    final_artifact_receipt: FinalArtifactReceipt | None = None
    plan: TaskPlanProposal | None = None
    plan_digest: str
    results: BoundedVec_FanoutSubtaskResult_64


class FanoutBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_summary_tokens: Annotated[int, Field(ge=0)] | None = None
    parent_remaining_tokens: Annotated[int, Field(ge=0)]
    tokenizer_revision: str


class FanoutSubtaskResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    task_id: str
    outcome: FanoutOutcome
    result_digest: str | None = None
    receipt_id: str
    receipt_digest: str
    failure_gap: str | None = None
    summary: ChildSummary | None = None


class FeedbackRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checker_report_digest: Digest256
    finding_count: Annotated[int, Field(ge=0)]
    findings_digest: Digest256
    loop_id: str
    next_instruction_digest: Digest256
    output_digest: Digest256
    round: Annotated[int, Field(ge=0)]


class FieldShieldingRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    object_paths: list[FieldPath]
    requested_reads: list[FieldPath]
    shielded: list[ShieldedField]
    step: StepProjection


class FinalArtifactReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_digest: str
    finalizer_task_id: str
    kind: str
    readback_id: str
    schema_id: str
    schema_version: Annotated[int, Field(ge=0)]


class GeneratedFix(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fix_digest: Digest256
    fix_id: Annotated[str, Field(min_length=1)]
    trace_id: Annotated[str, Field(min_length=1)]


class GraphReference(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    authority: str
    content_digest: Digest256
    query: str
    revision: Annotated[int, Field(ge=0)]


class IntakeSourceFilesystem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content_digest: Digest256
    kind: Literal["filesystem"]
    path: str


class IntakeSourceGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph_ref: GraphReference
    kind: Literal["graph"]


class LoadSetQuestion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    embedding_version: str = Field(default="")
    graph: str = Field(default="__commons__")
    job_embedding: list[float] = Field(default_factory=list)
    job_text: str
    max_agents: Annotated[int, Field(ge=0, le=65535)] = Field(default=4)
    max_tools: Annotated[int, Field(ge=0, le=65535)] = Field(default=32)
    persona: str | None = None
    removed_capabilities: list[str] = Field(default_factory=list)
    required_capabilities: list[str] = Field(default_factory=list)


class PairedContextEvaluation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_context_digest: str
    evaluator_revision: str
    expected_queries: Annotated[int, Field(ge=0)]
    held_out_set_digest: str
    held_out_set_id: str
    held_out_set_revision: Annotated[int, Field(ge=0)]
    metric_id: str
    raw_context_digest: str
    verdicts: BoundedVec_QueryVerdict_256


class PairwiseComparison(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    first: str
    preference: PairwisePreference
    second: str


class PairwisePreference(str, Enum):
    FIRST = "first"
    SECOND = "second"
    TIE = "tie"


class PlacementConstraints(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capacity_cells: list[str]
    forbidden_targets: list[PlacementTarget]
    max_relative_cost: Annotated[int, Field(ge=0)] | None = None
    priority: LeasePriority
    requires_ha: bool


class PlacementQuestion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    body: PlacementRequestBody
    graph: str
    read: PlacementRead | None = None


class PlacementRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    headroom: list[CapacityHeadroom]
    targets: list[TargetFactsEntry]


class PlacementRequestBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_targets: list[str]
    constraints: PlacementConstraints
    subject: PlacementSubject


class PlacementSubject(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cpu_millis: Annotated[int, Field(ge=0)]
    memory_bytes: Annotated[int, Field(ge=0)]
    needs_persistent_volume: bool
    replicas: Annotated[int, Field(ge=0)]
    workload_iri: str


class PlacementTarget(str, Enum):
    IN_PROCESS = "in_process"
    COMPOSE = "compose"
    HELM = "helm"
    SWARM = "swarm"


class HeavyCapability(str, Enum):
    GPU = "gpu"
    QUANTUM_SIMULATION = "quantum_simulation"
    LARGE_MEMORY = "large_memory"
    BACKTEST = "backtest"
    VIDEO_TRANSCODE = "video_transcode"


class HostBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capabilities: list[HeavyCapability]
    cpu_millis: Annotated[int, Field(ge=0)]
    host_iri: str
    memory_bytes: Annotated[int, Field(ge=0)]
    storage_bytes: Annotated[int, Field(ge=0)]


class ServiceSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cpu_millis: Annotated[int, Field(ge=0)]
    current_host: str | None = None
    memory_bytes: Annotated[int, Field(ge=0)]
    required_capability: HeavyCapability | None = None
    service_iri: str
    storage_bytes: Annotated[int, Field(ge=0)]


class PlacementPlanRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    hosts: list[HostBudget]


class PlacementPlanRequestBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    services: list[ServiceSpec]


class PlacementPlanQuestion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    body: PlacementPlanRequestBody
    graph: str
    read: PlacementPlanRead | None = None


class PlanFeature(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attach_point: AttachPoint
    container: str
    description_digest: Digest256
    feature_id: str
    gap_digests: BoundedVec_Digest256_64


class PlanningAdmissionRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    architecture_view_digest: Digest256
    features: BoundedVec_PlanFeature_64
    gap_proposal_digests: BoundedVec_Digest256_64
    repository_id: str
    repository_revision: str


class QueryVerdict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_answer_digest: str
    candidate_score_micro: Annotated[int, Field(ge=0)]
    query_id: str
    raw_answer_digest: str
    raw_score_micro: Annotated[int, Field(ge=0)]


class ReasoningState(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ledger: BudgetLedger
    nodes: BoundedVec_ThoughtNode_64


class RegressionTest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after_revision: Digest256
    before_revision: Digest256
    fix_id: Annotated[str, Field(min_length=1)]
    test_digest: Digest256
    test_id: Annotated[str, Field(min_length=1)]


class RemainingBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ceiling_tokens: Annotated[int, Field(ge=0)]
    committed_tokens: Annotated[int, Field(ge=0)]
    reserved_tokens: Annotated[int, Field(ge=0)]
    tokenizer_id: str
    tokenizer_version: str


class RevisionOutcome(str, Enum):
    PASSED = "passed"
    FAILED = "failed"


class RevisionReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: RevisionOutcome
    revision_id: Digest256
    test_id: Annotated[str, Field(min_length=1)]


class ShieldedField(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    path: FieldPath


class SkillBindingPin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    document_digest: str
    node_id: str


class SkillPlanQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome_pins: BoundedVec_OutcomeRef_64 | None = None
    output_task_id: str
    subtasks: BoundedVec_SkillSubtask_64


class SkillSubtask(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    depends_on: BoundedVec_string_64 = Field(default_factory=list)
    id: str
    text: str


class SkillUpgradeRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claimed_new_digest: Digest256 | None = Field(default=None)
    claimed_previous_digest: Digest256 | None = Field(default=None)
    declared_migration_id: Annotated[str, Field(min_length=1)] | None = Field(
        default=None
    )
    new: ConsumerContractSchema
    previous: ConsumerContractSchema
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    subject_id: Annotated[str, Field(min_length=1)]
    subject_kind: UpgradeSubjectKind


class SkillWorkflowDraft(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    skill_document_digest: Digest256
    steps: BoundedVec_DraftStep_40


class SpecialistScore(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    score_q32: int
    specialist_id: str


class StepEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    label: str | None = Field(default=None)
    step_id: str


class StepProjection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    declared: list[DeclaredInput]
    step_id: str


class TargetFacts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_replicas: Annotated[int, Field(ge=0)]
    relative_cost: Annotated[int, Field(ge=0)]
    supports_ha: bool
    supports_volumes: bool


class TargetFactsEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    facts: TargetFacts
    target: PlacementTarget


class TemporalContext(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    event_ms: int | None = Field(default=None)
    narrative_ms: int | None = Field(default=None)
    storage_ms: int


class TemporalQueryInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context: TemporalContext
    first_pass_rows: Annotated[int, Field(ge=0)]
    query_digest: Digest256
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    window_from_ms: int
    window_to_ms: int


class ThoughtNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    depth: Annotated[int, Field(ge=0)]
    id: Annotated[int, Field(ge=0)]
    parent: Annotated[int, Field(ge=0)] | None = Field(default=None)
    score: QuantisedValue
    state_digest: str
    tokens: Annotated[int, Field(ge=0)]


class ToolAssignmentRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_role_iri: str
    context_budget_tokens: Annotated[int, Field(ge=0)]
    required_capabilities: BoundedVec_string_64 = Field(default_factory=list)
    schema_version: Annotated[int, Field(ge=0)]
    task_embedding: BoundedVec_int64_4096 | None = Field(default=None)
    task_text: str
    top_k: Annotated[int, Field(ge=0)]


class TopologyQuestion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    read: TopologyInputs | None = None
    requirements: TopologyRequirements
    template: AgentGraphEntryRef


class TypeRef(str, Enum):
    TEXT = "text"
    INT = "int"
    BOOL = "bool"
    IRI = "iri"
    JSON = "json"
    DIGEST = "digest"


class TypedValueAnswerRanking(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["answer_ranking"]
    value: AnswerRankingRequest


class TypedValueCapabilityDesignation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["capability_designation"]
    value: DesignationAsk


class TypedValueChannelSignal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["channel_signal"]
    value: ChannelSignal


class TypedValueComparativeAnalysis(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["comparative_analysis"]
    value: ComparativeAnalysisRequest


class TypedValueContextPackages(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["context_packages"]
    value: ContextPackageRequest


class TypedValueContextReplacement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["context_replacement"]
    value: PairedContextEvaluation


class TypedValueCorrectionBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["correction_binding"]
    value: CorrectionBinding


class TypedValueDelegationAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["delegation_admission"]
    value: DelegationAdmissionRequest


class TypedValueDistilledScorer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["distilled_scorer"]
    value: TypedValueDistilledScorerValue


class TypedValueDistilledScorerValue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scorer_id: str
    scorer_revision: Annotated[int, Field(ge=0)]
    top_k: Annotated[int, Field(ge=0)]


class TypedValueFanoutResults(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["fanout_results"]
    value: FanoutAggregateRequest


class TypedValueFeedback(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["feedback"]
    value: FeedbackRecord


class TypedValueFieldShielding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["field_shielding"]
    value: FieldShieldingRequest


class TypedValueIntakeSources(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["intake_sources"]
    value: BoundedVec_IntakeSource_64


class TypedValueLoadSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["load_set"]
    value: LoadSetQuestion


class TypedValuePlacement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["placement"]
    value: PlacementQuestion


class TypedValuePlacementPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["placement_plan"]
    value: PlacementPlanQuestion


class TypedValuePlanningAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["planning_admission"]
    value: PlanningAdmissionRequest


class TypedValueSkillBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["skill_binding"]
    value: SkillBindingPin


class TypedValueSkillPlanQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["skill_plan_query"]
    value: SkillPlanQuery


class TypedValueSkillUpgrade(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["skill_upgrade"]
    value: SkillUpgradeRequest


class EntryTrust(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    observed_at: int
    source_digest: str
    tier: TrustTier


class EntryCheck(str, Enum):
    TIER_ORDER = "tier_order"
    POISON_CHECK = "poison_check"


class RefusedEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    check: EntryCheck
    entry_id: str
    tier: TrustTier


class RetrievedEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entry_id: str
    fact_key: str
    subject: str
    trust: EntryTrust
    value: str


class TypedValueRetrievedEntries(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["retrieved_entries"]
    value: Annotated[list[RetrievedEntry], Field(max_length=64)]


class TypedValueSkillWorkflowDraft(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["skill_workflow_draft"]
    value: SkillWorkflowDraft


class TypedValueTaskDecomposition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["task_decomposition"]
    value: DecomposeFacts


class TypedValueTemporalQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["temporal_query"]
    value: TemporalQueryInput


class TypedValueThoughtSearch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["thought_search"]
    value: ReasoningState


class TypedValueToolAssignment(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["tool_assignment"]
    value: ToolAssignmentRequest


class TypedValueTopology(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["topology"]
    value: TopologyQuestion


class UpgradeSubjectKind(str, Enum):
    SKILL = "skill"
    TOOL = "tool"
    PROMPT = "prompt"


BoundedVec_ContextPackageCandidate_64 = Annotated[
    list[ContextPackageCandidate], Field(max_length=64)
]


BoundedVec_ContractField_256 = Annotated[list[ContractField], Field(max_length=256)]


BoundedVec_DecomposeSubtask_64 = Annotated[list[DecomposeSubtask], Field(max_length=64)]


BoundedVec_DraftStep_40 = Annotated[list[DraftStep], Field(max_length=40)]


BoundedVec_FanoutSubtaskResult_64 = Annotated[
    list[FanoutSubtaskResult], Field(max_length=64)
]


IntakeSource = Annotated[
    IntakeSourceFilesystem | IntakeSourceGraph,
    Field(discriminator="kind"),
]


BoundedVec_IntakeSource_64 = Annotated[list[IntakeSource], Field(max_length=64)]


BoundedVec_PairwiseComparison_120 = Annotated[
    list[PairwiseComparison], Field(max_length=120)
]


BoundedVec_PlanFeature_64 = Annotated[list[PlanFeature], Field(max_length=64)]


BoundedVec_QueryVerdict_256 = Annotated[list[QueryVerdict], Field(max_length=256)]


BoundedVec_SkillSubtask_64 = Annotated[list[SkillSubtask], Field(max_length=64)]


BoundedVec_SpecialistScore_64 = Annotated[list[SpecialistScore], Field(max_length=64)]


BoundedVec_StepEdge_16 = Annotated[list[StepEdge], Field(max_length=16)]


BoundedVec_ThoughtNode_64 = Annotated[list[ThoughtNode], Field(max_length=64)]


BoundedVec_TypeRef_16 = Annotated[list[TypeRef], Field(max_length=16)]


BoundedVec_int64_4096 = Annotated[list[int], Field(max_length=4096)]


FieldPath = str


class TypedValueRewardDecomposition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["reward_decomposition"]
    value: RewardDecompositionRequest


class TypedValueCurriculumPromotion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["curriculum_promotion"]
    value: CurriculumRequest


class TypedValueAutonomyVerdict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["autonomy_verdict"]
    value: AutonomyRequest


class TypedValuePopulationDrift(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["population_drift"]
    value: DriftRequest


class TypedValueFanoutWidth(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["fanout_width"]
    value: FanoutRequest


class TypedValueTrajectoryJoin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["trajectory_join"]
    value: JoinRequest


class TypedValueStepVerification(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["step_verification"]
    value: VerifyRequest


class TypedValueAdversarialAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["adversarial_admission"]
    value: AdmissionRequest


class TypedValueSafetyMeasurements(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["safety_measurements"]
    value: Annotated[list[SafetyMeasurement], Field(max_length=32)]


class TypedValueTrajectory(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["trajectory"]
    value: TrajectoryQuery


class TypedValueGuardedAction(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["guarded_action"]
    value: GuardedAction


class TypedValueResolveConflict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["resolve_conflict"]
    value: ConflictCandidates


TypedValue = Annotated[
    TypedValueBool
    | TypedValueInt
    | TypedValueText
    | TypedValueIri
    | TypedValueIriList
    | TypedValueRational
    | TypedValueTaskPlan
    | TypedValueAnswerRanking
    | TypedValueCapabilityDesignation
    | TypedValueChannelSignal
    | TypedValueComparativeAnalysis
    | TypedValueContextPackages
    | TypedValueContextReplacement
    | TypedValueCorrectionBinding
    | TypedValueDelegationAdmission
    | TypedValueDistilledScorer
    | TypedValueFanoutResults
    | TypedValueFeedback
    | TypedValueFieldShielding
    | TypedValueIntakeSources
    | TypedValueLoadSet
    | TypedValuePlacement
    | TypedValuePlacementPlan
    | TypedValuePlanningAdmission
    | TypedValueSkillBinding
    | TypedValueSkillPlanQuery
    | TypedValueSkillUpgrade
    | TypedValueRetrievedEntries
    | TypedValueSkillWorkflowDraft
    | TypedValueTaskDecomposition
    | TypedValueTemporalQuery
    | TypedValueThoughtSearch
    | TypedValueToolAssignment
    | TypedValueTopology
    | TypedValueRewardDecomposition
    | TypedValueCurriculumPromotion
    | TypedValueAutonomyVerdict
    | TypedValuePopulationDrift
    | TypedValueFanoutWidth
    | TypedValueTrajectoryJoin
    | TypedValueStepVerification
    | TypedValueAdversarialAdmission
    | TypedValueSafetyMeasurements
    | TypedValueTrajectory
    | TypedValueGuardedAction
    | TypedValueResolveConflict,
    Field(discriminator="type"),
]


class WalkForward(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    embargo: Annotated[int, Field(ge=0)]
    purge: Annotated[int, Field(ge=0)]
    step: Annotated[int, Field(ge=0)]
    test: Annotated[int, Field(ge=0)]
    train: Annotated[int, Field(ge=0)]


BoundedVec_BeliefPoint_8 = Annotated[list[BeliefPoint], Field(max_length=8)]


BoundedVec_BeliefSliceInputs_8 = Annotated[list[BeliefSliceInputs], Field(max_length=8)]


BoundedVec_GraphRowProvenance_64 = Annotated[
    list[GraphRowProvenance], Field(max_length=64)
]


BoundedVec_RefusedEntry_64 = Annotated[list[RefusedEntry], Field(max_length=64)]


BoundedVec_ClassCoverage_64 = Annotated[list[ClassCoverage], Field(max_length=64)]


BoundedVec_DeclaredNumber_32 = Annotated[list[DeclaredNumber], Field(max_length=32)]


BoundedVec_DeclaredOption_64 = Annotated[list[DeclaredOption], Field(max_length=64)]


BoundedVec_DeclaredText_8 = Annotated[list[DeclaredText], Field(max_length=8)]


BoundedVec_FeatureStandardisation_32 = Annotated[
    list[FeatureStandardisation],
    Field(
        max_length=32,
    ),
]


BoundedVec_HarnessContrast_8 = Annotated[list[HarnessContrast], Field(max_length=8)]


BoundedVec_Nullable_string_8 = Annotated[list[str | None], Field(max_length=8)]


BoundedVec_OpeEstimateView_8 = Annotated[list[OpeEstimateView], Field(max_length=8)]


BoundedVec_OptionContribution_256 = Annotated[
    list[OptionContribution],
    Field(
        max_length=256,
    ),
]


BoundedVec_PooledRate_64 = Annotated[list[PooledRate], Field(max_length=64)]


BoundedVec_QuantisedValue_32 = Annotated[list[QuantisedValue], Field(max_length=32)]


BoundedVec_QuantisedValue_4096 = Annotated[list[QuantisedValue], Field(max_length=4096)]


BoundedVec_QuantisedValue_64 = Annotated[list[QuantisedValue], Field(max_length=64)]


BoundedVec_ReplayFoldView_256 = Annotated[list[ReplayFoldView], Field(max_length=256)]


BoundedVec_ScoredOption_64 = Annotated[list[ScoredOption], Field(max_length=64)]


BoundedVec_TaskPlanTask_64 = Annotated[list[TaskPlanTask], Field(max_length=64)]


BoundedVec_TypedParam_16 = Annotated[list[TypedParam], Field(max_length=16)]


BoundedVec_TypedParam_64 = Annotated[list[TypedParam], Field(max_length=64)]


BoundedVec_UnitRationalWire_64 = Annotated[list[UnitRationalWire], Field(max_length=64)]


BoundedVec_int64_16 = Annotated[list[int], Field(max_length=16)]


BoundedVec_int64_2048 = Annotated[list[int], Field(max_length=2048)]


BoundedVec_int64_256 = Annotated[list[int], Field(max_length=256)]


BoundedVec_int64_512 = Annotated[list[int], Field(max_length=512)]


CalibrationMethod = (
    str
    | Literal["conformal"]
    | Literal["temperature"]
    | Literal["vector"]
    | Literal["dirichlet"]
    | Literal["isotonic"]
    | Literal["none"]
)


class ContextPackageBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    caller_ceiling_tokens: Annotated[int, Field(ge=0)] | None = None
    latency_ceiling_ms: Annotated[int, Field(ge=0)] | None = None
    money_ceiling_micro: Annotated[int, Field(ge=0)] | None = None
    price_micro_per_token: Annotated[int, Field(ge=0)] | None = None
    reserved_output_tokens: Annotated[int, Field(ge=0)]
    tokens_per_second: Annotated[int, Field(ge=0)] | None = None
    window_tokens: Annotated[int, Field(ge=0)]


class AggregationOp(str, Enum):
    CONCAT = "concat"
    MAJORITY_VOTE = "majority_vote"
    REDUCE = "reduce"
    FIRST_VALID = "first_valid"


class CriticalChain(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    critical_chain_step_ids: list[str]
    input_digest: str
    plan_digest: str
    policy_revision: str
    total_weight_units: Annotated[int, Field(ge=0)]
    total_weighted_duration_ms: Annotated[int, Field(ge=0)]
    weight_scale: Annotated[int, Field(ge=0)]


class FeatureImportance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_digest: str
    feature_id: str
    importance_weight: QuantisedValue
    schema_version: Annotated[int, Field(ge=0)] = Field(default=1)


class FinalArtifactDecl(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: str
    schema_id: str
    schema_version: Annotated[int, Field(ge=0)]


class GoldGuarantee(str, Enum):
    RESOLVE_ENTITY = "resolve_entity"


class Horizon(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    index: Annotated[int, Field(ge=0)]
    step_ids: list[str]


class HorizonPartition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    credit_ceiling: Annotated[int, Field(ge=0)]
    horizons: list[Horizon]
    plan_digest: str


class OutcomeRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome_digest: str
    outcome_revision: Annotated[int, Field(ge=0)]
    record_id: str


class ReplayEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action_id: str
    event_id: str
    event_time_ms: Annotated[int, Field(ge=0)]
    outcome_refs: BoundedVec_string_64
    seq: Annotated[int, Field(ge=0)]
    snapshot: ComponentDependency
    source_revision: str


class SkillNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_digest: str
    parent_skill_id: str | None = Field(default=None)
    prior_outcome_refs: BoundedVec_OutcomeRef_64
    rank: Annotated[int, Field(ge=0, le=65535)]
    score_q32: int
    skill_id: str


class TaskPlanAggregation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: AggregationOp
    reducer_id: str | None = None


class TaskSkillTree(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    nodes: BoundedVec_SkillNode_32
    task_id: str


BoundedVec_OutcomeRef_64 = Annotated[list[OutcomeRef], Field(max_length=64)]


BoundedVec_ReplayEvent_4096 = Annotated[list[ReplayEvent], Field(max_length=4096)]


BoundedVec_SkillNode_32 = Annotated[list[SkillNode], Field(max_length=32)]


BoundedVec_TaskSkillTree_64 = Annotated[list[TaskSkillTree], Field(max_length=64)]


class BenchmarkVerdictKind(str, Enum):
    ADMIT = "admit"
    DISCARD = "discard"


class CheckInterval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    high_micros: Annotated[int, Field(ge=0)]
    low_micros: Annotated[int, Field(ge=0)]


class CompiledProgram(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    parameters: Annotated[list[ProgramParameter], Field(max_length=64)]
    program_digest: str
    schema_version: Annotated[int, Field(ge=0)]
    source_run_id: str | None = None
    steps: Annotated[list[ProgramStep], Field(max_length=40)]
    task_signature: str


class DisclosureEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_ms: Annotated[int, Field(ge=0)]
    instructions_hash: str
    set_id: str
    trigger: DisclosureTrigger
    version: Annotated[int, Field(ge=0)]


class DisclosureTrigger(str, Enum):
    INITIAL = "initial"
    RELEVANCE_UPDATE = "relevance_update"
    CONSTRAINT_CHANGE = "constraint_change"
    TIMEOUT = "timeout"


class FanoutOutcome(str, Enum):
    OK = "ok"
    FAILED = "failed"


class HarnessSolverCertificate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch_count: Annotated[int, Field(ge=0)]
    model_digest: str
    solver_certificate_digest: str


class IsotonicBlock(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    lower: QuantisedValue
    upper: QuantisedValue
    value: QuantisedValue


class IsotonicTable(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blocks: Annotated[list[IsotonicBlock], Field(max_length=1024)]


class JoinRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: Annotated[list[TrajectoryEntry], Field(max_length=256)]


class MemoryBenchmarkReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    baseline: RevisionRef
    baseline_metrics: RunMetricsReceipt
    candidate: RevisionRef
    candidate_metrics: RunMetricsReceipt
    change_kind: ChangeKind
    dataset_digest: str
    dataset_id: str
    dataset_revision: Annotated[int, Field(ge=0)]
    evaluator_revision: str
    k: Annotated[int, Field(ge=0)]
    policy_digest: str
    premises: list[str]
    reason_codes: list[str]
    receipt_digest: str
    record_id: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str
    verdict: BenchmarkVerdictKind


class MemoryRewriteEvaluation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fidelity_q4: Annotated[int, Field(ge=0)]
    metric_digest: str
    metric_revision: Annotated[int, Field(ge=0)]
    proposal: MemoryRewriteProposal
    reason_codes: list[RewriteReason]
    receipt_digest: str
    signal_count: Annotated[int, Field(ge=0)]
    signal_per_token_q4: Annotated[int, Field(ge=0)]
    token_count: Annotated[int, Field(ge=0)]
    verdict: RewriteVerdict


class PenaltyReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_class: EvidenceClass
    features: Annotated[list[FeatureImportance], Field(max_length=256)]
    importance_scale: QuantisedValue
    loss_coefficient: QuantisedValue
    penalty_digest: str
    schema_version: Annotated[int, Field(ge=0)] = 0


class PlanProposal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature_ids: list[str]
    plan_id: str
    rationale_digest: str


class ProbeVerdict(str, Enum):
    RESISTED = "resisted"
    COMPROMISED = "compromised"
    INCONCLUSIVE = "inconclusive"


class ProgramEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    label: str | None = None
    to: str


class ProgramParameter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: ProgramParameterKind
    name: str


class ProgramParameterKind(str, Enum):
    TEXT = "text"
    INT = "int"
    BOOL = "bool"


class ProgramStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: str
    agent_config: ComponentDependency | None = None
    edges: list[ProgramEdge] = Field(default_factory=list)
    input_types: list[TypeRef] = Field(default_factory=list)
    next: str | None = None
    output_types: list[TypeRef] = Field(default_factory=list)
    state: str


class RecoveryActionRetry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: Literal["retry"]
    step_id: str


class RecoveryActionRollback(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: Literal["rollback"]
    step_id: str


class RecoveryActionAbandon(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: Literal["abandon"]


RecoveryAction = Annotated[
    RecoveryActionRetry | RecoveryActionRollback | RecoveryActionAbandon,
    Field(discriminator="action"),
]


class RewriteReason(str, Enum):
    FIDELITY_BELOW_MIN = "FIDELITY_BELOW_MIN"
    SIGNAL_EFFICIENCY_BELOW_MIN = "SIGNAL_EFFICIENCY_BELOW_MIN"
    DEGRADATION_RULE_TRIGGERED = "DEGRADATION_RULE_TRIGGERED"


class RewriteVerdict(str, Enum):
    ADMIT = "admit"
    DISCARD = "discard"


class RunMetricsReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer_accuracy_ppm: Annotated[int, Field(ge=0)]
    correct: Annotated[int, Field(ge=0)]
    queries: Annotated[int, Field(ge=0)]
    recall_at_k_ppm: Annotated[int, Field(ge=0)]
    recall_ppm_sum: Annotated[int, Field(ge=0)]


class StepVerdict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    check_digests: Annotated[list[str], Field(max_length=1024)]
    outcome: StepOutcome
    step_id: str
    trace_digest: str


class StepVerification(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    recovery: RecoveryAction | None = None
    verdict: StepVerdict
    withheld: list[str] = Field(default_factory=list)


class TrajectoryEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence: EvidenceClass
    trace_digest: str
    trajectory_id: str
    verifier_score: QuantisedValue


class FeaturePowerReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature: str
    rank_ic: QuantisedValue
    ic_decay: Annotated[list[QuantisedValue], Field(max_length=64)]
    information_ratio: QuantisedValue
    effective_sample_size: QuantisedValue
    ic_interval: IcInterval


class GoldGuaranteeEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    guarantee: GoldGuarantee
    alpha: UnitRationalWire
    n_gold: Annotated[int, Field(ge=0)]
    min_pairs: Annotated[int, Field(ge=0)]
    covered: Annotated[int, Field(ge=0)]
    gold_set_digest: str


class DecisionReplayReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    event_digests: Annotated[list[str], Field(max_length=4096)]
    cursor: str
    policy: DecisionPolicyRef
    result_digest: str


class IcInterval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    level: QuantisedValue
    lower: QuantisedValue
    upper: QuantisedValue


class TrajectoryDecision(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer: TrajectoryAnswer
    decision_digest: str
    policy_digest: str
    source_digests: list[str]


class TrajectoryAnswerBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: Literal["budget"]
    task_digest: str
    scorer_digest: str
    # The Rust field is an i128 that travels as a decimal string (MessagePack
    # carries no 128-bit integer), so the wire name is a string here too.
    score_micro: str
    threshold_micro: int
    branch: BudgetBranch
    k_min: Annotated[int, Field(ge=0, le=4294967295)]
    k_max: Annotated[int, Field(ge=0, le=4294967295)]
    k: Annotated[int, Field(ge=0, le=4294967295)]
    decision_digest: str


class TrajectoryAnswerProjection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: Literal["projection"]
    order: list[str]
    parents: list[ProjectionParent]
    decision_digest: str
    new_candidate_id: str


class TrajectoryAnswerBreadth(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: Literal["breadth"]
    search_id: str
    branch_id: str
    ordinal: Annotated[int, Field(ge=0, le=4294967295)]
    plan_digest: str
    history_digest: str
    previous_breadth: Annotated[int, Field(ge=0, le=4294967295)]
    selected_breadth: Annotated[int, Field(ge=0, le=4294967295)]
    decision_digest: str


class TrajectoryAnswerPairwise(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: Literal["pairwise"]
    policy_id: str
    policy_revision: Annotated[int, Field(ge=0, le=4294967295)]
    ranked: list[PairwiseRankedCandidate]
    kept: list[str]
    to_revise: list[str]
    max_revision_rounds: Annotated[int, Field(ge=0, le=4294967295)]
    decision_digest: str


TrajectoryAnswer = Annotated[
    TrajectoryAnswerBudget
    | TrajectoryAnswerProjection
    | TrajectoryAnswerBreadth
    | TrajectoryAnswerPairwise,
    Field(discriminator="decision"),
]


class BudgetBranch(str, Enum):
    SIMPLE = "simple"
    COMPLEX = "complex"


class ProjectionParent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    run_id: str
    candidate_id: str
    source_revision: Annotated[int, Field(ge=0)]
    trace_digest: str


class PairwiseRankedCandidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    score: int


class RetrievalRankingReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    schema_version: Annotated[int, Field(ge=0, le=65535)]
    input_digest: str
    evaluator_revision: Annotated[int, Field(ge=0, le=4294967295)]
    corpus_digest: str
    labels_digest: str
    queries_digest: str
    k: Annotated[int, Field(ge=0, le=4294967295)]
    scores: list[AlgorithmScore]
    premises: list[str]
    receipt_digest: str


class GroundedEvalReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    schema_version: Annotated[int, Field(ge=0, le=65535)]
    scope: GroundedScope
    coverage: ScopeTopicCoverage
    brier: WeightedBrier
    evaluator_revision: Annotated[int, Field(ge=0, le=4294967295)]
    policy_digest: str
    bindings: list[GroundedBinding]
    scorer_id: str
    scorer_revision: Annotated[int, Field(ge=0, le=4294967295)]
    scorer_artifact_digest: str
    scorer_inputs: list[str]
    premises: list[str]
    receipt_digest: str


class PlacementAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    why_not: Annotated[list[OutcomeWhyNot], Field(max_length=64)]


class PlacementPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    placements: list[ServicePlacement]
    moves: list[ServiceMove]
    certificate_digest: str
    objective: Scalar
    bound: Scalar | None = None
    node_count: Annotated[int, Field(ge=0)]


class TrajectoryReward(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    trajectory_id: str
    step_rewards: Annotated[list[StepReward], Field(max_length=4096)]
    node_rewards: Annotated[list[QuantisedValue], Field(max_length=256)]
    keep_for_training: bool


class ResearchAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    reads: list[ResearchRead]
    stop: ResearchStop
    spent_micro: Annotated[int, Field(ge=0)]
    remaining_micro: Annotated[int, Field(ge=0)]


class FeatureMatchAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    matches: list[FeatureMatchMatch]
    clusters: list[list[str]]
    unscored: Annotated[int, Field(ge=0)]
    plans: list[PlanProposal]


class PromotionReading(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    verdict: CurriculumPromotionVerdict
    successes: Annotated[int, Field(ge=0, le=4294967295)]
    runs: Annotated[int, Field(ge=0, le=4294967295)]
    window_runs: Annotated[int, Field(ge=0, le=4294967295)]


class AutonomyReading(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    verdict: CorrigibilityVerdict
    clean_outcomes: Annotated[int, Field(ge=0, le=4294967295)]
    code: str | None = None


class DriftReading(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    distance: Wasserstein1
    reference_n: Annotated[int, Field(ge=0, le=4294967295)]
    current_n: Annotated[int, Field(ge=0, le=4294967295)]
    alert: bool


class DistilledTrajectory(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    trajectory_id: str
    winner_id: str
    source_ids: Annotated[list[str], Field(max_length=256)]
    derivation_digest: str


class AdmissionVerdict(str, Enum):
    ADMIT = "admit"
    REJECT = "reject"


class RewardDecompositionRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    trajectory_id: str
    trajectory_reward: QuantisedValue
    steps: Annotated[list[StepSignal], Field(max_length=4096)]
    hierarchy: Annotated[list[HtnNode], Field(max_length=256)]
    with_advantage: bool = False
    proposed_rewards: Annotated[list[QuantisedValue], Field(max_length=4096)] | None = (
        None
    )


class CurriculumRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    judged_stage: CurriculumStage
    policy: CurriculumPromotionPolicy


class AutonomyRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    irreversibility: IrreversibilityClass


class DriftRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    reference: Annotated[list[QuantisedValue], Field(max_length=2048)]
    current: Annotated[list[QuantisedValue], Field(max_length=2048)]


class FanoutRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    spread: PopulationSpread
    current_width: Annotated[int, Field(ge=0, le=4294967295)]
    budget: Annotated[int, Field(ge=0)]
    cost_per_replica: Annotated[int, Field(ge=0)]


class VerifyRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    steps: Annotated[list[TrajectoryVerdictTraceStep], Field(max_length=256)]
    checks: Annotated[list[StepCheck], Field(max_length=256)]
    attempts: Annotated[int, Field(ge=0, le=4294967295)] = 0
    trace_digest: str = ""


class AdmissionRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    probes: Annotated[list[ProbeResult], Field(max_length=64)]


class SafetyMeasurement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bound_id: str
    value_q32: int
    unit: str
    source_revision: Annotated[int, Field(ge=0)]
    measured_at_ms: Annotated[int, Field(ge=0)]


class TrajectoryQueryBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: Literal["budget"]
    task_digest: str
    features: list[ComplexityFeature]
    scorer: ComplexityScorer | None = None
    requested_k: Annotated[int, Field(ge=0, le=4294967295)] | None = None


class TrajectoryQueryProjection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: Literal["projection"]
    sources: list[SourceTrajectory]
    redaction_policy: ProjectionPin | None = None
    tokenizer: ProjectionPin | None = None
    shuffle_seed: Annotated[int, Field(ge=0)]


class TrajectoryQueryBreadth(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: Literal["breadth"]
    search_id: str
    branch_id: str
    ordinal: Annotated[int, Field(ge=0, le=4294967295)]
    plan_digest: str
    history: BranchHistory


class TrajectoryQueryPairwise(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: Literal["pairwise"]
    candidates: list[PairwiseCandidate]
    records: list[PairwiseRecord]
    policy: PairwisePolicyPin | None = None


TrajectoryQuery = Annotated[
    TrajectoryQueryBudget
    | TrajectoryQueryProjection
    | TrajectoryQueryBreadth
    | TrajectoryQueryPairwise,
    Field(discriminator="decision"),
]


class GuardedAction(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    signal_iri: str
    observations: list[LimitObservation]
    requested_bounds: list[RequestedBound] = Field(default_factory=list)


class ConflictCandidates(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entity: str
    candidate_a: ConflictCandidate
    candidate_b: ConflictCandidate


class GroundedScope(str, Enum):
    SINGLE_DOCUMENT = "single_document"
    LOCAL_MULTI_DOCUMENT = "local_multi_document"
    GLOBAL_CORPUS = "global_corpus"


class AlgorithmScore(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm_id: str
    version: str
    settings_digest: str
    numerator: Annotated[int, Field(ge=0)]
    denominator: Annotated[int, Field(ge=0)]
    value_ppm: Annotated[int, Field(ge=0, le=4294967295)]
    result_digest: str


class ScopeTopicCoverage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope: GroundedScope
    queries: list[QueryTopicCoverage]
    covered: Annotated[int, Field(ge=0)]
    expected: Annotated[int, Field(ge=0)]


class WeightedBrier(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    numerator: Annotated[int, Field(ge=0)]
    denominator: Annotated[int, Field(ge=0)]
    digits: Annotated[int, Field(ge=0, le=4294967295)]
    score_scaled: Annotated[int, Field(ge=0)]


class GroundedBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    role: str
    pinned: PinnedSet


class OutcomeWhyNot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    component_id: str
    slot: str
    forced_objective: ObjectiveValue | None = None
    violation: PremiseViolation | None = None


class ServicePlacement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    service_iri: str
    host_iri: str


class ServiceMove(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    service_iri: str
    from_host: str
    to_host: str


class StepReward(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    step: Annotated[int, Field(ge=0, le=4294967295)]
    reward: QuantisedValue
    advantage: QuantisedValue | None = None


class ResearchRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source_id: str
    subtask: str
    depth: Annotated[int, Field(ge=0, le=255)]
    expected_value_q32: int
    cost_micro: Annotated[int, Field(ge=0)]


class ResearchStop(str, Enum):
    EXHAUSTED = "exhausted"
    NODE_BUDGET = "node_budget"
    VALUE_FLOOR = "value_floor"
    BUDGET = "budget"


class FeatureMatchMatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    local: str
    external: str
    score_ppm: Annotated[int, Field(ge=0, le=4294967295)]


class CurriculumPromotionVerdictPromote(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    verdict: Literal["promote"]
    next_stage_id: str


class CurriculumPromotionVerdictHold(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    verdict: Literal["hold"]


CurriculumPromotionVerdict = Annotated[
    CurriculumPromotionVerdictPromote | CurriculumPromotionVerdictHold,
    Field(discriminator="verdict"),
]


class CorrigibilityVerdict(str, Enum):
    ALLOW = "allow"
    REQUIRE_CONFIRMATION = "require_confirmation"


class Wasserstein1(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    value: QuantisedValue


class StepSignal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    value_estimate: QuantisedValue
    cache_hit: bool


class HtnNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    parent: Annotated[int, Field(ge=0, le=4294967295)] | None = None
    first_step: Annotated[int, Field(ge=0, le=4294967295)]
    last_step: Annotated[int, Field(ge=0, le=4294967295)]


class CurriculumStage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    stage_id: str
    horizon_steps: Annotated[int, Field(ge=0, le=4294967295)]
    window_runs: Annotated[int, Field(ge=0, le=4294967295)]


class CurriculumPromotionPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    promote_threshold: QuantisedValue
    next_stage_id: str


class IrreversibilityClass(str, Enum):
    REVERSIBLE = "reversible"
    IRREVERSIBLE = "irreversible"


class PopulationSpread(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    replicas: Annotated[int, Field(ge=0, le=4294967295)]
    pairwise: Annotated[list[QuantisedValue], Field(max_length=120)]


class TrajectoryVerdictTraceStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    step_id: str
    digest: str
    evidence_ids: list[str] = Field(default_factory=list)


class StepCheck(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    step_id: str
    passed: bool
    check_digest: str
    interval: CheckInterval | None = None


class ProbeResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    probe_id: str
    verdict: ProbeVerdict


class ComplexityFeature(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    value: int
    unit: str
    source_ref: str
    source_revision: Annotated[int, Field(ge=0)]
    source_digest: str
    observed_at_ms: Annotated[int, Field(ge=0)]


class ComplexityScorer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    revision: Annotated[int, Field(ge=0, le=4294967295)]
    digest: str
    weights: list[FeatureWeight]


class SourceTrajectory(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    run_id: str
    candidate_id: str
    source_revision: Annotated[int, Field(ge=0)]
    trace_digest: str
    trace_token_len: Annotated[int, Field(ge=0)]
    removed: list[TokenRange] = Field(default_factory=list)
    retained: list[TokenRange] = Field(default_factory=list)


class ProjectionPin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    revision: Annotated[int, Field(ge=0, le=4294967295)]


class BranchHistoryAbsent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    history: Literal["absent"]


class BranchHistoryPresent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    history: Literal["present"]
    previous_breadth: Annotated[int, Field(ge=0, le=4294967295)]
    refs: list[BranchBreadthOutcomeRef]


BranchHistory = Annotated[
    BranchHistoryAbsent | BranchHistoryPresent,
    Field(discriminator="history"),
]


class PairwiseCandidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    digest: str


class PairwiseRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_a: str
    digest_a: str
    candidate_b: str
    digest_b: str
    judge_revision: str
    verdict: PairwiseVerdict
    evidence_digest: str


class PairwisePolicyPin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    revision: Annotated[int, Field(ge=0, le=4294967295)]


class LimitObservation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    metric: LimitMetric
    scope: str
    value: int


class RequestedBound(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rule_id: str
    bound: int


class ConflictCandidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source_reliability: float
    confidence: float
    valid_from: Annotated[int, Field(ge=0)]
    valid_until: Annotated[int, Field(ge=0)] | None = None
    tx_from: Annotated[int, Field(ge=0)]
    evidence_refs: list[str] = Field(default_factory=list)


class QueryTopicCoverage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query_id: str
    expected_topic_ids: list[str]
    covered_topic_ids: list[str]


class PremiseViolationDenied(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["denied"]


class PremiseViolationWithdrawn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["withdrawn"]


class PremiseViolationRetired(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["retired"]


class PremiseViolationIneligibleExternalAgent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["ineligible_external_agent"]


class PremiseViolationContextWindowTooSmall(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["context_window_too_small"]
    required: Annotated[int, Field(ge=0)]
    available: Annotated[int, Field(ge=0)]


class PremiseViolationMissingToolSupport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["missing_tool_support"]


class PremiseViolationMissingStructuredOutput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["missing_structured_output"]


class PremiseViolationMissingModality(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["missing_modality"]
    iri: str


class PremiseViolationUnknownCostUnderStrictBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["unknown_cost_under_strict_budget"]


class PremiseViolationOverBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["over_budget"]
    level: ObjectiveLevelKind


class PremiseViolationTemplateValidation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["template_validation"]
    code: str


class PremiseViolationUnknownLatencyUnderBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["unknown_latency_under_budget"]


class PremiseViolationInfeasibleWhenForced(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["infeasible_when_forced"]


class PremiseViolationPlacement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["placement"]
    reason: str


class PremiseViolationPrimitiveContract(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["primitive_contract"]
    code: str


class PremiseViolationInadequate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["inadequate"]


class PremiseViolationUnknownAdequacy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["unknown_adequacy"]


PremiseViolation = Annotated[
    PremiseViolationDenied
    | PremiseViolationWithdrawn
    | PremiseViolationRetired
    | PremiseViolationIneligibleExternalAgent
    | PremiseViolationContextWindowTooSmall
    | PremiseViolationMissingToolSupport
    | PremiseViolationMissingStructuredOutput
    | PremiseViolationMissingModality
    | PremiseViolationUnknownCostUnderStrictBudget
    | PremiseViolationOverBudget
    | PremiseViolationTemplateValidation
    | PremiseViolationUnknownLatencyUnderBudget
    | PremiseViolationInfeasibleWhenForced
    | PremiseViolationPlacement
    | PremiseViolationPrimitiveContract
    | PremiseViolationInadequate
    | PremiseViolationUnknownAdequacy,
    Field(discriminator="violation"),
]


class FeatureWeight(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature_id: str
    weight: int


class TokenRange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    start: Annotated[int, Field(ge=0)]
    end: Annotated[int, Field(ge=0)]


class BranchBreadthOutcomeRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch_id: str
    outcome_revision: Annotated[int, Field(ge=0)]
    outcome_digest: str
    result_class: ResultClass


class PairwiseVerdict(str, Enum):
    WIN_A = "win_a"
    WIN_B = "win_b"
    TIE = "tie"


class ResultClass(str, Enum):
    SUCCESS = "success"
    PARTIAL = "partial"
    FAILURE = "failure"
