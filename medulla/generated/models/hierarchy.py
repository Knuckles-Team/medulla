# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: hierarchy.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import Digest256
from .shared_op import Plan


class MethodRetrievalRound(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RetrievalRound"]
    params: MethodRetrievalRoundParams


class ActivationBenchmark(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    baseline: BenchmarkResult
    candidate: BenchmarkResult
    digest: str


class BenchmarkResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    mean_selected: float
    ndcg_at_10: float


class BudgetUsage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cost_used: Annotated[int, Field(ge=0)]
    inference_calls_used: Annotated[int, Field(ge=0)]
    tokens_used: Annotated[int, Field(ge=0)]


class CalibrationTable(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rows: BoundedVec_RoundCalibration_256 = Field(default_factory=list)


class CallerLimits(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cost_limit: Annotated[int, Field(ge=0)] | None = Field(default=None)
    inference_limit: Annotated[int, Field(ge=0)] | None = Field(default=None)
    round_limit: Annotated[int, Field(ge=0)] | None = Field(default=None)
    token_limit: Annotated[int, Field(ge=0)] | None = Field(default=None)


class DocumentRelevance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    document_id: str
    relevance: float


class FallbackPolicy(str, Enum):
    LENIENT = "lenient"
    STRICT = "strict"


class FeedbackLimits(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_inference_calls: Annotated[int, Field(ge=0)]
    max_queries: Annotated[int, Field(ge=0)]
    max_rounds: Annotated[int, Field(ge=0)]
    max_terms: Annotated[int, Field(ge=0)]
    max_tokens: Annotated[int, Field(ge=0)]


class FeedbackTier(str, Enum):
    REINFORCE = "reinforce"
    MISSING = "missing"
    SUPPRESS = "suppress"


class HierarchyParentLink(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    child_id: str
    parent_id: str


class HierarchyPart(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    policy: HierarchyRetrievalPolicy
    query: str = Field(default="")
    section: SectionRequest | None = None


class HierarchyRetrievalKind(str, Enum):
    COMMUNITY = "community"
    DOCUMENT_SECTION = "document_section"


class HierarchyRetrievalPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    beam_width: Annotated[int, Field(ge=0)]
    community_ids: list[str]
    entity_ids: list[str]
    hierarchy_revision: str
    kind: HierarchyRetrievalKind
    max_depth: Annotated[int, Field(ge=0)]
    max_entity_candidates: Annotated[int, Field(ge=0)]
    max_reranker_calls: Annotated[int, Field(ge=0)]
    max_tokens: Annotated[int, Field(ge=0)]
    max_total_cost_micros: Annotated[int, Field(ge=0)]
    max_visited_communities: Annotated[int, Field(ge=0)]
    parent_links: list[HierarchyParentLink]
    score_provenance: list[HierarchyScoreProvenance]
    section_nodes: list[HierarchySectionNode]
    stage: HierarchyStage
    summary_ids: list[str]


class HierarchyScoreProvenance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    basis: str
    scorer: str
    scorer_revision: str


class HierarchySectionNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    document_id: str
    document_revision: str
    granularity: SectionGranularity
    id: str
    ordered_children: list[str]
    parent_id: str | None = None
    source_span: SectionSourceSpan
    summary: str


class HierarchyStage(str, Enum):
    COMMUNITY = "community"
    DOCUMENT_SECTION = "document_section"


class MethodRetrievalRoundParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: RoundRequest


class PerspectiveQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    perspective: str
    text: str


class RetrievalCritique(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model_revision: str
    proposed_reformulation: str | None = None
    text: str


class RetrievalFeedback(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    corpus_revision: str
    critique: RetrievalCritique | None = None
    documents: list[DocumentRelevance]
    limits: FeedbackLimits
    model_revision: str
    original_query: str
    perspectives: list[PerspectiveQuery]
    round: Annotated[int, Field(ge=0)]
    terms: list[TermFeedback]


class RoundAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer_digest: str
    confidence: float
    round: Annotated[int, Field(ge=0)]


class RoundCalibration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    baseline_confidence: float
    margin_threshold: float
    round: Annotated[int, Field(ge=0)]


class RoundFeedback(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feedback: RetrievalFeedback
    prior_terms: BoundedVec_TermFeedback_256 = Field(default_factory=list)
    strategy: StrategyReuse | None = None


class RoundRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_budget_tokens: Annotated[int, Field(ge=0)] | None = None
    corpus_revision: str
    feedback: RoundFeedback | None = None
    hierarchy: HierarchyPart | None = None
    model_revision: str
    plan: Plan
    selection: SelectionPart | None = None
    state: StatePart | None = None
    stop: StopRequest | None = None
    sufficiency: SufficiencyPart | None = None
    arbitration: ArbitrationPart | None = None


class ScoreNormalizationIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["identity"]


class ScoreNormalizationMinMax(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    constant_value: float
    kind: Literal["min_max"]


class SectionGranularity(str, Enum):
    DOCUMENT = "document"
    SECTION = "section"
    SOURCE_SPAN = "source_span"


class SectionRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    document_revision: str
    granularity: SectionGranularity
    root_id: str


class SectionSourceSpan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end: Annotated[int, Field(ge=0)]
    start: Annotated[int, Field(ge=0)]


class SelectionModeDualScore(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    mode: Literal["dual_score"]


class SelectionModeJointSparse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    embedding_revision: str
    lambda_: float | None = Field(default=None, alias="lambda")
    max_iters: Annotated[int, Field(ge=0)] | None = None
    mode: Literal["joint_sparse"]
    query_vector: list[float] | None = None
    tolerance: float | None = None


class SelectionPart(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    benchmark: ActivationBenchmark | None = None
    mode: SelectionMode | None = None
    policy: SelectionPolicy
    query: str


class SelectionPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    activation_benchmark_digest: str | None = None
    corpus_revision: str
    cross_encoder_model_revision: str
    embedding_model_revision: str
    embedding_threshold: float
    fusion_threshold: float
    fusion_weight: float
    max_chunks: Annotated[int, Field(ge=0)]
    normalization: ScoreNormalization
    policy_revision: str
    relevance_threshold: float


class StatePart(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query: str


class StopRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calibration: CalibrationTable
    history: BoundedVec_RoundAnswer_16
    limits: CallerLimits | None = None
    prior_quality: float | None = Field(default=None)
    prior_row_ids: BoundedVec_string_4096
    usage: BudgetUsage


class SufficiencyPart(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fallback: FallbackPolicy
    fallback_mode: str
    k: Annotated[int, Field(ge=0)]
    round: Annotated[int, Field(ge=0)]
    round_limit: Annotated[int, Field(ge=0)] | None = Field(default=None)


class TermFeedback(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_document_ids: list[str]
    term: str
    tier: FeedbackTier
    weight: float


BoundedVec_RoundAnswer_16 = Annotated[list[RoundAnswer], Field(max_length=16)]


BoundedVec_RoundCalibration_256 = Annotated[
    list[RoundCalibration], Field(max_length=256)
]


BoundedVec_TermFeedback_256 = Annotated[list[TermFeedback], Field(max_length=256)]


BoundedVec_string_4096 = Annotated[list[str], Field(max_length=4096)]


ScoreNormalization = Annotated[
    ScoreNormalizationIdentity | ScoreNormalizationMinMax,
    Field(discriminator="kind"),
]


SelectionMode = Annotated[
    SelectionModeDualScore | SelectionModeJointSparse,
    Field(discriminator="mode"),
]


class StrategyReuse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    strategy: QueryStrategy
    target_retriever_id: str
    target_retriever_version: str
    target_policy_revision: str
    receipt: TransferReceipt | None = None


class ArbitrationPart(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    prior: Candidate
    retrieved: Candidate
    query_digest: str


class QueryStrategy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    strategy_id: str
    digest: Digest256
    retriever_id: str
    retriever_version: str
    corpus_revision: str
    model_revision: str
    policy_revision: str
    evaluation_set_digest: Digest256


class TransferReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    target_retriever_id: str
    target_retriever_version: str
    strategy_id: str
    strategy_digest: Digest256
    evaluation_set_digest: Digest256
    metric_id: str
    measured: float
    threshold: float
    passed: bool
    corpus_revision: str
    model_revision: str
    policy_revision: str


class Candidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer: str
    confidence: float
    grounding: AnswerGrounding
    claims: list[RetrievalArbitrationClaim] = Field(default_factory=list)
    support_state: SupportState = Field(default_factory=lambda: SupportState.UNKNOWN)


class AnswerGrounding(str, Enum):
    PARAMETRIC = "parametric"
    RETRIEVED = "retrieved"


class RetrievalArbitrationClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    text: str
    citation: RetrievalArbitrationCitation | None = None


class SupportState(str, Enum):
    SUPPORTED = "supported"
    UNSUPPORTED = "unsupported"
    UNKNOWN = "unknown"


class RetrievalArbitrationCitation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    document_id: str
    start_byte: Annotated[int, Field(ge=0)]
    end_byte: Annotated[int, Field(ge=0)]
    expected_digest: str
