# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: decision.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import (
    BoundedVec_string_16,
    BoundedVec_string_32,
    BoundedVec_string_64,
    BoundedVec_string_256,
    ComponentDependency,
    DecisionPolicyRef,
    Digest256,
    EvidenceClass,
    PremiseClass,
    PremiseProvenance,
    PremiseRef,
    QuantisedValue,
    QuantScaleTag,
    QuestionKind,
    RecommendationApproval,
    ResolutionKind,
    TrustTier,
    UnitRationalWire,
)
from ..policy_evolution import GraderKind, RevisionSubject
from .shared_base_1 import (
    FeedbackEvent,
    FreshResult,
    JudgeCalibration,
    LifecycleRecordKind,
    ModelRef,
    PointerEvent,
    ProposalInput,
    RiskTier,
    SkillCanary,
)
from .shared_bounded import (
    BoundedVec_int64_2048,
    BoundedVec_UnitRationalWire_64,
    CalibrationMethod,
    ChangeKind,
    CompiledProgram,
    CriterionResult,
    EvalCandidate,
    FeatureImportance,
    GoldGuarantee,
    GroundedScope,
    HeadKind,
    LocalSkillPins,
    MemoryRewriteProposal,
    OpeEstimatorKind,
    OptimiserSpec,
    PinnedSet,
    ReplaySpec,
    SkillClassification,
    StatisticalDecisionRecord,
    StepOutcome,
    TaskPlan,
)
from .shared_bounded_vec import BoundedVec_int32_4096, RetrievalOutcome


class AbstentionResolution(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    option_id: str
    record_id: str
    resolution_id: str
    resolver: AbstentionResolver


class AbstentionResolverHuman(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    resolver: Literal["human"]


class AbstentionResolverModel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    producer: str
    prompt_digest: str | None = None
    resolver: Literal["model"]


AbstentionResolver = Annotated[
    AbstentionResolverHuman | AbstentionResolverModel,
    Field(discriminator="resolver"),
]


class AdapterDirection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    gain_q16: int
    unit_q30: BoundedVec_int32_4096


class AdapterEvalReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    adapted_mrr_q16: int
    adapter_digest: str
    base_mrr_q16: int
    graph: str
    losses: Annotated[int, Field(ge=0)]
    n_eval: Annotated[int, Field(ge=0)]
    n_training: Annotated[int, Field(ge=0)]
    passed: bool
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    space_digest: str
    ties: Annotated[int, Field(ge=0)]
    win_rate_lower_q16: int
    wins: Annotated[int, Field(ge=0)]
    win_rate_upper_q16: int
    scope: AdapterScope
    side: AdapterSide
    sources: list[SourceCount]
    training_digest: str
    revision: Annotated[int, Field(ge=0, le=4294967295)]
    parent_digest: str | None = None


class AdapterFitRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    holdout_per_mille: Annotated[int, Field(ge=0, le=65535)]
    max_gain_q16: int
    min_eval_items: Annotated[int, Field(ge=0)]
    question_id: str | None = None
    rank: Annotated[int, Field(ge=0, le=255)]
    scope: AdapterScope
    side: AdapterSide
    sources: list[OutcomeSource]
    space_digest: str
    window: RecordWindow


class ComponentContribution(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    component_id: str
    contribution: QuantisedValue
    slot: str


class DatasetSourceInline(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dataset: LabelledDataset
    source: Literal["inline"]


class DatasetSourceLogged(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    question_id: str
    source: Literal["logged"]


class DatasetSourcePairedVerdicts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source: Literal["paired_verdicts"]


DatasetSource = Annotated[
    DatasetSourceInline | DatasetSourceLogged | DatasetSourcePairedVerdicts,
    Field(discriminator="source"),
]


class DecisionEvalOpSubmit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["submit"]
    request: DecisionEvalRequest


class DecisionEvalOpStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["status"]
    request: DecisionJobStatusRequest


class DecisionEvalOpReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["receipt"]
    request: DecisionReceiptGetRequest


class DecisionEvalOpReceipts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["receipts"]
    request: DecisionReceiptListRequest


class DecisionEvalOpTimeline(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["timeline"]
    request: DecisionReceiptTimelineRequest


class BenchmarkDataset(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    id: str
    queries: list[BenchmarkQuery]
    revision: Annotated[int, Field(ge=0)]


class BenchmarkQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_evidence_ids: list[str]
    query_id: str
    reference_answer_digest: str


class EvalCaseKind(str, Enum):
    GOLDEN = "golden"
    REAL_PROMPT = "real_prompt"
    AUTHOR_JUDGED = "author_judged"


class EvalCaseSource(str, Enum):
    AUTHORED = "authored"
    TRACE = "trace"
    CORRECTION = "correction"
    REVIEW_SIGNAL = "review_signal"


class TrajectoryKind(str, Enum):
    SKILL = "skill"
    TOOL = "tool"


class SuiteBand(str, Enum):
    HEALTHY = "healthy"
    TOO_LOW = "too_low"
    SATURATED = "saturated"


class ToolMock(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    args_digest: str
    result_digest: str
    tool: str


class TrajectoryStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: TrajectoryKind
    name: str


class SkillEvalCase(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    case_id: str
    expected_digest: str | None = None
    expected_trajectory: list[TrajectoryStep] = Field(default_factory=list)
    input_digest: str
    kind: EvalCaseKind
    skill_ref: str
    source: EvalCaseSource
    tool_mocks: list[ToolMock] = Field(default_factory=list)


class EnvironmentAttestation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    env_digest: str
    host_paths_read: Annotated[int, Field(ge=0)]
    sandbox_digest: str


class SkillEvalResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attestation: EnvironmentAttestation
    case_id: str
    outcome_score_ppm: Annotated[int, Field(ge=0)]
    passed: bool
    trajectory_score_ppm: Annotated[int, Field(ge=0)] | None = None


class SuiteReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    band: SuiteBand
    case_count: Annotated[int, Field(ge=0)]
    golden_ppm: Annotated[int, Field(ge=0)]
    judged_ppm: Annotated[int, Field(ge=0)]
    pass_rate_ppm: Annotated[int, Field(ge=0)]
    real_ppm: Annotated[int, Field(ge=0)]


class SkillEvalRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actual_digest: str
    actual_trajectory: list[TrajectoryStep] = Field(default_factory=list)
    attestation: EnvironmentAttestation
    case_id: str
    judged_passed: bool | None = None
    run_trace_id: str | None = None


class SkillEvalRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calibration: JudgeCalibration | None = None
    cases: list[SkillEvalCase]
    known_tools: list[str]
    runs: list[SkillEvalRun]
    skill_ref: str
    tenant_id: str


class StoredSkillEvalResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    result: SkillEvalResult
    run_trace_id: str | None = None


class RefusedEvalCase(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    case_id: str
    code: str


class SkillEvalOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    premises: list[str]
    refused: list[RefusedEvalCase]
    report: SuiteReport
    results: list[StoredSkillEvalResult]
    skill_ref: str


class DecisionEvalOpSkillEval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["skill_eval"]
    request: SkillEvalRequest


class SkillEvalCaseAddRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    case: SkillEvalCase
    known_tools: list[str]
    tenant_id: str


class DecisionEvalOpSkillEvalCaseAdd(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["skill_eval_case_add"]
    request: SkillEvalCaseAddRequest


class SkillEvalReportRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    skill_ref: str
    tenant_id: str


class SkillEvalReportAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calibration: JudgeCalibration | None = None
    report: SuiteReport | None = None
    skill_ref: str


class DecisionEvalOpSkillEvalReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["skill_eval_report"]
    request: SkillEvalReportRequest


class SkillEvalCalibrateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calibration: JudgeCalibration
    skill_ref: str
    tenant_id: str


class DecisionEvalOpSkillEvalCalibrate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["skill_eval_calibrate"]
    request: SkillEvalCalibrateRequest


class DecisionEvalOpDelegationQuality(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["delegation_quality"]
    request: DelegationQualityRequest


class DecisionEvalOpMemoryChangeBenchmarkSubmit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["memory_change_benchmark_submit"]
    request: MemoryChangeBenchmarkRequest


class DecisionEvalOpMemoryRewriteSubmit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["memory_rewrite_submit"]
    request: MemoryRewriteProposal


class RunReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    run_id: str
    skill: ComponentDependency
    pins: LocalSkillPins
    results: list[CriterionResult]
    completion_revision: Annotated[int, Field(ge=0)]


class LocalCertificationRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    schema_version: Annotated[int, Field(ge=0)]
    tenant_id: str
    idempotency_key: str
    skill: ComponentDependency
    classification: SkillClassification
    dependencies: list[ComponentDependency]
    pins: LocalSkillPins
    criterion_ids: list[str]
    receipt: RunReceipt


class DecisionEvalOpCertifyLocalSkill(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["certify_local_skill"]
    request: LocalCertificationRequest


class CritiqueAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    passed: bool


class HeldItemCritiqueRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answers: list[CritiqueAnswer]
    content_digest: str
    graph: str
    item_ref: str
    tenant_id: str


class DecisionEvalOpHeldItemCritique(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["held_item_critique"]
    request: HeldItemCritiqueRequest


class CertificationReadRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    component_id: str
    definition_digest: str
    tenant_id: str


class DecisionEvalOpCertification(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["certification"]
    request: CertificationReadRequest


class DelegationQualityRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    observations: BoundedVec_QualityObservation_10000
    policy: DecisionPolicyRef
    scope: str
    tenant_id: str
    threshold: QualityThreshold | None = Field(default=None)
    window: DelegationQualityWindow


class DelegationQualityWindow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end_ms: Annotated[int, Field(ge=0)]
    observation_count: Annotated[int, Field(ge=0)]
    start_ms: Annotated[int, Field(ge=0)]


class MemoryChangeBenchmarkRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    baseline: RevisionRef2
    baseline_results: RunResults
    candidate: RevisionRef2
    candidate_results: RunResults
    change_kind: ChangeKind
    dataset: BenchmarkDataset
    evaluator_revision: str
    idempotency_key: str
    k: Annotated[int, Field(ge=0)]
    policy: DecisionPolicyRef
    record_id: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str


class QualityObservation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_digest: Digest256
    observation_id: str
    observed_at_ms: Annotated[int, Field(ge=0)]
    score: Annotated[int, Field(ge=0)]


class QualityThreshold(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    metric_name: str
    min_observations: Annotated[int, Field(ge=0)]
    minimum_value: Annotated[int, Field(ge=0)]


class QueryResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer_text: str
    query_id: str
    top_ids: list[str]


class RevisionRef2(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    revision: Annotated[int, Field(ge=0)]


class RunResults(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    results: list[QueryResult]
    revision: RevisionRef2


BoundedVec_QualityObservation_10000 = Annotated[
    list[QualityObservation], Field(max_length=10000)
]


class DecisionEvalOpRetrievalRankingSubmit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["retrieval_ranking_submit"]
    request: RetrievalRankingRequest


class DecisionEvalOpGroundedAnswerSubmit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["grounded_answer_submit"]
    request: GroundedAnswerRequest


DecisionEvalOp = Annotated[
    DecisionEvalOpSubmit
    | DecisionEvalOpStatus
    | DecisionEvalOpReceipt
    | DecisionEvalOpReceipts
    | DecisionEvalOpTimeline
    | DecisionEvalOpDelegationQuality
    | DecisionEvalOpSkillEval
    | DecisionEvalOpSkillEvalCaseAdd
    | DecisionEvalOpSkillEvalReport
    | DecisionEvalOpSkillEvalCalibrate
    | DecisionEvalOpMemoryChangeBenchmarkSubmit
    | DecisionEvalOpMemoryRewriteSubmit
    | DecisionEvalOpCertifyLocalSkill
    | DecisionEvalOpCertification
    | DecisionEvalOpHeldItemCritique
    | DecisionEvalOpRetrievalRankingSubmit
    | DecisionEvalOpGroundedAnswerSubmit,
    Field(discriminator="op"),
]


class DecisionEvalRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate: EvalCandidate
    estimators: BoundedVec_OpeEstimatorKind_8
    gold_guarantee: GoldGuarantee | None = None
    gold_set_digest: str | None = None
    idempotency_key: str
    mode: EvalMode | None = None
    policy: DecisionPolicyRef
    source: DatasetSource
    tenant_id: str
    window: RecordWindow


class DecisionFitOpSubmit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["submit"]
    request: DecisionFitRequest


class DecisionFitOpStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["status"]
    request: DecisionJobStatusRequest


DecisionFitOp = Annotated[
    DecisionFitOpSubmit | DecisionFitOpStatus,
    Field(discriminator="op"),
]


class DecisionFitRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calibration_method: CalibrationMethod | None = None
    feature_schema: ComponentDependency
    features: BoundedVec_FeatureImportance_256 | None = None
    head_kind: HeadKind
    idempotency_key: str
    label_regime: LabelRegime
    optimiser: OptimiserSpec
    parent_head: ComponentDependency | None = None
    penalty: PenaltyObjective | None = None
    policy: DecisionPolicyRef
    source: DatasetSource
    tenant_id: str
    window: RecordWindow


class DecisionJobStatusRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    job_id: str
    tenant_id: str


class DecisionLogOpCommit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approval: RecommendationApproval | None = None
    evaluator: NamedEvaluator | None = None
    op: Literal["commit"]
    record: StatisticalDecisionRecord


class DecisionLogOpEvaluate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evaluation: DecisionOutcomeEvaluation
    op: Literal["evaluate"]
    tenant_id: str


class DecisionLogOpGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["get"]
    record_id: str
    tenant_id: str


class DecisionLogOpAggregate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["aggregate"]
    request: OutcomeAggregateRequest


class DecisionLogOpCompact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    limit: Annotated[int, Field(ge=0)]
    op: Literal["compact"]
    policy: DecisionPolicyRef
    tenant_id: str


class DecisionLogOpVerify(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["verify"]
    record_id: str
    tenant_id: str


class DecisionLogOpResolve(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["resolve"]
    resolution: AbstentionResolution
    tenant_id: str


class GuardrailRule(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    applies_to_class: str
    rule_id: str
    source_generation: str


class DecisionLogOpPromoteRule(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["promote_rule"]
    resolution_ids: Annotated[list[str], Field(max_length=64)]
    rule: GuardrailRule
    tenant_id: str


class DecisionLogOpProposeRule(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["propose_rule"]
    predecessor: Annotated[int, Field(ge=0)] | None = None
    rule: GuardrailRule
    scope: str
    source_output_digest: str
    tenant_id: str


class DecisionLogOpApproveRule(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["approve_rule"]
    rule_id: str
    source_output_digest: str
    tenant_id: str
    version: Annotated[int, Field(ge=0)]


class DecisionLogOpRevokeRule(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["revoke_rule"]
    rule_id: str
    tenant_id: str
    version: Annotated[int, Field(ge=0)]


class PolicyChange(str, Enum):
    CREATE = "create"
    UPDATE = "update"
    RETIRE = "retire"


class PolicyEntityRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    clause_digest: str
    entity_id: str
    rule_id: str


class PolicyActivated(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_set_digest: str
    change: PolicyChange
    entities: list[PolicyEntityRef]
    revision: str | None = None
    scope_ref: str


class DecisionLogOpPolicyActivation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    change: PolicyChange
    op: Literal["policy_activation"]
    receipt_digest: str
    source: str
    tenant_id: str


class DecisionLogOpLearn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["learn"]
    tenant_id: str
    write: LearningWrite


class HarnessComponentKind(str, Enum):
    SYSTEM_PROMPT = "system_prompt"
    GUARDRAILS = "guardrails"
    MEMORY = "memory"
    TOOL_GUIDANCE = "tool_guidance"
    SUBAGENT = "subagent"
    SKILL = "skill"
    SCRIPT = "script"
    PLUGIN = "plugin"


class HarnessAdoptionWrite(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    adopted_version_ref: str
    agent_ref: str
    applicability: Annotated[list[str], Field(max_length=64)] = []
    changed_component_kind: HarnessComponentKind
    conditions_digest: str
    confidence_ppm: Annotated[int, Field(ge=0, le=4294967295)]
    decision_record_digest: str
    deficiency: str
    evidence_run_ids: Annotated[list[str], Field(max_length=32)] = []
    situation: str
    task_class: str
    task_ref: str
    what_changed: str


class HarnessLessonQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of_ms: Annotated[int, Field(ge=0)]
    deficiency: str
    task_class: str
    trajectory_features: Annotated[list[str], Field(max_length=64)] = []


class HarnessLesson(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    applicability: Annotated[list[str], Field(max_length=64)] = []
    changed_component_kind: HarnessComponentKind
    confidence: float
    deficiency: str
    evidence_run_ids: Annotated[list[str], Field(max_length=32)]
    situation: str
    supersedes_id: str | None = None
    task_class: str
    what_changed: str


class HarnessLessonsFound(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    abstain_reason: str | None = None
    lessons: list[HarnessLesson]


class ProjectMode(str, Enum):
    reference = "reference"
    development = "development"
    evolving = "evolving"


class WouldDispatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dispatch_decision_id: str
    evidence_digests: list[str]
    mode: ProjectMode
    rows: list[str]
    slice_root: str


class ScenarioResult(str, Enum):
    passed = "passed"
    failed = "failed"


class ScenarioRun(BaseModel):
    model_config = ConfigDict(
        extra="forbid", frozen=True, defer_build=True, populate_by_name=True
    )

    branch: str = "main"
    commit: str
    evidence_digests: list[str] = []
    # MEDULLA-CONTRACT-R063: the Rust field is `phase_name`; the wire key stays `phase`.
    phase_name: str = Field(alias="phase")
    requirement_ids: list[str] = []
    result: ScenarioResult
    scenario_id: str
    schema_version: Annotated[int, Field(ge=0)] = 1


class StoredScenarioRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    recorded_ms: Annotated[int, Field(ge=0)]
    run: ScenarioRun


class StoredWouldDispatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    recorded_ms: Annotated[int, Field(ge=0)]
    record: WouldDispatch


class LifecycleRecordWriteWouldDispatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record: WouldDispatch
    record_kind: Literal["would_dispatch"]


class LifecycleRecordWriteScenarioRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record: ScenarioRun
    record_kind: Literal["scenario_run"]


LifecycleRecordWrite = Annotated[
    LifecycleRecordWriteWouldDispatch | LifecycleRecordWriteScenarioRun,
    Field(discriminator="record_kind"),
]


class LifecycleRecordQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch: str | None = None
    phase: str | None = None
    record_kind: LifecycleRecordKind


class LifecycleRecordsFound(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record_kind: LifecycleRecordKind
    scenario_runs: list[StoredScenarioRun] = []
    would_dispatch: list[StoredWouldDispatch] = []


class DecisionLogOpLifecycleRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["lifecycle_record"]
    record: LifecycleRecordWrite
    tenant_id: str


class DecisionLogOpLifecycleRecords(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["lifecycle_records"]
    query: LifecycleRecordQuery
    tenant_id: str


class DecisionLogOpHarnessAdoption(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["harness_adoption"]
    tenant_id: str
    write: HarnessAdoptionWrite


class DecisionLogOpHarnessLessons(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["harness_lessons"]
    query: HarnessLessonQuery
    tenant_id: str


class DecisionLogOpPointer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["pointer"]
    pointer_key: str
    tenant_id: str


ReviewDecision = Literal["approve", "veto"]


class RevisionReview(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: ReviewDecision
    digest: str
    reason: str
    revision_id: str


class DecisionLogOpReview(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["review"]
    review: RevisionReview
    tenant_id: str


class DecisionLogOpList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    from_ms: Annotated[int, Field(ge=0)] | None = None
    limit: Annotated[int, Field(ge=0)] | None = 50
    op: Literal["list"]
    question_kind: QuestionKind | None = None
    resolution_kind: ResolutionKind | None = None
    tenant_id: str
    to_ms: Annotated[int, Field(ge=0)] | None = None


class DecisionLogOpProvenance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["provenance"]
    record_id: str
    tenant_id: str


class DecisionLogOpWhyNot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    budget_ms: Annotated[int, Field(ge=0)] | None = None
    op: Literal["why_not"]
    option_id: str
    record_id: str
    tenant_id: str


class BranchRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch_id: str
    experience_revision: Annotated[int, Field(ge=0)]
    fusion_position: Annotated[int, Field(ge=0)] | None = None
    input_digest: str
    plan_digest: str
    result: BranchResult


class BranchRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    record_id: str
    revision: Annotated[int, Field(ge=0)]


class BranchResultGap(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    failure_gap: str
    kind: Literal["gap"]


class BranchResultOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["outcome"]
    outcome_digest: str


class BranchRetrievalReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    consumer_branch_id: str
    plan_digest: str
    refs: list[BranchRef]


class DecisionLogOpCapabilityOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision_id: str
    entity_id: str
    op: Literal["capability_outcome"]
    policy: DecisionPolicyRef
    reward_q32: int | None = Field(default=None)
    source_ids: BoundedVec_string_64 = Field(default_factory=list)
    success: bool | None = Field(default=None)
    tenant_id: str


class DecisionLogOpGenerationSpace(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    logical: str
    model: ModelRef | None = Field(default=None)
    op: Literal["generation_space"]
    tenant_id: str


class DecisionLogOpRunRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["run_record"]
    record: RunRecord
    tenant_id: str


class DecisionLogOpWriteback(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    computation: WritebackOp
    op: Literal["writeback"]
    tenant_id: str


class DecisionLogOpWritebackAudit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    change_set_id: str
    op: Literal["writeback_audit"]
    tenant_id: str


class HorizonCheckpoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ceiling: Annotated[int, Field(ge=0)]
    consumed: Annotated[int, Field(ge=0)]
    horizon_index: Annotated[int, Field(ge=0)]
    plan_digest: str
    remaining: Annotated[int, Field(ge=0)]
    reserved: Annotated[int, Field(ge=0)]
    rule: str


class InventoryItemInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of_ms: int
    external_id: str
    present_in: list[str] = Field(default_factory=list)


class PlanBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    command_digest: str
    planned_at_ms: Annotated[int, Field(ge=0)]
    repository_revision: str


class PrePlanTestReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_count: Annotated[int, Field(ge=0)]
    artifact_manifest_digest: str
    command_digest: str
    command_id: str
    completed_at_ms: Annotated[int, Field(ge=0)]
    exit_code: int
    repository_id: str
    repository_revision: str
    result_digest: str
    run_id: str
    started_at_ms: Annotated[int, Field(ge=0)]
    tenant_id: str


class QueuedProposalInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    proposal: ProposalInput
    source_values: dict[str, str] = Field(default_factory=dict)


class RiskFindingInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of_ms: int
    external_id: str
    finding_id: str
    risk_tier: RiskTier
    system_of_record: str


class RunOutcome2(str, Enum):
    SUCCEEDED = "succeeded"
    FAILED = "failed"
    CANCELLED = "cancelled"


class RunRecordBranchRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["branch_record"]
    record: BranchRecord


class RunRecordBranchRetrieval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["branch_retrieval"]
    receipt: BranchRetrievalReceipt


class ReplayOutcome(str, Enum):
    HIT = "hit"
    FALLBACK = "fallback"
    ABSTAIN = "abstain"


class ProgramReplay(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision_record_digest: str
    failed_step: Annotated[int, Field(ge=0, le=4294967295)] | None = None
    outcome: ReplayOutcome
    program_digest: str | None = None
    refusal_code: str | None = None
    run_id: str
    schema_version: Annotated[int, Field(ge=0, le=4294967295)]
    task_signature: str


class RunRecordProgramReplay(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["program_replay"]
    replay: ProgramReplay


class RunRecordTrace(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["trace"]
    trace: RunTraceRecord


class RunRecordCompiledProgram(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["compiled_program"]
    plan_binding: PlanBinding | None = None
    policy: DecisionPolicyRef
    preplan_receipt: PrePlanTestReceipt | None = None
    reusable: bool = Field(default=False)
    source: TraceSource
    trace: RunTraceRecord
    phrasings: Annotated[list[ProgramPhrasing], Field(max_length=16)] = Field(
        default_factory=list
    )
    match_threshold_micros: int | None = None


class RunRecordHorizonCheckpoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checkpoint: HorizonCheckpoint
    kind: Literal["horizon_checkpoint"]
    plan: TaskPlan
    policy: DecisionPolicyRef


class RunRecordInsight(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    insight: Any
    kind: Literal["insight"]


class RunTraceRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model_id: str
    outcome: RunOutcome2
    run_id: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    started_at_ms: Annotated[int, Field(ge=0)]
    steps: BoundedVec_TraceStep_256
    task_signature: str


class StepKind(str, Enum):
    TOOL_CALL = "tool_call"
    MODEL_CALL = "model_call"
    OTHER = "other"


class TraceArgument(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    value: TraceScalar


class TraceSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    node_id: str


class TraceStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action_ref: str
    arguments: BoundedVec_TraceArgument_32 | None = None
    index: Annotated[int, Field(ge=0)]
    kind: StepKind
    outcome: StepOutcome


class WritebackOpApprove(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["approve"]
    proposal_id: str
    queue_id: str


class WritebackOpPreflight(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["preflight"]
    proposal: ProposalInput
    source_values: dict[str, str] = Field(default_factory=dict)


class WritebackOpPropose(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    enabled_systems: list[str] = Field(default_factory=list)
    findings: list[RiskFindingInput] = Field(default_factory=list)
    inventory: list[InventoryItemInput] = Field(default_factory=list)
    kind: Literal["propose"]


class WritebackOpQueue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["queue"]
    proposals: list[QueuedProposalInput]
    queue_id: str


class WritebackOpRelease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["release"]
    queue_id: str


BoundedVec_TraceArgument_32 = Annotated[list[TraceArgument], Field(max_length=32)]


BoundedVec_TraceStep_256 = Annotated[list[TraceStep], Field(max_length=256)]


BranchResult = Annotated[
    BranchResultOutcome | BranchResultGap,
    Field(discriminator="kind"),
]


class RunRecordPairedVerdict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["paired_verdict"]
    verdict: PairedVerdict


RunRecord = Annotated[
    RunRecordCompiledProgram
    | RunRecordInsight
    | RunRecordHorizonCheckpoint
    | RunRecordBranchRecord
    | RunRecordBranchRetrieval
    | RunRecordTrace
    | RunRecordProgramReplay
    | RunRecordPairedVerdict,
    Field(discriminator="kind"),
]


TraceScalar = bool | int | str


class WritebackOpList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["list"]
    queue_id: str


WritebackOp = Annotated[
    WritebackOpPreflight
    | WritebackOpPropose
    | WritebackOpQueue
    | WritebackOpApprove
    | WritebackOpRelease
    | WritebackOpList,
    Field(discriminator="kind"),
]


class DecisionLogOpFeedbackContinuation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    loop_id: str
    op: Literal["feedback_continuation"]
    tenant_id: str


DecisionLogOp = Annotated[
    DecisionLogOpCommit
    | DecisionLogOpEvaluate
    | DecisionLogOpGet
    | DecisionLogOpAggregate
    | DecisionLogOpCompact
    | DecisionLogOpVerify
    | DecisionLogOpResolve
    | DecisionLogOpLearn
    | DecisionLogOpHarnessAdoption
    | DecisionLogOpHarnessLessons
    | DecisionLogOpPointer
    | DecisionLogOpReview
    | DecisionLogOpLifecycleRecord
    | DecisionLogOpLifecycleRecords
    | DecisionLogOpList
    | DecisionLogOpProvenance
    | DecisionLogOpWhyNot
    | DecisionLogOpPromoteRule
    | DecisionLogOpProposeRule
    | DecisionLogOpApproveRule
    | DecisionLogOpRevokeRule
    | DecisionLogOpPolicyActivation
    | DecisionLogOpCapabilityOutcome
    | DecisionLogOpGenerationSpace
    | DecisionLogOpRunRecord
    | DecisionLogOpWriteback
    | DecisionLogOpWritebackAudit
    | DecisionLogOpFeedbackContinuation,
    Field(discriminator="op"),
]


class DecisionOutcomeEvaluation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    backbone: BackboneBinding | None = None
    class_: EvidenceClass = Field(..., alias="class")
    evaluation_id: str
    fidelity: OutcomeFidelity
    lease_holder: str
    record_id: str
    selected_agent: str
    success: bool | None = None


class DecisionReceiptGetRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    receipt_digest: str
    tenant_id: str


class DecisionReceiptListRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after: str | None = None
    limit: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str


class DecisionReceiptTimelineRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after: str | None = None
    limit: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str


class EvalModeOffPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    mode: Literal["off_policy"]


class EvalModeReplay(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    mode: Literal["replay"]
    spec: ReplaySpec


EvalMode = Annotated[
    EvalModeOffPolicy | EvalModeReplay,
    Field(discriminator="mode"),
]


class FidelityCounts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    censored: Annotated[int, Field(ge=0)]
    final_output: Annotated[int, Field(ge=0)]
    full_step: Annotated[int, Field(ge=0)]
    tool_calls: Annotated[int, Field(ge=0)]


class GenerationEvalItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    active_q16: BoundedVec_int32_4096
    record_id: str
    shadow_q16: BoundedVec_int32_4096


class GenerationEvalRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    active_graph: str
    active_space: str
    items: BoundedVec_GenerationEvalItem_1024
    logical: str
    max_score_psi_q16: int
    min_eval_items: Annotated[int, Field(ge=0)]
    shadow_graph: str
    shadow_space: str
    top_k: Annotated[int, Field(ge=0, le=65535)]


class GenerationReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    active_embedded: Annotated[int, Field(ge=0)]
    active_graph: str
    active_mrr_q16: int
    active_space: str
    logical: str
    losses: Annotated[int, Field(ge=0)]
    n_eval: Annotated[int, Field(ge=0)]
    passed: bool
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    score_psi_q16: int | None = None
    shadow_embedded: Annotated[int, Field(ge=0)]
    shadow_graph: str
    shadow_mrr_q16: int
    shadow_space: str
    ties: Annotated[int, Field(ge=0)]
    win_rate_lower_q16: int
    wins: Annotated[int, Field(ge=0)]


class ItemLabelGold(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    acceptable: BoundedVec_string_64
    label: Literal["gold"]
    source: LabelSource


class ItemLabelLogged(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    commit_principal: str
    evaluation: OutcomeEvaluation
    executed: str
    label: Literal["logged"]
    logging_propensities: BoundedVec_UnitRationalWire_64
    pinned: bool
    propensity_source: PropensitySource


ItemLabel = Annotated[
    ItemLabelGold | ItemLabelLogged,
    Field(discriminator="label"),
]


class LabelRegimeFullLabel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    gold_set_digest: str
    regime: Literal["full_label"]


class LabelRegimeBanditLabel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    regime: Literal["bandit_label"]


LabelRegime = Annotated[
    LabelRegimeFullLabel | LabelRegimeBanditLabel,
    Field(discriminator="regime"),
]


class LabelSource(str, Enum):
    HUMAN = "human"
    SYNTHETIC_CONSTRUCTION = "synthetic_construction"
    LLM_RESOLVED = "llm_resolved"


class LabelledDataset(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature_names: BoundedVec_string_32
    feature_schema_digest: str
    items: BoundedVec_LabelledItem_4096
    scale: QuantScaleTag
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    synthetic: bool


class LabelledItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    audit_inclusion: UnitRationalWire | None = None
    candidate_ids: BoundedVec_string_64
    class_key: str
    features: BoundedVec_int64_2048
    item_id: str
    label: ItemLabel
    recorded_at_ms: Annotated[int, Field(ge=0)]


class LearningRecordedOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: RetrievalOutcome
    producer: str
    recorded: Literal["outcome"]
    recorded_at_ms: Annotated[int, Field(ge=0)]


class LearningRecordedFitted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    adapter_digest: str
    body: QueryAdapterBody
    receipt: AdapterEvalReceipt
    receipt_digest: str
    recorded: Literal["fitted"]


class LearningRecordedGeneration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    receipt: GenerationReceipt
    receipt_digest: str
    recorded: Literal["generation"]


class LearningRecordedPointer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    active: PointerEvent | None = None
    history: BoundedVec_PointerEvent_64 = Field(default_factory=list)
    key: str
    recorded: Literal["pointer"]
    stack: BoundedVec_PointerEvent_64 = Field(default_factory=list)


class LearningRecordedRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision_ids: BoundedVec_string_16
    negative_count: Annotated[int, Field(ge=0)]
    outcome_digest: str
    positive_count: Annotated[int, Field(ge=0)]
    premises: BoundedVec_string_4 = Field(default_factory=list)
    receipt_digest: str
    recorded: Literal["run"]
    run_id: str
    steps: BoundedVec_StepCredit_1024 = Field(default_factory=list)


class StepCredit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    advantage_q16: int
    baseline_revision: Annotated[int, Field(ge=0)]
    step_idx: Annotated[int, Field(ge=0)]


BoundedVec_StepCredit_1024 = Annotated[list[StepCredit], Field(max_length=1024)]


BoundedVec_string_4 = Annotated[list[str], Field(max_length=4)]


class ReceiptKind(str, Enum):
    DECISION_EVAL = "decision_eval"
    PROGRAM_EVALUATION = "program_evaluation"
    POLICY_EVALUATION = "policy_evaluation"
    ROLLOUT_SET = "rollout_set"
    MEASUREMENT_RUN = "measurement_run"
    REVIEW_APPROVAL = "review_approval"
    HARNESS_CONTRAST = "harness_contrast"
    CORRECTION_OUTCOMES = "correction_outcomes"


class MeasurementWindow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    champion_observed_at_ms: Annotated[int, Field(ge=0)] | None = None
    observed_at_ms: Annotated[int, Field(ge=0)]


class ReviewApproval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    author: str
    reviewer: str


class HeldOutEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    case_count: Annotated[int, Field(ge=0)]
    challenger_ref: str
    challenger_score_ppm: int
    champion_ref: str | None = None
    champion_score_ppm: int | None = None
    delta_ppm: int
    evaluation_set_digest: str
    grader_kind: GraderKind
    independent: bool
    measurement: MeasurementWindow | None = None
    receipt_digest: str
    receipt_kind: ReceiptKind
    review: ReviewApproval | None = None
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    subject: RevisionSubject


class Rollout(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    challenger_score_ppm: Annotated[int, Field(ge=0)] | None = None
    champion_score_ppm: Annotated[int, Field(ge=0)] | None = None
    seed: Annotated[int, Field(ge=0)]
    task_id: str
    trace_ref: str


BoundedVec_Rollout_4096 = Annotated[list[Rollout], Field(max_length=4096)]


class RolloutSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    champion_ref: str | None = None
    challenger_ref: str
    program_ref: str
    rollouts: BoundedVec_Rollout_4096
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class LearningRecordedRollouts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    case_count: Annotated[int, Field(ge=0)]
    challenger_ref: str
    challenger_score_ppm: int
    champion_ref: str | None = None
    champion_score_ppm: int | None = None
    delta_ppm: int
    evaluation_set_digest: str
    grader_kind: GraderKind
    independent: bool
    measurement: MeasurementWindow | None = None
    receipt_digest: str
    receipt_kind: ReceiptKind
    recorded: Literal["rollouts"]
    review: ReviewApproval | None = None
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    subject: RevisionSubject


class LearningWriteRecordRollouts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    set: RolloutSet
    write: Literal["record_rollouts"]


class AdapterVerdict(str, Enum):
    WATCHING = "watching"
    HEALTHY = "healthy"
    ROLLED_BACK = "rolled_back"


class AdapterMonitored(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    adapter_digest: str
    losses: Annotated[int, Field(ge=0)]
    min_outcomes: Annotated[int, Field(ge=0)]
    outcomes: Annotated[int, Field(ge=0)]
    scope: AdapterScope
    state: AdapterVerdict
    win_rate_upper_q16: int
    window: RecordWindow
    wins: Annotated[int, Field(ge=0)]


class LearningRecordedMonitored(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    adapter_digest: str
    losses: Annotated[int, Field(ge=0)]
    min_outcomes: Annotated[int, Field(ge=0)]
    outcomes: Annotated[int, Field(ge=0)]
    scope: AdapterScope
    state: AdapterVerdict
    win_rate_upper_q16: int
    window: RecordWindow
    wins: Annotated[int, Field(ge=0)]
    recorded: Literal["monitored"]


class CalibrationFitRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    question_id: str | None = None
    scorer_version: str
    window: RecordWindow


class LearningWriteFitCalibration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CalibrationFitRequest
    write: Literal["fit_calibration"]


class LearningWriteFitCatalogEncoder(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    catalog_ref: str
    write: Literal["fit_catalog_encoder"]


class CalibrationKnot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    relevant_ppm: Annotated[int, Field(ge=0)]
    score_ppm: Annotated[int, Field(ge=0)]


BoundedVec_CalibrationKnot_64 = Annotated[list[CalibrationKnot], Field(max_length=64)]


class CalibrationCurve(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    knots: BoundedVec_CalibrationKnot_64
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    scorer_version: str


class CalibrationReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    curve_digest: str
    n_pairs: Annotated[int, Field(ge=0)]
    n_relevant: Annotated[int, Field(ge=0)]
    passed: bool
    scorer_version: str


class CalibrationFitted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    curve: CalibrationCurve
    curve_digest: str
    receipt: CalibrationReceipt
    receipt_digest: str


class LearningRecordedCalibration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    curve: CalibrationCurve
    curve_digest: str
    receipt: CalibrationReceipt
    receipt_digest: str
    recorded: Literal["calibration"]


class GenerationCycleState(str, Enum):
    PUBLISHED = "published"
    REEMBEDDING = "reembedding"
    EVALUATED = "evaluated"
    ACTIVATED = "activated"
    REJECTED = "rejected"


class GenerationCycle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    logical_graph: str
    model_ref: ModelRef
    receipt_digest: str | None = None
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    shadow_graph: str
    state: GenerationCycleState


class GenerationEvaluated(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    receipt: GenerationReceipt
    receipt_digest: str


class GenerationCycleReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evaluation: GenerationEvaluated
    model_ref: ModelRef
    pointer_after: str | None = None
    pointer_before: str | None = None
    reembedded_nodes: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class GenerationCycleJob(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batches: Annotated[int, Field(ge=0)]
    cycle: GenerationCycle
    job_id: str
    lease_id: str | None = None
    next_node: Annotated[int, Field(ge=0)]
    receipt: GenerationCycleReceipt | None = None
    rejection: str | None = None
    reembedded_nodes: Annotated[int, Field(ge=0)]
    request_digest: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class LearningRecordedCycle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batches: Annotated[int, Field(ge=0)]
    cycle: GenerationCycle
    job_id: str
    lease_id: str | None = None
    next_node: Annotated[int, Field(ge=0)]
    receipt: GenerationCycleReceipt | None = None
    rejection: str | None = None
    reembedded_nodes: Annotated[int, Field(ge=0)]
    request_digest: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    recorded: Literal["cycle"]


class RegionMark(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_type: str
    revision: Annotated[int, Field(ge=0)]
    shard_id: Annotated[int, Field(ge=0)]


class FreshnessReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    completed_at_ms: Annotated[int, Field(ge=0)]
    cost_units_spent: Annotated[int, Field(ge=0)]
    logical_graph: str
    new_count: Annotated[int, Field(ge=0)]
    refresh_id: str
    regions: list[RegionMark]
    requests_spent: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    source_connection_iri: str
    stored: list[FreshResult]
    superseded_count: Annotated[int, Field(ge=0)]
    trigger: RefreshTrigger
    unchanged_count: Annotated[int, Field(ge=0)]


class LearningRecordedRefreshed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    completed_at_ms: Annotated[int, Field(ge=0)]
    cost_units_spent: Annotated[int, Field(ge=0)]
    logical_graph: str
    new_count: Annotated[int, Field(ge=0)]
    refresh_id: str
    regions: list[RegionMark]
    requests_spent: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    source_connection_iri: str
    stored: list[FreshResult]
    superseded_count: Annotated[int, Field(ge=0)]
    trigger: RefreshTrigger
    unchanged_count: Annotated[int, Field(ge=0)]
    recorded: Literal["refreshed"]


class LearningRecordedDistilledScores(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    persisted_at_ms: Annotated[int, Field(ge=0)]
    score_count: Annotated[int, Field(ge=0)]
    score_digest: Digest256
    scorer_id: str
    scorer_revision: Annotated[int, Field(ge=0)]
    recorded: Literal["distilled_scores"]


class DriftKind(str, Enum):
    DISTRIBUTION_SHIFT = "distribution_shift"
    VOCABULARY_GROWTH = "vocabulary_growth"
    QUALITY_DECAY = "quality_decay"
    STALENESS = "staleness"


class RefreshPriority(str, Enum):
    DOWNTIME = "downtime"
    ON_DEMAND = "on_demand"


class DriftSignal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: DriftKind
    observed_at: Annotated[int, Field(ge=0)]
    reference_generation: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    scope: str
    threshold_q16: int
    value_q16: int
    window: Annotated[int, Field(ge=0)]


class RegionRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_type: str
    revision_from: Annotated[int, Field(ge=0)]
    revision_to: Annotated[int, Field(ge=0)]
    shard_id: Annotated[int, Field(ge=0)]


BoundedVec_RegionRef_4096 = Annotated[list[RegionRef], Field(max_length=4096)]


class RefreshPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    logical_graph: str
    priority: RefreshPriority
    reason: DriftKind
    regions: BoundedVec_RegionRef_4096
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    target_generation: str


class FiringShard(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kinds: list[DriftKind]
    shard_id: Annotated[int, Field(ge=0)]


class ScheduledRefresh(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    plan: RefreshPlan
    plan_digest: str
    scheduled_at_ms: Annotated[int, Field(ge=0)]
    shard_generations: list[tuple[int, int]] = Field(default_factory=list)
    signals: list[DriftSignal] = Field(default_factory=list)


class DriftEvaluated(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    firing: list[FiringShard]
    logical_graph: str
    monitored_shards: Annotated[int, Field(ge=0)]
    scheduled: ScheduledRefresh | None = None


class ShardSwap(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    generation_after: Annotated[int, Field(ge=0)]
    generation_before: Annotated[int, Field(ge=0)]
    shard_id: Annotated[int, Field(ge=0)]


class DriftRefreshed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    logical_graph: str
    plan_digest: str
    reembedded_nodes: Annotated[int, Field(ge=0)]
    regions: list[RegionRef]
    shards: list[ShardSwap]
    signals: list[DriftSignal]


class LearningRecordedDriftPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    logical_graph: str
    region_budget: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    recorded: Literal["drift_policy"]


class LearningRecordedDriftRefreshed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    logical_graph: str
    plan_digest: str
    reembedded_nodes: Annotated[int, Field(ge=0)]
    regions: list[RegionRef]
    shards: list[ShardSwap]
    signals: list[DriftSignal]
    recorded: Literal["drift_refreshed"]


class LearningRecordedDrift(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    firing: list[FiringShard]
    logical_graph: str
    monitored_shards: Annotated[int, Field(ge=0)]
    scheduled: ScheduledRefresh | None = None
    recorded: Literal["drift"]


class LearningRecordedFeedback(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    event: FeedbackEvent
    premises: list[str]
    producer: str
    recorded_at_ms: Annotated[int, Field(ge=0)]
    recorded: Literal["feedback"]


class LearningRecordedPackageRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    package_digest: Digest256
    passed: bool
    recorded: Literal["package_run"]
    run_id: Annotated[str, Field(min_length=1)]


class LearningRecordedCatalogEncoder(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    catalog_digest: str
    catalog_ref: str
    dimension: Annotated[int, Field(ge=0)]
    items: Annotated[int, Field(ge=0)]
    levels: Annotated[int, Field(ge=0, le=255)]
    recorded: Literal["catalog_encoder"]


class SessionNoteBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content: str
    input_digest: Digest256
    note_id: str
    output_digest: Digest256
    run_id: str
    schema_version: Annotated[int, Field(ge=0)]
    session_id: str
    source_revision: Annotated[int, Field(ge=0)]
    task_id: str
    user_id: str


class LearningWriteRecordSessionNote(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    note: SessionNoteBody
    write: Literal["record_session_note"]


class LearningRecordedSessionNote(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    note_id: str
    record_digest: str
    recorded: Literal["session_note"]
    run_receipt_digest: str
    stored: bool


class PolicyBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blob_digest: str
    candidate_set_digest: str
    commit: str
    expected_policy_revision: str | None = None
    invariant_generation: str
    path: str
    repository: str
    review_receipt_digest: str


class PolicyReview(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    author: str
    binding: PolicyBinding
    reviewer: str


class LearningRecordedPolicyReview(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    case_count: Annotated[int, Field(ge=0)]
    challenger_ref: str
    challenger_score_ppm: int
    champion_ref: str | None = None
    champion_score_ppm: int | None = None
    delta_ppm: int
    evaluation_set_digest: str
    grader_kind: GraderKind
    independent: bool
    measurement: MeasurementWindow | None = None
    receipt_digest: str
    receipt_kind: ReceiptKind
    recorded: Literal["policy_review"]
    review: ReviewApproval | None = None
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    subject: RevisionSubject


class LearningWriteRecordPolicyReview(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    review: PolicyReview
    write: Literal["record_policy_review"]


class AblationPart(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    part: str


class AblationArmWithoutPart(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    without_part: AblationPart


AblationArm = Literal["with", "without"] | AblationArmWithoutPart


class AblationRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    arm: AblationArm
    blind_id: str
    outcome_score_ppm: Annotated[int, Field(ge=0)]
    prompt_digest: str
    seed: Annotated[int, Field(ge=0)]
    skill_ref: str


class NoiseBand(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    band_ppm: Annotated[int, Field(ge=0)]
    identical_runs: Annotated[int, Field(ge=0)]


class AblationEffect(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    delta_ppm: int


class AblationVerdictEffect(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    effect: AblationEffect


AblationVerdict = Literal["within_noise"] | AblationVerdictEffect


class CanaryVerdict(str, Enum):
    RAMP = "ramp"
    HOLD = "hold"
    ROLLBACK = "rollback"


class CompileState(str, Enum):
    CURRENT = "current"
    STALE = "stale"


class ModelCompile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    compiled_digest: str
    model_ref: str
    skill_ref: str
    state: CompileState


class AblationRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    identical_scores_ppm: list[Annotated[int, Field(ge=0)]]
    runs: list[AblationRun]
    skill_ref: str


class LearningWriteRecordAblation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record: AblationRecord
    write: Literal["record_ablation"]


class LearningWriteRecordCanary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    canary: SkillCanary
    verdict: CanaryVerdict
    write: Literal["record_canary"]


class LearningWriteRecordModelCompile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    compile: ModelCompile
    graph: str
    model_revision: str
    write: Literal["record_model_compile"]


class LearningRecordedAblation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence: HeldOutEvidence
    noise: NoiseBand
    recorded: Literal["ablation"]
    verdict: AblationVerdict


class LearningRecordedCanary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    canary: SkillCanary | None = None
    recorded: Literal["canary"]


class LearningRecordedModelCompile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    compile: ModelCompile
    proposals: list[str]
    recorded: Literal["model_compile"]
    stale: list[ModelCompile]


LearningRecorded = Annotated[
    LearningRecordedOutcome
    | LearningRecordedFitted
    | LearningRecordedGeneration
    | LearningRecordedPointer
    | LearningRecordedRollouts
    | LearningRecordedPolicyReview
    | LearningRecordedCatalogEncoder
    | LearningRecordedSessionNote
    | LearningRecordedRun
    | LearningRecordedMonitored
    | LearningRecordedCalibration
    | LearningRecordedCycle
    | LearningRecordedRefreshed
    | LearningRecordedDistilledScores
    | LearningRecordedDrift
    | LearningRecordedDriftPolicy
    | LearningRecordedDriftRefreshed
    | LearningRecordedFeedback
    | LearningRecordedPackageRun
    | LearningRecordedAblation
    | LearningRecordedCanary
    | LearningRecordedModelCompile,
    Field(discriminator="recorded"),
]


class LearningWriteRecordOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: RetrievalOutcome
    write: Literal["record_outcome"]


class LearningWriteFitAdapter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: AdapterFitRequest
    write: Literal["fit_adapter"]


class LearningWriteEvaluateGeneration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: GenerationEvalRequest
    write: Literal["evaluate_generation"]


class LearningWriteMovePointer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    movement: PointerMovement
    pointer: PointerRef
    write: Literal["move_pointer"]


class AdapterMonitorRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    scope: AdapterScope
    window: RecordWindow


class DistilledUpload(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scorer_id: str
    scorer_revision: Annotated[int, Field(ge=0)]
    scores: BoundedVec_TeacherJudgment_65536


class FreshnessRefresh(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    acl_policy_ref: str
    budget: RefreshBudget
    logical_graph: str
    priority: Annotated[int, Field(ge=0, le=255)]
    privacy_policy_ref: str
    queries: BoundedVec_string_32
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    trigger: RefreshTrigger


class GenerationCycleRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capacity_cell: str
    evaluation: GenerationEvalRequest
    index_adapter: IndexAdapterRef | None = None
    max_batches: Annotated[int, Field(ge=0)] | None = Field(default=None)
    model_ref: ModelRef


class IndexAdapterRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    adapter_digest: str
    receipt_digest: str


class LearningWriteEvaluateDrift(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capacity_cell: str
    logical_graph: str
    priority: RefreshPriority = RefreshPriority.DOWNTIME
    write: Literal["evaluate_drift"]


class LearningWriteRegisterDriftPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    logical_graph: str
    region_budget: Annotated[int, Field(ge=0)]
    write: Literal["register_drift_policy"]


class LearningWriteRefreshDrift(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capacity_cell: str
    logical_graph: str
    plan_digest: str
    write: Literal["refresh_drift"]


class LearningWriteMonitorAdapter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: AdapterMonitorRequest
    write: Literal["monitor_adapter"]


class LearningWriteRecordFeedback(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    event: FeedbackEvent
    write: Literal["record_feedback"]


class RunHistoryEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    package_digest: Digest256
    passed: bool
    run_id: Annotated[str, Field(min_length=1)]


class LearningWritePackageRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    run: RunHistoryEntry
    write: Literal["package_run"]


class LearningWriteRefreshFreshness(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: FreshnessRefresh
    write: Literal["refresh_freshness"]


class LearningWriteRunGenerationCycle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: GenerationCycleRequest
    write: Literal["run_generation_cycle"]


class LearningWriteRunOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: RunOutcome
    write: Literal["run_outcome"]


class LearningWriteUploadDistilledScores(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    upload: DistilledUpload
    write: Literal["upload_distilled_scores"]


class RefreshBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_cost_units: Annotated[int, Field(ge=0)]
    max_requests: Annotated[int, Field(ge=0)]


class RefreshTrigger(str, Enum):
    DRIFT_SIGNAL = "drift_signal"
    STALENESS = "staleness"
    JOB_DEMAND = "job_demand"


class RunOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer_digest: str
    cited_row_ids: BoundedVec_string_256 = Field(default_factory=list)
    decision_ids: BoundedVec_string_16
    run_id: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    steps: BoundedVec_StepRecord_1024 = Field(default_factory=list)
    success: bool


class StepRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_iri: str
    capability_iri: str
    reward_q16: int
    step_idx: Annotated[int, Field(ge=0)]


class TeacherJudgment(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    document_id: str
    fidelity_hi_q16: Annotated[int, Field(ge=0)]
    fidelity_lo_q16: Annotated[int, Field(ge=0)]
    score_q16: Annotated[int, Field(ge=0)]


BoundedVec_StepRecord_1024 = Annotated[list[StepRecord], Field(max_length=1024)]


BoundedVec_TeacherJudgment_65536 = Annotated[
    list[TeacherJudgment], Field(max_length=65536)
]


LearningWrite = Annotated[
    LearningWriteRecordOutcome
    | LearningWriteFitAdapter
    | LearningWriteEvaluateGeneration
    | LearningWriteMovePointer
    | LearningWriteEvaluateDrift
    | LearningWriteRegisterDriftPolicy
    | LearningWriteRefreshDrift
    | LearningWriteMonitorAdapter
    | LearningWriteRefreshFreshness
    | LearningWriteRunGenerationCycle
    | LearningWriteRunOutcome
    | LearningWriteUploadDistilledScores
    | LearningWritePackageRun
    | LearningWriteRecordFeedback
    | LearningWriteRecordRollouts
    | LearningWriteFitCalibration
    | LearningWriteFitCatalogEncoder
    | LearningWriteRecordPolicyReview
    | LearningWriteRecordSessionNote
    | LearningWriteRecordAblation
    | LearningWriteRecordCanary
    | LearningWriteRecordModelCompile,
    Field(discriminator="write"),
]


class MethodDecisionFit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DecisionFit"]
    params: MethodDecisionFitParams


class MethodDecisionEval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DecisionEval"]
    params: MethodDecisionEvalParams


class MethodDecisionLog(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DecisionLog"]
    params: MethodDecisionLogParams


class ProjectModeApproval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approver: str
    approved_at_ms: int
    reason: str


class LandingPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch: str
    repo: str
    required_gates: list[str]


class LandingPolicyPutRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approval: ProjectModeApproval | None = None
    policy: LandingPolicy


class ProjectModeSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approval: ProjectModeApproval | None = None
    mode: ProjectMode
    project: str


class MethodLandingPolicyPutParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: LandingPolicyPutRequest


class MethodProjectModeSetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ProjectModeSet


class MethodLandingPolicyPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["LandingPolicyPut"]
    params: MethodLandingPolicyPutParams


class MethodProjectModeSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProjectModeSet"]
    params: MethodProjectModeSetParams


class MethodDecisionEvalParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: DecisionEvalOp


class MethodDecisionFitParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: DecisionFitOp


class MethodDecisionLogParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: DecisionLogOp


class NamedEvaluator(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expires_at_ms: Annotated[int, Field(ge=0)]
    principal: str | None = None
    role: str | None = None


class OptionAggregate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    by_fidelity: FidelityCounts
    option_id: str
    policy_digest: str | None = None
    pooled_rate: QuantisedValue | None = None
    question_id: str | None = None
    refused: Annotated[int, Field(ge=0)]
    successes: Annotated[int, Field(ge=0)]
    trials: Annotated[int, Field(ge=0)]


class CorrectionLabelRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    rule_id: str | None = None


class CorrectionLabel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    independent: Annotated[int, Field(ge=0)]
    mean_value_micros: Annotated[int, Field(ge=0)]
    rule_id: str
    task_class: str


class OutcomeAggregate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attribution: SlateAttribution | None = None
    min_support: Annotated[int, Field(ge=0)]
    rows: BoundedVec_OptionAggregate_1024
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    transfer: TransferEstimate | None = None
    correction_labels: Annotated[list[CorrectionLabel], Field(max_length=1024)] = Field(
        default_factory=list
    )
    skill_candidates: Annotated[list[SkillCandidateRow], Field(max_length=1024)] = (
        Field(default_factory=list)
    )


class OutcomeAggregateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attribution: SlateAttributionRequest | None = None
    corrections: CorrectionLabelRequest | None = None
    question_id: str | None = None
    tenant_id: str
    transfer: TransferRequest | None = None
    window: RecordWindow


class OutcomeEvaluation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_: EvidenceClass = Field(..., alias="class")
    evaluation_id: str
    fidelity: OutcomeFidelity
    lease_holder: str
    producer: str
    selected_agent: str
    success: bool | None = None


class OutcomeFidelity(str, Enum):
    FULL_STEP = "full_step"
    TOOL_CALLS = "tool_calls"
    FINAL_OUTPUT = "final_output"
    TRACE_INCOMPLETE = "trace_incomplete"
    OUTCOME_UNCERTAIN = "outcome_uncertain"
    CANCELLED = "cancelled"


class PointerMovementActivate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    movement: Literal["activate"]
    receipt_digest: str
    target: str


class PointerMovementRollback(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    movement: Literal["rollback"]


PointerMovement = Annotated[
    PointerMovementActivate | PointerMovementRollback,
    Field(discriminator="movement"),
]


class PointerRefAdapter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    pointer: Literal["adapter"]


class PointerRefGeneration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    logical: str
    pointer: Literal["generation"]


class PointerRefScopedAdapter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    pointer: Literal["scoped_adapter"]
    scope: AdapterScope


class PointerRefChampion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    pointer: Literal["champion"]
    subject: RevisionSubject


class PointerRefRerankCalibration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    pointer: Literal["rerank_calibration"]
    scorer_version: str


PointerRef = Annotated[
    PointerRefAdapter
    | PointerRefChampion
    | PointerRefGeneration
    | PointerRefScopedAdapter
    | PointerRefRerankCalibration,
    Field(discriminator="pointer"),
]


class PropensitySource(str, Enum):
    EXECUTED_POLICY = "executed_policy"
    HEAD_MASS = "head_mass"


class QueryAdapterBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dimensions: Annotated[int, Field(ge=0)]
    directions: BoundedVec_AdapterDirection_8
    n_training: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    space_digest: str
    training_digest: str
    revision: Annotated[int, Field(ge=0, le=4294967295)]
    parent_digest: str | None = None
    side: AdapterSide = Field(default_factory=lambda: AdapterSide.QUERY)


class RecordWindow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_ms: Annotated[int, Field(ge=0)]
    to_ms: Annotated[int, Field(ge=0)]


class SlateAttribution(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    components: BoundedVec_ComponentContribution_64
    digest: str
    evidence_class: EvidenceClass
    grand: QuantisedValue
    graph_digest: str
    method: SlateAttributionMethod
    observed_coalitions: Annotated[int, Field(ge=0)]


class SlateAttributionMethod(str, Enum):
    SHAPLEY = "shapley"
    ADDITIVE = "additive"


class SlateAttributionRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph_digest: str
    method: SlateAttributionMethod


class StoredEvaluation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evaluation: DecisionOutcomeEvaluation
    producer: str
    recorded_at_ms: Annotated[int, Field(ge=0)]


class StoredResolution(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_: EvidenceClass = Field(..., alias="class")
    producer: str
    recorded_at_ms: Annotated[int, Field(ge=0)]
    resolution: AbstentionResolution


BoundedVec_AdapterDirection_8 = Annotated[list[AdapterDirection], Field(max_length=8)]


BoundedVec_ComponentContribution_64 = Annotated[
    list[ComponentContribution],
    Field(
        max_length=64,
    ),
]


BoundedVec_GenerationEvalItem_1024 = Annotated[
    list[GenerationEvalItem],
    Field(
        max_length=1024,
    ),
]


BoundedVec_LabelledItem_4096 = Annotated[list[LabelledItem], Field(max_length=4096)]


BoundedVec_OpeEstimatorKind_8 = Annotated[list[OpeEstimatorKind], Field(max_length=8)]


BoundedVec_OptionAggregate_1024 = Annotated[
    list[OptionAggregate],
    Field(
        max_length=1024,
    ),
]


BoundedVec_PointerEvent_64 = Annotated[list[PointerEvent], Field(max_length=64)]


class AdapterScopeCapability(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capability_iri: str
    scope: Literal["capability"]


class AdapterScopeCorpus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    corpus_iri: str
    scope: Literal["corpus"]


class AdapterScopeGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope: Literal["graph"]


class AdapterSide(str, Enum):
    QUERY = "query"
    INDEX = "index"


class BackboneBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    backbone_id: str
    backbone_revision: str
    dataset_digest: str
    metric_id: str
    metric_revision: str
    skill_key: str
    task_distribution_id: str
    task_distribution_revision: str


class OutcomeSource(str, Enum):
    RETRIEVAL_OUTCOME = "retrieval_outcome"
    RUN_OUTCOME = "run_outcome"
    CAPABILITY_OUTCOME = "capability_outcome"


class PenaltyObjective(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    importance_scale: QuantisedValue
    loss_coefficient: QuantisedValue
    schema_version: Annotated[int, Field(ge=0)] = Field(default=1)


class TransferRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    declared_backbones: BoundedVec_string_16
    skill_key: str


AdapterScope = Annotated[
    AdapterScopeGraph | AdapterScopeCorpus | AdapterScopeCapability,
    Field(discriminator="scope"),
]


BoundedVec_FeatureImportance_256 = Annotated[
    list[FeatureImportance], Field(max_length=256)
]


class AdapterFitted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    adapter_digest: str
    body: QueryAdapterBody
    receipt: AdapterEvalReceipt
    receipt_digest: str


class CitationSupport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    citation_id: str
    supporting: Annotated[int, Field(ge=0)]
    total: Annotated[int, Field(ge=0)]


class ClaimSupport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    citations: list[CitationSupport]
    claim_id: str


class Insight(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_signature: str
    insight_id: str
    schema_version: Annotated[int, Field(ge=0)]
    selection_revision: Annotated[int, Field(ge=0)]
    source_run_ids: Annotated[list[str], Field(max_length=64)]
    success_count: Annotated[int, Field(ge=0)]
    text: str


class PairedVerdict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    arm_outcome_digest: str
    baseline_id: str
    baseline_outcome_digest: str
    decision_id: str
    input_snapshot_digest: str
    rung_id: str
    winner: Winner


class PrePlanVerdict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifacts_exist: bool
    evidence_refs: list[str]
    policy_digest: str
    tests_ran: bool


class ReusablePattern(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    plan: PlanBinding
    program_digest: str
    receipt: PrePlanTestReceipt
    source_run_id: str
    task_signature: str
    verdict: PrePlanVerdict


class RunCreditReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision_ids: Annotated[list[str], Field(max_length=16)]
    negative_count: Annotated[int, Field(ge=0)]
    outcome_digest: str
    positive_count: Annotated[int, Field(ge=0)]
    premises: Annotated[list[str], Field(max_length=4)]
    receipt_digest: str
    run_id: str
    success: bool | None = None
    steps: Annotated[list[StepCredit], Field(max_length=1024)] = Field(
        default_factory=list
    )


class RunRecordStored(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    key: str
    replayed: bool
    stored: StoredRun


class SkillCandidateRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    distinct_records: Annotated[int, Field(ge=0)]
    option_id: str
    premise: PremiseRef
    question_id: str
    successes: Annotated[int, Field(ge=0)]


class StoredReplay(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    principal: str
    recorded_at_ms: Annotated[int, Field(ge=0)]
    replay: ProgramReplay


class StoredRunCompiledProgram(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["compiled_program"]
    pattern: ReusablePattern | None = None
    program: CompiledProgram
    program_node: str


class StoredRunInsight(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    insight: Insight
    kind: Literal["insight"]


class StoredRunHorizonCheckpoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checkpoint: HorizonCheckpoint
    kind: Literal["horizon_checkpoint"]


class StoredRunBranchRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["branch_record"]
    record: BranchRecord


class StoredRunBranchRetrieval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["branch_retrieval"]
    receipt: BranchRetrievalReceipt


class StoredRunTraceVariant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["trace"]
    stored: StoredRunTrace


class StoredRunPairedVerdict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["paired_verdict"]
    verdict: PairedVerdict


class StoredRunProgramReplay(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["program_replay"]
    replay: StoredReplay


StoredRun = Annotated[
    StoredRunCompiledProgram
    | StoredRunInsight
    | StoredRunHorizonCheckpoint
    | StoredRunBranchRecord
    | StoredRunBranchRetrieval
    | StoredRunTraceVariant
    | StoredRunPairedVerdict
    | StoredRunProgramReplay,
    Field(discriminator="kind"),
]


class StoredRunTrace(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    principal: str
    trace: RunTraceRecord


class Winner(str, Enum):
    ARM = "arm"
    BASELINE = "baseline"
    TIE = "tie"


class DelegationAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admitted: bool
    reason: str
    quality_value: Annotated[int, Field(ge=0, le=4294967295)]
    quality_evidence_digest: Digest256
    knobs: list[str] = Field(default_factory=list)
    evidence_class: EvidenceClass = EvidenceClass.CLAIM


class StoredDelegation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope: str
    window: DelegationQualityWindow
    threshold: QualityThreshold | None = None
    admission: DelegationAdmission


class DelegationQualityOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    stored: StoredDelegation
    artifact_digest: Digest256
    replaced: bool


class SourceCount(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source: OutcomeSource
    count: Annotated[int, Field(ge=0)]


class TransferEstimate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    schema_version: Annotated[int, Field(ge=0, le=65535)]
    skill_key: str
    per_backbone: Annotated[list[BackboneRate], Field(max_length=16)]
    robust_rate: QuantisedValue
    min_backbone_id: str
    evidence_class: EvidenceClass
    premises: Annotated[list[PremisePremiseRef], Field(max_length=8)] = Field(
        default_factory=list
    )


class BackboneRate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    backbone_id: str
    backbone_revision: str
    trials: Annotated[int, Field(ge=0)]
    successes: Annotated[int, Field(ge=0)]
    rate: QuantisedValue


class PremisePremiseRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    subject: str
    fact: str
    class_: PremiseClass = Field(..., alias="class")
    provenance: PremiseProvenance
    trust_tier: TrustTier | None = None


class RetrievalRankingRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    schema_version: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str
    idempotency_key: str
    corpus: PinnedSet
    labels: LabelSet
    queries: QuerySet
    k: Annotated[int, Field(ge=0, le=4294967295)]
    evaluator_revision: Annotated[int, Field(ge=0, le=4294967295)]
    algorithms: list[AlgorithmRun]


class GroundedAnswerRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    schema_version: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str
    idempotency_key: str
    corpus: PinnedSet
    queries: PinnedSet
    answers: PinnedSet
    claims: PinnedSet
    citations: PinnedSet
    labels: PinnedSet
    scope: GroundedScope
    evaluator_revision: Annotated[int, Field(ge=0, le=4294967295)]
    policy: DecisionPolicyRef
    expected: list[ExpectedTopicSet]
    support: list[TopicSupport]
    claim_ids: list[str]
    predictions: list[GroundedClaimPrediction]
    votes: list[ClaimVotes]
    scorer: GroundedScorerRecord


class LabelSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    pinned: PinnedSet
    pairs: list[LabelPair]


class QuerySet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    pinned: PinnedSet
    query_ids: list[str]


class AlgorithmRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm_id: str
    version: str
    settings_digest: str
    corpus_digest: str
    input_digest: str
    rankings: list[QueryRanking]


class ExpectedTopicSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query_id: str
    topic_ids: list[str]


class TopicSupport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query_id: str
    topic_id: str
    claims: list[ClaimSupport]


class GroundedClaimPrediction(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str
    answer_digest: str
    input_digest: str
    scorer_id: str
    scorer_revision: Annotated[int, Field(ge=0, le=4294967295)]
    scorer_artifact_digest: str
    p_ppm: Annotated[int, Field(ge=0, le=4294967295)]


class ClaimVotes(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str
    annotators: list[str]
    unsupported_votes: Annotated[int, Field(ge=0, le=4294967295)]
    supported_votes: Annotated[int, Field(ge=0, le=4294967295)]


class GroundedScorerRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scorer_id: str
    scorer_revision: Annotated[int, Field(ge=0, le=4294967295)]
    scorer_artifact_digest: str
    inputs_read: list[str]


class LabelPair(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query_id: str
    doc_id: str


class QueryRanking(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query_id: str
    ranked_ids: list[str]


class ProgramPhrasing(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    text: str
