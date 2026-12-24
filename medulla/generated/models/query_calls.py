# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: query calls.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field, StringConstraints

from .._shared import DecisionPolicyRef, DecisionPolicyRefDefault, Digest256, _EgOctets
from ..managed_index import EdgeSearchRequest
from .shared_base_1 import (
    ConnectorPackSourceApprovalResult,
    EmbeddingSpaceRef,
    ForeignReadExecutionRef,
    IndexlessBudget,
    LatencyClass,
    ProofReceipt,
)
from .shared_bounded import ContextPackageBudget, StatisticalDecisionRecord
from .shared_op import Plan, SourceReliability


class AifEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edgeID: str
    fromID: str
    toID: str


class AifNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    nodeID: str
    text: str
    type: str


class ArgumentMap(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges: list[AifEdge]
    nodes: list[AifNode]


class CalibrationWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_count: Annotated[int, Field(ge=0)]
    interval: CalibrationWireInterval
    level: float


class CausalCounterfactualResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    values: list[CausalCounterfactualResultValuesItem]


CausalVerdictKind = Literal["consistent", "inconsistent"]


class VariableFit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    limit: float
    nrmse: float


class CausalVerdict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    per_variable: list[VariableFit]
    verdict: CausalVerdictKind
    worst: str | None = None


class CausalEstimateResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    estimates: list[CausalEstimateResultEstimatesItem]


class CausalEstimateWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    interval: CausalEstimateWireInterval
    level: float
    mean: float
    variance: float


class CausalQueryModeWire(str, Enum):
    INTERVENE = "Intervene"
    OBSERVE = "Observe"


class ChangedBeliefWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    believed_after: bool
    believed_before: bool
    confidence_after: float
    confidence_before: float
    evidence_added: list[str]
    evidence_removed: list[str]
    id: str
    reason: str


class ContextView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    budget_max: Annotated[int, Field(ge=0)]
    budget_used: Annotated[int, Field(ge=0)]
    edges: list[ContextViewEdgesItem]
    nodes: list[str]


class CypherMode(str, Enum):
    READ = "read"
    WRITE = "write"


class DecisionBatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    inputs_digest: str
    records: BoundedVec_StatisticalDecisionRecord_256
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class JustifyClaimResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str
    proof: Proof | None = None
    receipt: ProofReceipt


class Proof(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    generation: str
    premises: list[str]
    rule_digests: list[str]


class ExplainNodeWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    estimated_cost_cpu: float
    estimated_cost_io: float
    estimated_rows_in: float
    estimated_rows_out: float
    estimated_selectivity: float
    id: Annotated[int, Field(ge=0)]
    inputs: list[Annotated[int, Field(ge=0)]]
    op: str


class ExplainPlanResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after: list[ExplainNodeWire]
    applied_rules: list[str]
    before: list[ExplainNodeWire]
    plan_digest: Digest256 | None = None


class ExplainPolicyResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    policy_denied_ids: list[str]
    visible_ids: list[str]


class ForeignColumnComparison(str, Enum):
    EQ = "Eq"
    NE = "Ne"
    LT = "Lt"
    LE = "Le"
    GT = "Gt"
    GE = "Ge"


class ForeignColumnPredicate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    column: str
    comparison: ForeignColumnComparison
    value: Any


class ForeignColumnRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    columns: dict[str, Any]
    id: str
    score: float | None = None


class ForeignReadAbortRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    execution: ForeignReadExecutionRef
    reason: str
    sequence: Annotated[int, Field(ge=0)]


class ForeignReadAbortResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    execution: ForeignReadExecutionRef
    reason: str
    sequence: Annotated[int, Field(ge=0)]


class ForeignReadChunkRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    execution: ForeignReadExecutionRef
    rows: list[ForeignReadRow]
    sequence: Annotated[int, Field(ge=0)]
    source_identity: ForeignReadSourceIdentity


class ForeignReadChunkResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    accepted_rows: Annotated[int, Field(ge=0)]
    execution: ForeignReadExecutionRef
    next_sequence: Annotated[int, Field(ge=0)]
    sequence: Annotated[int, Field(ge=0)]
    total_bytes: Annotated[int, Field(ge=0)]
    total_rows: Annotated[int, Field(ge=0)]


class ForeignReadCompleteRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    execution: ForeignReadExecutionRef
    sequence: Annotated[int, Field(ge=0)]


class ForeignReadCompleteResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    execution: ForeignReadExecutionRef
    sequence: Annotated[int, Field(ge=0)]
    total_bytes: Annotated[int, Field(ge=0)]
    total_rows: Annotated[int, Field(ge=0)]


class ForeignReadLimits(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    chunk_bytes: Annotated[int, Field(ge=0)]
    chunk_rows: Annotated[int, Field(ge=0)]
    deadline_ms: Annotated[int, Field(ge=0)]
    max_bytes: Annotated[int, Field(ge=0)]
    max_rows: Annotated[int, Field(ge=0)]


class ForeignReadSubmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    input_digests: list[str] = Field(default_factory=list)
    parameters: dict[str, str] = Field(default_factory=dict)
    preset_id: str
    producer_revision: str
    snapshot_id: str


class ForeignReadSubmissionEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    generation: Annotated[int, Field(ge=0)]
    producer_revision: str
    snapshot_id: str
    source_id: str
    submission_id: str


class ForeignReadOpenRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approval: ConnectorPackSourceApprovalResult
    limits: ForeignReadLimits
    plan_digest: Digest256
    query_digest: Digest256
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    source_name: str
    submission: ForeignReadSubmission | None = None


class ForeignReadOpenResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    execution: ForeignReadExecutionRef
    expires_at_ms: Annotated[int, Field(ge=0)]
    next_sequence: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    source_identity: ForeignReadSourceIdentity
    submission: ForeignReadSubmissionEvidence | None = None


class ForeignReadRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    columns: dict[str, Any] | None = None
    id: str
    provenance: list[str] = Field(default_factory=list)
    score: float | None = None


class ForeignReadSourceIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    schema_digest: Digest256
    snapshot_ref: Digest256
    source_ref: str
    source_revision: Annotated[int, Field(ge=0)]


class SourceQueryApprovalValidity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approval_id: str
    checked_at_ms: Annotated[int, Field(ge=0)]
    lease_revision: Annotated[int, Field(ge=0)]
    query_digest: str
    query_id: str
    valid_until_ms: Annotated[int, Field(ge=0)]


class MaterializationStatusResult(BaseModel):
    model_config = ConfigDict(
        extra="forbid", frozen=True, defer_build=True, populate_by_name=True
    )

    source_graph_version: Annotated[int, Field(ge=0)]
    # MEDULLA-CONTRACT-R063: the Rust field is `outcome`; the wire key stays `status`.
    outcome: str | None = Field(default=None, alias="status")


class MethodArgumentMapEvaluateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    map_id: str
    node_budget: int | None = None
    semantics: str


class MethodArgumentMapGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    map_id: str


class MethodArgumentMapPutParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    map: ArgumentMap
    map_id: str


class MethodRetrievalFeedbackRecordParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    document_ref: str
    kind: FeedbackKind
    stamp: FeedbackStamp | None = None
    weight: float


class MethodGetContextView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetContextView"]
    params: MethodGetContextViewParams


class MethodGetChangeEnvelope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetChangeEnvelope"]
    params: MethodGetChangeEnvelopeParams


class MethodGetContentVersion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetContentVersion"]
    params: MethodGetContentVersionParams


class MethodGetChangeCursor(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetChangeCursor"]
    params: MethodGetChangeCursorParams


class MethodSql(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Sql"]
    params: MethodSqlParams


class MethodCypherQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CypherQuery"]
    params: MethodCypherQueryParams


class MethodGraphQl(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GraphQl"]
    params: MethodGraphQlParams


class MethodExplainPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ExplainPlan"]
    params: MethodExplainPlanParams


class MethodExplainProvenance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ExplainProvenance"]
    params: MethodExplainProvenanceParams


class MethodExplainProvenanceByIds(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ExplainProvenanceByIds"]
    params: MethodExplainProvenanceByIdsParams


class MethodExplainPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ExplainPolicy"]
    params: MethodExplainPolicyParams


class MethodEpistemicStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["EpistemicStatus"]
    params: MethodEpistemicStatusParams


class MethodWhatChanged(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["WhatChanged"]
    params: MethodWhatChangedParams


class MethodRecomputeMaterialization(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RecomputeMaterialization"]
    params: MethodRecomputeMaterializationParams


class MethodMaterializationStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MaterializationStatus"]
    params: MethodMaterializationStatusParams


class MethodResolveConflict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ResolveConflict"]
    params: MethodResolveConflictParams


class MethodExplainEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ExplainEvidence"]
    params: MethodExplainEvidenceParams


class MethodCausalEstimate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CausalEstimate"]
    params: MethodCausalEstimateParams


class MethodCausalCounterfactual(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CausalCounterfactual"]
    params: MethodCausalCounterfactualParams


class MethodRankByProvenance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RankByProvenance"]
    params: MethodRankByProvenanceParams


class MethodNlQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["NlQuery"]
    params: MethodNlQueryParams


class MethodNlQueryCorrect(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["NlQueryCorrect"]
    params: MethodNlQueryCorrectParams


class MethodNlQueryExplain(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["NlQueryExplain"]
    params: MethodNlQueryExplainParams


class MethodNlQueryPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["NlQueryPlan"]
    params: MethodNlQueryPlanParams


class MethodQueryForeignColumns(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["QueryForeignColumns"]
    params: MethodQueryForeignColumnsParams


class MethodForeignReadOpen(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ForeignReadOpen"]
    params: MethodForeignReadOpenParams


class MethodForeignReadChunk(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ForeignReadChunk"]
    params: MethodForeignReadChunkParams


class MethodForeignReadComplete(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ForeignReadComplete"]
    params: MethodForeignReadCompleteParams


class MethodForeignReadAbort(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ForeignReadAbort"]
    params: MethodForeignReadAbortParams


class MethodTxnUnifiedQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TxnUnifiedQuery"]
    params: MethodTxnUnifiedQueryParams


class MethodEdgeSearch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["EdgeSearch"]
    params: MethodEdgeSearchParams


class MethodSelectWebPages(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SelectWebPages"]
    params: MethodSelectWebPagesParams


class MethodLiveArtifactGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["LiveArtifactGet"]
    params: MethodLiveArtifactGetParams


class MethodLiveArtifactRefresh(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["LiveArtifactRefresh"]
    params: MethodLiveArtifactRefreshParams


class MethodStoredQueryCall(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StoredQueryCall"]
    params: MethodStoredQueryCallParams


class MethodStoredQueryGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StoredQueryGet"]
    params: MethodStoredQueryGetParams


class MethodStoredQueryList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StoredQueryList"]
    params: MethodStoredQueryListParams


class MethodStoredQueryRetire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StoredQueryRetire"]
    params: MethodStoredQueryRetireParams


class MethodApproveEntityLink(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ApproveEntityLink"]
    params: MethodApproveEntityLinkParams


class MethodContextCompile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ContextCompile"]
    params: MethodContextCompileParams


class MethodCorpusRetrieve(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CorpusRetrieve"]
    params: MethodCorpusRetrieveParams


class MethodIndexlessRetrieve(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IndexlessRetrieve"]
    params: MethodIndexlessRetrieveParams


class MethodEncodeDocument(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["EncodeDocument"]
    params: MethodEncodeDocumentParams


class MethodEncodedDocumentSearch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["EncodedDocumentSearch"]
    params: MethodEncodedDocumentSearchParams


class MethodArgumentMapPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ArgumentMapPut"]
    params: MethodArgumentMapPutParams


class MethodRetrievalFeedbackRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RetrievalFeedbackRecord"]
    params: MethodRetrievalFeedbackRecordParams


class MethodArgumentMapGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ArgumentMapGet"]
    params: MethodArgumentMapGetParams


class MethodArgumentMapEvaluate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ArgumentMapEvaluate"]
    params: MethodArgumentMapEvaluateParams


class MethodProjectionRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProjectionRead"]
    params: MethodProjectionReadParams


class MethodBookmarkSemanticSearch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BookmarkSemanticSearch"]
    params: MethodBookmarkSemanticSearchParams


class MethodCodeExplanationRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CodeExplanationRead"]
    params: MethodCodeExplanationReadParams


class MethodCodeExplanationNotes(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CodeExplanationNotes"]
    params: MethodCodeExplanationNotesParams


class MethodDesignSkillSequenceRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DesignSkillSequenceRead"]
    params: MethodDesignSkillSequenceReadParams


class MethodDesignArtifactRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DesignArtifactRead"]
    params: MethodDesignArtifactReadParams


class MethodBookmarkRelations(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BookmarkRelations"]
    params: MethodBookmarkRelationsParams


class MethodCrossSourceQuestion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CrossSourceQuestion"]
    params: MethodCrossSourceQuestionParams


class MethodSupplyChainImpact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SupplyChainImpact"]
    params: MethodSupplyChainImpactParams


class MethodCatalogUsage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CatalogUsage"]
    params: MethodCatalogUsageParams


class MethodSchemaContext(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SchemaContext"]
    params: MethodSchemaContextParams


class MethodSourceCoverage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SourceCoverage"]
    params: MethodSourceCoverageParams


class MethodCodeNavigation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CodeNavigation"]
    params: MethodCodeNavigationParams


class CodeQuestion(str, Enum):
    how = "how"
    usage = "usage"
    impact = "impact"


class TopologyAnalytic(str, Enum):
    spectral = "spectral"
    mincut = "mincut"
    analogy = "analogy"
    synergy = "synergy"
    hyperedge_score = "hyperedge_score"


class SpecQuestion(str, Enum):
    """The closed `SpecQuestion` set, snake_case on the wire (R014.6)."""

    unreachable_requirements = "unreachable_requirements"
    uncovered_code_items = "uncovered_code_items"
    tasks_blocked_by_contract = "tasks_blocked_by_contract"
    principles_at_risk = "principles_at_risk"
    changes_advancing_goal = "changes_advancing_goal"
    next_unblocked_task = "next_unblocked_task"
    unbound_requirements = "unbound_requirements"
    deployment_of_requirement = "deployment_of_requirement"
    open_defects_in_release = "open_defects_in_release"
    changesets_between_deployments = "changesets_between_deployments"
    open_tasks_of_bundle = "open_tasks_of_bundle"
    task_context = "task_context"
    plan_section = "plan_section"
    contract = "contract"
    seam_routing = "seam_routing"
    plan_to_goal_phase = "plan_to_goal_phase"
    plan_unknowns = "plan_unknowns"
    research_tools = "research_tools"


class CodeContextRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    anchor: str
    depth: int | None = None
    limit: int | None = None
    question: CodeQuestion


class DiagnoseRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    symptom: str


class CodeHealthSweepRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entry_points: list[str]
    repo: str
    step_budget: int | None = None


class ReadTreeRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch: str
    depth: int = 0
    prefix: str = ""
    repo: str
    rev: str


class MethodCodeContextParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CodeContextRequest


class MethodCodeHealthSweepParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CodeHealthSweepRequest


class MethodDiagnoseParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DiagnoseRequest


class MethodIcvViolationsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    limit: int


class MethodMineTopologyParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    analytic: TopologyAnalytic
    candidates: list[list[str]] = Field(default_factory=list)
    k: int = 8
    label: str | None = None
    relationship: str | None = None
    seed: int = 0


class MethodProcessConformanceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    process_model_id: str
    traces: list[list[str]] = Field(default_factory=list)


class MethodReadTreeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ReadTreeRequest


class MethodRetrievalContextSearchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: RetrievalContextSearchRequest


class MethodSpecQuestionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    question: SpecQuestion
    subject: str | None = None


class MethodCausalVerify(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CausalVerify"]
    params: MethodCausalVerifyParams


class MethodCodeContext(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CodeContext"]
    params: MethodCodeContextParams


class MethodCodeHealthSweep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CodeHealthSweep"]
    params: MethodCodeHealthSweepParams


class MethodDiagnose(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Diagnose"]
    params: MethodDiagnoseParams


class MethodIcvViolations(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IcvViolations"]
    params: MethodIcvViolationsParams


class MethodMineTopology(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineTopology"]
    params: MethodMineTopologyParams


class MethodProcessConformance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProcessConformance"]
    params: MethodProcessConformanceParams


class MethodReadTree(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ReadTree"]
    params: MethodReadTreeParams


class MethodRetrievalContextSearch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RetrievalContextSearch"]
    params: MethodRetrievalContextSearchParams


class MethodSpecQuestion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SpecQuestion"]
    params: MethodSpecQuestionParams


class MethodCausalCounterfactualParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actual: dict[str, float]
    do_values: dict[str, float]
    variables: list[StructuralEquationWire]


class MethodCausalVerifyParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    observations: list[dict[str, float]]
    variables: list[StructuralEquationWire]


class MethodCausalEstimateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    do_values: dict[str, float]
    mode: CausalQueryModeWire
    variables: list[StructuralEquationWire]


class MethodCypherQueryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    mode: CypherMode
    query: str
    view: str | None = None


class MethodEdgeSearchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: EdgeSearchRequest


class MethodEpistemicStatusParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class MethodExplainEvidenceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class MethodExplainPlanParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    plan: Plan


class MethodExplainPolicyParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    plan: Plan


class MethodExplainProvenanceByIdsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ids: list[str]


class MethodExplainProvenanceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    plan: Plan


class MethodForeignReadAbortParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ForeignReadAbortRequest


class MethodForeignReadChunkParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ForeignReadChunkRequest


class MethodForeignReadCompleteParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ForeignReadCompleteRequest


class MethodForeignReadOpenParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ForeignReadOpenRequest


class MethodGetChangeCursorParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    partition: str | None = None
    source: str
    tenant: str


class MethodGetChangeEnvelopeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    envelope_id: str
    tenant: str


class MethodGetContentVersionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    object_id: str
    tenant: str


class MethodGetContextViewParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    max_tokens: Annotated[int, Field(ge=0)]


class MethodGraphQlParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query: str
    variables: Any | None = None


class MethodMaterializationStatusParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str


class MethodNlQueryCorrectParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approved_uql: str
    graph: str | None = None
    rejected_uql: str
    text: str


class MethodNlQueryExplainParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str | None = None
    history: list[NlTurn] | None = None
    text: str


class MethodNlQueryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dialect: Literal["auto", "uql", "sql", "sparql", "cypher"] | None = None
    graph: str | None = None
    history: list[NlTurn] | None = None
    max_steps: int | None = Field(default=None, ge=0, le=4294967295)
    text: str


class MethodNlQueryPlanParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str | None = None
    history: list[NlTurn] | None = None
    text: str


class MethodQueryForeignColumnsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    columns: list[str] = Field(default_factory=list)
    name: str
    predicates: list[ForeignColumnPredicate] = Field(default_factory=list)


class MethodRankByProvenanceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidates: list[RetrievalCandidateWire]
    weights: RankWeightsWire | None = None


class MethodRecomputeMaterializationParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    derived_id: str
    expected_source_graph_version: Annotated[int, Field(ge=0)]


class MethodResolveConflictParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_ids: list[str]
    semantics: str | None = None


class MethodSelectWebPagesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: SelectWebPagesRequest


class MethodSqlParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    params_msgpack: _EgOctets = Field(default_factory=bytes)
    query: str


class MethodTxnUnifiedQueryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    latency_class: LatencyClass | None = None
    plan: Plan
    txn_id: str


class MethodWhatChangedParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    tx_from: Annotated[int, Field(ge=0)]
    tx_to: Annotated[int, Field(ge=0)]


class CertifiedTermUse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    lineage: list[str]
    term: str
    version: str


class NlCorrection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approved_uql: str
    certified_at_ms: int = Field(ge=0, le=18446744073709551615)
    certifier: str
    question: str
    rejected_uql: str


class NlPlanStepResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dialect: str
    outcome: str
    query_text: str


class NlQueryExplainResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    certified_terms: list[CertifiedTermUse] | None = None
    context_digest: Digest256
    planner_id: str
    planner_revision: str
    rows: list[NlQueryExplainResultRowsItem]
    steps: list[NlPlanStepResult]
    uql: str
    rewritten_question: str | None = None


class NlQueryPlanResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    plan_digest: Digest256
    query_digest: Digest256
    uql: str
    rewritten_question: str | None = None


class ExtensionResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    complete: bool
    extensions: list[list[str]]
    map_digest: str
    nodes_used: Annotated[int, Field(ge=0)]
    semantics: str


class RankByProvenanceResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ranked: list[RankedResultWire]


class RankWeightsWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_quality: float
    similarity: float


class RankedResultWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_quality: float
    id: str
    score: float
    similarity: float
    source_reliability: SourceReliability


class RecomputeMaterializationResult(BaseModel):
    model_config = ConfigDict(
        extra="forbid", frozen=True, defer_build=True, populate_by_name=True
    )

    depends_on: list[str]
    fence_epoch: Annotated[int, Field(ge=0)]
    generating_activity: str | None = None
    id: str
    projection_pending: bool
    source_graph_version: Annotated[int, Field(ge=0)]
    # MEDULLA-CONTRACT-R063: the Rust field is `outcome`; the wire key stays `status`.
    outcome: str = Field(alias="status")


class ResolveConflictResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    defeated: list[str]
    extension_sets: list[list[str]]
    semantics: str
    surviving: list[str]
    undecided: list[str]


class RetrievalCandidateWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calibration: CalibrationWire | None = None
    freshness: float
    id: str
    similarity: float
    source_id: str


class SelectWebPagesAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    considered: Annotated[int, Field(ge=0)]
    decision_id: str
    max_fetches: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]
    query_digest: str
    selected: list[SelectedPage]
    skipped: list[SkippedPage]


class SelectWebPagesRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidates: list[WebCandidate]
    freshness_window_s: Annotated[int, Field(ge=0)] | None = None
    max_fetches: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)] | None = None
    query: str


class SelectedPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    canonical_url: str
    engines: list[str]
    freshness_micros: Annotated[int, Field(ge=0)]
    order: Annotated[int, Field(ge=0)]
    rank_micros: Annotated[int, Field(ge=0)]
    reasons: list[str]
    refresh: bool
    relevance_micros: Annotated[int, Field(ge=0)]
    score_micros: Annotated[int, Field(ge=0)]
    title: str
    url: str


class SkipReason(str, Enum):
    DUPLICATE_URL = "duplicate_url"
    DUPLICATE_DIGEST = "duplicate_digest"
    HELD_FRESH = "held_fresh"
    INVALID_URL = "invalid_url"
    OVER_BUDGET = "over_budget"


class SkippedPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    canonical_url: str
    detail: str
    reason: SkipReason
    url: str


class StaleMaterializationsResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ids: list[str]
    source_graph_version: Annotated[int, Field(ge=0)]


class StructuralEquationWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bias: float
    id: str
    noise_var: float
    parents: list[StructuralEquationWireParentsItem]


class WebCandidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content_digest: str | None = None
    engine: str | None = None
    published_at_ms: Annotated[int, Field(ge=0)] | None = None
    rank: Annotated[int, Field(ge=0)]
    snippet: str | None = None
    title: str | None = None
    url: str


class WhatChangedResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed: list[ChangedBeliefWire]


BoundedVec_StatisticalDecisionRecord_256 = Annotated[
    list[StatisticalDecisionRecord],
    Field(
        max_length=256,
    ),
]


CalibrationWireInterval = Annotated[
    tuple[float, float],
    Field(
        min_length=2,
        max_length=2,
    ),
]


CausalCounterfactualResultValuesItem = Annotated[
    tuple[str, float],
    Field(
        min_length=2,
        max_length=2,
    ),
]


CausalEstimateResultEstimatesItem = Annotated[
    tuple[str, CausalEstimateWire],
    Field(
        min_length=2,
        max_length=2,
    ),
]


CausalEstimateWireInterval = Annotated[
    tuple[float, float],
    Field(
        min_length=2,
        max_length=2,
    ),
]


ContextViewEdgesItem = Annotated[
    tuple[str, str, _EgOctets],
    Field(
        min_length=3,
        max_length=3,
    ),
]


NlQueryExplainResultRowsItemItem1 = float | None


NlQueryExplainResultRowsItem = Annotated[
    tuple[str, NlQueryExplainResultRowsItemItem1],
    Field(
        min_length=2,
        max_length=2,
    ),
]


NlQueryResultValueItemItem1 = float | None


NlQueryResultValueItem = Annotated[
    tuple[str, NlQueryResultValueItemItem1],
    Field(
        min_length=2,
        max_length=2,
    ),
]


NlQueryResult = list[NlQueryResultValueItem]


QueryForeignColumnsResult = list[ForeignColumnRow]


StructuralEquationWireParentsItem = Annotated[
    tuple[str, float],
    Field(
        min_length=2,
        max_length=2,
    ),
]


class MethodLiveArtifactGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str


class MethodLiveArtifactRefreshParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_version: Annotated[int, Field(ge=0)]
    id: str


# An open validated name, `<application>` or `<application>/<entity>`
# (MEDULLA-UNIFIED-DATA-PLANE-R030.1): the wire form is the plain string; the Rust
# newtype enforces the same rule.
AttachedApplication = Annotated[
    str,
    StringConstraints(
        pattern=r"^[a-z][a-z0-9_-]{0,63}(/[A-Za-z0-9_~-][A-Za-z0-9._~-]{0,63})?$",
        min_length=1,
        max_length=129,
    ),
]


class ContextMode(str, Enum):
    HYBRID = "hybrid"
    LEXICAL = "lexical"
    SEMANTIC = "semantic"


class ContextBundleRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_ref: str | None = None
    as_of: Annotated[int, Field(ge=0)] | None = None
    budget: ContextPackageBudget
    mode: ContextMode = Field(default=ContextMode.HYBRID)
    query_embedding: list[float] = Field(default_factory=list)
    query_text: str
    tokenizer_id: str
    tokenizer_version: str
    top_n: Annotated[int, Field(ge=0)] = Field(default=256)


class CorpusMode(str, Enum):
    GREP = "grep"
    ENTITY = "entity"
    SESSION = "session"
    LINEAGE = "lineage"


class CorpusRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer_ref: str | None = None
    entity: str | None = None
    label: str | None = None
    limit: Annotated[int, Field(ge=0)] = Field(default=50)
    mode: CorpusMode
    passage_limit: Annotated[int, Field(ge=0)] = Field(default=10)
    pattern: str | None = None
    session_id: str | None = None


class DocumentAggregation(str, Enum):
    MEAN_CHUNKS = "mean_chunks"


class DocumentEncodingPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    aggregation: DocumentAggregation
    chunk_size: Annotated[int, Field(ge=0)]
    model_revision: str
    overlap: Annotated[int, Field(ge=0)]
    policy_revision: Annotated[int, Field(ge=0, le=65535)]
    position_mode: DocumentPositionMode
    space: EmbeddingSpaceRef
    tokenizer: str


class DocumentPositionMode(str, Enum):
    LOCAL_RESET = "local_reset"
    ABSOLUTE_OFFSET = "absolute_offset"


class EncodedSearchRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    k: Annotated[int, Field(ge=0)]
    policy_digest: str
    query_embedding: list[float]


class EntityRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    application: AttachedApplication
    entity_id: str


class FeedbackKind(str, Enum):
    UPVOTE = "upvote"
    DOWNVOTE = "downvote"
    CITED = "cited"
    IGNORED = "ignored"


class FeedbackStamp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at: int
    idempotency_key: str
    principal: str
    tenant: str


class SchemaContextIntent(str, Enum):
    DEFINITION = "definition"
    JOINS = "joins"
    ONTOLOGY = "ontology"
    OWNER = "owner"
    IMPACT = "impact"


class MethodApproveEntityLinkParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    left: EntityRef
    right: EntityRef


class ProjectionCompare(str, Enum):
    EQ = "eq"
    NE = "ne"
    LT = "lt"
    LE = "le"
    GT = "gt"
    GE = "ge"


class ProjectionPredicate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    column: str
    op: ProjectionCompare
    value: Any


class ProjectionReadRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    tenant: str
    actor: str
    graph: str
    mapping_id: str
    mapping_revision: int
    table: str
    columns: list[str] = Field(default_factory=list)
    predicates: list[ProjectionPredicate] = Field(default_factory=list)
    query_digest: str = ""


class MethodProjectionReadParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ProjectionReadRequest


class BookmarkQueryLimitPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_hits: int
    max_relationships: int
    max_response_bytes: int


class BookmarkSemanticSearchRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query_embedding: list[float] = Field(default_factory=list)
    query_text: str | None = None
    source_ids: list[str]
    limit_policy: BookmarkQueryLimitPolicy
    cursor: str | None = None


class BookmarkRelationsRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_ids: list[str]
    limit_policy: BookmarkQueryLimitPolicy
    cursor: str | None = None


class CodeExplanationKey(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query_digest: str
    repository_revision: str


class CodeExplanationNotesRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query_digest: str
    after_sequence: Annotated[int, Field(ge=0)] = 0
    limit: Annotated[int, Field(ge=0)] | None = None


class DesignSkillSequenceReadRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    executor_id: str


class DesignArtifactReadRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_ref: str


class MethodCodeExplanationReadParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CodeExplanationKey


class MethodCodeExplanationNotesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CodeExplanationNotesRequest


class MethodDesignSkillSequenceReadParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DesignSkillSequenceReadRequest


class MethodDesignArtifactReadParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DesignArtifactReadRequest


class MethodBookmarkSemanticSearchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: BookmarkSemanticSearchRequest


class MethodBookmarkRelationsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: BookmarkRelationsRequest


class MethodCatalogUsageParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    asset: str
    top_n: Annotated[int, Field(ge=0)] | None = Field(default=None)


class MethodSchemaContextParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    intent: SchemaContextIntent
    object: str
    schema_: str = Field(..., alias="schema")
    source_id: str


class MethodContextCompileParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ContextBundleRequest


class MethodCorpusRetrieveParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CorpusRequest


class IndexlessOpRawRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["raw_read"]
    document_id: str


class IndexlessOpCorpusScan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["corpus_scan"]
    limit: Annotated[int, Field(ge=0)]


class IndexlessOpVerifySpan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["verify_span"]
    document_id: str
    end_byte: Annotated[int, Field(ge=0)]
    expected_digest: str
    start_byte: Annotated[int, Field(ge=0)]


IndexlessOp = Annotated[
    IndexlessOpRawRead | IndexlessOpCorpusScan | IndexlessOpVerifySpan,
    Field(discriminator="op"),
]


class IndexlessRequest(BaseModel):
    """MEDULLA-DECISION-ENGINE-R144.3: one indexless retrieval request."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    budget: IndexlessBudget | None = None
    graph: str
    ops: Annotated[list[IndexlessOp], Field(max_length=64)]
    policy: DecisionPolicyRef = Field(
        default_factory=lambda: DecisionPolicyRefDefault(policy="default")
    )
    tenant_id: str


class MethodIndexlessRetrieveParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: IndexlessRequest


class MethodCrossSourceQuestionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    question: str


class MethodSupplyChainImpactParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    contracts: list[str] = Field(default_factory=list)
    roots: list[str]


class MethodEncodeDocumentParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    document_id: str
    policy: DocumentEncodingPolicy | None = None
    text: str | None = None
    token_ids: list[Annotated[int, Field(ge=0)]] = Field(default_factory=list)


class MethodEncodedDocumentSearchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: EncodedSearchRequest


class MethodCodeNavigationParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: dict[str, Any]


class MethodSourceCoverageParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    classes: list[str]
    facets: list[SourceCoverageFacet] = Field(default_factory=list)
    hop_budget: Annotated[int, Field(ge=0)] | None = Field(default=None)
    needs_current_state: bool = Field(default=False)


class MethodStoredQueryCallParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    args: dict[str, Any]
    name: str
    version: Annotated[int, Field(ge=0)] | None = None


class MethodStoredQueryGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    version: Annotated[int, Field(ge=0)] | None = None


class MethodStoredQueryListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    author: str | None = None
    cursor: str | None = None
    include_retired: bool = False
    limit: Annotated[int, Field(ge=0)] | None = None


class MethodStoredQueryRetireParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    reason: StoredQueryRetireReason


class RetrievalFeedbackEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at: int
    document_ref: str
    idempotency_key: str
    kind: FeedbackKind
    principal: str
    tenant: str
    weight: float


class SourceCoverageFacet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_: str = Field(..., alias="class")
    property: str


class StoredQueryRetireReason(str, Enum):
    SUPERSEDED = "superseded"
    DEPRECATED = "deprecated"
    INCORRECT = "incorrect"
    UNSAFE = "unsafe"


class NlTurn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer_summary: str | None = None
    question: str


class RetrievalContextSearchRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    schema_version: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str
    graph: str
    query: str
    ngram_n: Annotated[int, Field(ge=0, le=4294967295)]
    max_spans: Annotated[int, Field(ge=0, le=4294967295)]
    cursor: str | None = None
    policy: DecisionPolicyRef = Field(
        default_factory=lambda: DecisionPolicyRefDefault(policy="default")
    )
