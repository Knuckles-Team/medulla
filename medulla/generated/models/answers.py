# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: answers.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import (
    AbstainReason,
    AgentGraphShape,
    AgentLibraryLifecycle,
    AssemblyRequest,
    ComponentDependency,
    Digest256,
    TopologyFacts,
    _EgOctets,
)
from ..agent_component import AgentComponentOp
from ..concept_lineage import ConceptLineageOp
from ..connector_pack import ConnectorPackOp
from ..decision import AgentRuntimeContract, TemplateInstanceRef
from ..decision_commit import DecisionCommitRequest
from ..fleet_catalog import FleetCatalogOp
from ..graph_schema import GraphSchemaOp
from ..index_repository import IndexRepositoryScope
from ..managed_index import EdgeIndexOp
from ..policy_evolution import PolicyEvolutionOp, RevisionSubject
from ..server_registry import RegisteredServerListRequest
from ..solve import SolveRequest
from ..source_ingestion import SourceIngestionRequest
from ..write_back import WriteBackOp
from .shared_base_1 import (
    AgentLibraryKind,
    CodeRelation,
    FeedbackEvent,
    FlagKind,
    FlagState,
    FreshResult,
    FrictionState,
    GapStatus,
    GitObjectFormat,
    Grant,
    JudgeCalibration,
    KnowledgeKind,
    LifecycleRecordKind,
    ModelRef,
    ObserverKind,
    ObserverRef,
    OutboxPositionView,
    PathOp,
    PointerEvent,
    RevisionStage,
    RiskTier,
    Role,
    SemanticQueueClass,
    SkillCanary,
    TrendFlip,
)
from .shared_base_2 import Direction, SemanticDigest
from .shared_bounded import (
    AggregationOp,
    FanoutOutcome,
    LocalCertificationAttestation,
    NlTarget,
    PackOrigin,
)
from .shared_bounded_vec import RetrievalOutcome
from .shared_indicator import DataStatus, SignalCheckpoint, Timeframe
from .shared_mutation import MutationOutboxLease
from .shared_semantic import SemanticBinding
from .shared_semantic_stage import SemanticStageIntent


class ActionKind(str, Enum):
    TOOL_CALL = "tool_call"
    APPROVAL = "approval"
    FILING = "filing"
    MONEY_MOVEMENT = "money_movement"
    PUBLISH = "publish"


class FactUseItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content_digest: str
    node_id: str
    revision: Annotated[int, Field(ge=0)]


class RuleUseItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    rule_id: str
    version: Annotated[int, Field(ge=0)]


class ActionRecordItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action_kind: ActionKind
    actor: str
    approved_by: str | None = None
    caused_by: str | None = None
    idempotency_key: str
    no_inputs: str | None = None
    outcome: str | None = None
    used_facts: Annotated[list[FactUseItem], Field(max_length=64)] = []
    used_rules: Annotated[list[RuleUseItem], Field(max_length=16)] = []


class AdfResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    crit_10pct: float
    crit_1pct: float
    crit_5pct: float
    n_obs: Annotated[int, Field(ge=0)]
    p_value_approx: float
    stationary_10pct: bool
    stationary_1pct: bool
    stationary_5pct: bool
    statistic: float
    used_lag: Annotated[int, Field(ge=0)]


class AgentGraphCommittedResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str
    committed_version: Annotated[int, Field(ge=0)]
    graph: AgentGraphEntry
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class AgentGraphEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_scope: str
    composed_work_ceiling: Annotated[int, Field(ge=0)]
    created_at_ms: Annotated[int, Field(ge=0)]
    definition_digest: str
    entry_revision: Annotated[int, Field(ge=0)]
    graph_id: str
    lifecycle: AgentLibraryLifecycle
    policy_digest: str
    purpose_id: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    shape: AgentGraphShape
    shape_digest: str
    synthesis_evidence: ComponentDependency | None = None
    tenant_id: str
    topology: TopologyFacts | None = None
    updated_at_ms: Annotated[int, Field(ge=0)]
    version: str


class AgentLibraryEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_scope: str
    agent_id: str
    created_at_ms: Annotated[int, Field(ge=0)]
    definition_digest: str
    entry_revision: Annotated[int, Field(ge=0)]
    instantiated_from: TemplateInstanceRef | None = None
    lifecycle: AgentLibraryLifecycle
    model_identity: str
    model_profile: ComponentDependency
    ontologies: list[ComponentDependency]
    package_id: str
    policy_digest: str
    purpose_id: str
    role: str
    role_digest: str
    runtime: AgentRuntimeContract | None = None
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    skills: list[ComponentDependency]
    source_revision: str
    source_revision_digest: str
    system_prompt: ComponentDependency
    tenant_id: str
    tools: list[ComponentDependency]
    updated_at_ms: Annotated[int, Field(ge=0)]
    version: str


class AgentLibraryListEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    kind: AgentLibraryKind = AgentLibraryKind.AGENT
    definition_digest: str
    entry_revision: Annotated[int, Field(ge=0)]
    lifecycle: AgentLibraryLifecycle


class AgentLibraryPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: list[AgentLibraryListEntry]
    next_cursor: str | None = None


class AgentLibraryWriteResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str
    committed_version: Annotated[int, Field(ge=0)]
    entry: AgentLibraryEntry
    replayed: bool


class AsrTranscriptSegment(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    avg_logprob: float | None = None
    end: float
    no_speech_prob: float | None = None
    start: float
    text: str


class AsrTranscription(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    language: str
    segments: list[AsrTranscriptSegment]
    text: str
    timing_available: bool


class ObserverDraft(BaseModel):
    model_config = ConfigDict(
        extra="forbid", frozen=True, defer_build=True, populate_by_name=True
    )

    attrs: dict[str, str] = Field(default_factory=dict)
    kind: ObserverKind
    refusal: str | None = None
    # MEDULLA-CONTRACT-R063: the Rust field is `outcome`; the wire key stays `state`.
    outcome: str | None = Field(default=None, alias="state")
    subject: str | None = None


class BayesFusion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    posterior_up: float
    seeded: Annotated[int, Field(ge=0)]
    sources: list[FusionSource]


class BindingLever(str, Enum):
    CRIMINAL = "criminal"
    CIVIL = "civil"
    ENFORCEMENT = "enforcement"
    NONE = "none"


class BlobReference(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blob_id: str
    digest: str
    digest_algorithm: str
    length: Annotated[int, Field(ge=0)]
    media_type: str
    operation: MaterialOperation


class ChangeEnvelopeConflict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    envelope_id: str | None = None
    error: str


class CodeMapEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    kind: str
    name: str
    path: str
    line: Annotated[int, Field(ge=0)]
    end_line: Annotated[int, Field(ge=0)]


class CodeMapEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source: str
    target: str
    relation: CodeRelation


class CodeMapIncomplete(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source: str
    relation: CodeRelation
    name: str


class CodeMapResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    map_generation: Annotated[int, Field(ge=0)]
    inventory_digest: str
    query_digest: str
    auth_scope_digest: str
    entries: list[CodeMapEntry]
    edges: list[CodeMapEdge]
    incomplete: list[CodeMapIncomplete]
    next_cursor: str | None = None


class OverlapCandidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cluster_id: str
    row_ids: list[str]
    shared_terms: list[str]
    repositories: list[str]


class ShapeViolation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    row_id: str
    code: str


class SpecIntelligenceReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    overlaps: list[OverlapCandidate]
    violations: list[ShapeViolation]
    rows: Annotated[int, Field(ge=0)]


class ClassifyPrediction(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    classes: list[int]
    model_id: str
    n_rows: Annotated[int, Field(ge=0)]
    rows: list[PipelineClassifiedRow]
    written_back: Annotated[int, Field(ge=0)]


class ConnectorPackBindingResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str
    bound_at_ms: Annotated[int, Field(ge=0)]
    bound_by: str
    committed_version: Annotated[int, Field(ge=0)]
    connector: str
    importer: str | None = None
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str


class CvSplit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    test: list[Annotated[int, Field(ge=0)]]
    train: list[Annotated[int, Field(ge=0)]]


class SkillEvalCaseAdded(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    case_id: str
    node_id: str
    skill_ref: str


class SkillEvalCalibrated(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admitted: bool
    calibration: JudgeCalibration
    skill_ref: str


class HeldItemCritiqueRecorded(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content_digest: str
    critique_ref: str
    item_ref: str
    verdict: str


class CertificationReadAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attestation: LocalCertificationAttestation | None = None


class DecisionLogCommitted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record_digest: str
    record_id: str
    replayed: bool
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class DecisionLogCompacted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    compacted: Annotated[int, Field(ge=0)]
    expired: Annotated[int, Field(ge=0)] | None = None
    more: bool
    retired: Annotated[int, Field(ge=0)]


class RuleLifecycle(str, Enum):
    PROPOSED = "proposed"
    ACTIVE = "active"
    SUPERSEDED = "superseded"
    REVOKED = "revoked"


class RuleVersion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approver: str | None = None
    approver_second: str | None = None
    predecessor: Annotated[int, Field(ge=0)] | None = None
    rule_id: str
    scope: str
    source_output_digest: str
    state: RuleLifecycle
    version: Annotated[int, Field(ge=0)]


class HarnessAdoptionStored(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    adopted_harness_ref: str
    contrast_ref: str
    lesson_ref: str
    replayed: bool


class LifecycleRecordStored(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record_id: str
    record_kind: LifecycleRecordKind
    recorded_ms: Annotated[int, Field(ge=0)]
    replayed: bool
    schema_version: Annotated[int, Field(ge=0)]


class WhyNotVerdict(str, Enum):
    selected = "selected"
    eliminated = "eliminated"
    infeasible = "infeasible"
    worse = "worse"
    unresolved = "unresolved"


class WhyNotReason(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    detail: str
    kind: str


class DecisionWhyNot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    budget_exhausted: bool
    budget_used_ms: Annotated[int, Field(ge=0)]
    option_id: str
    reasons: list[WhyNotReason]
    record_id: str
    verdict: WhyNotVerdict


class DecisionLogVerificationVerified(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record_digest: str
    verification: Literal["verified"]


class DecisionLogVerificationInputsRetired(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blob_sha256: str
    record_digest: str
    verification: Literal["inputs_retired"]


DecisionLogVerification = Annotated[
    DecisionLogVerificationVerified | DecisionLogVerificationInputsRetired,
    Field(discriminator="verification"),
]


class DieboldMariano(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    a_better: bool
    p_value: float
    statistic: float


class EstimatorPrediction(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model_id: str
    n_rows: Annotated[int, Field(ge=0)]
    rows: list[PipelineValueRow]
    written_back: Annotated[int, Field(ge=0)]


class EvidenceRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content_digest: str
    evidence_id: str
    locus_msgpack: _EgOctets
    modality: str
    object_id: str
    operation: MaterialOperation


class FeatureRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature_id: str
    kind: str
    model_version: str
    object_id: str
    operation: MaterialOperation
    value_msgpack: _EgOctets


class OrderSide(str, Enum):
    BUY = "Buy"


class ProposedAction(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    amount_minor_units: int
    side: OrderSide
    strategy_version: Annotated[int, Field(ge=0)]


class FlipRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record_id: str
    kind: FlipRecordKind
    flip: TrendFlip
    revises: str | None = None
    recorded_at: int


class FusionSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    accuracy: float
    name: str
    seeded: bool
    weight: float


class GroupReshardResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_group: Annotated[int, Field(ge=0)]
    graph: str
    nodes_transferred: Annotated[int, Field(ge=0)]
    to_group: Annotated[int, Field(ge=0)]


class InsiderAnalysis(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    equilibrium: InsiderEquilibrium
    policy: PenaltyPolicy
    schedule: list[InsiderScheduleSample]


class InsiderEquilibrium(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    baseline_intensity: float
    binding_lever: BindingLever
    detection_prob: float
    expected_penalty: float
    expected_profit: float
    intensity: float
    kyle_lambda: float
    net_value: float
    suppressed: bool


class InsiderScheduleSample(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    detection_prob: float
    enforcement: float
    intensity: float
    remaining: float
    t: float


class KalmanState(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    states: list[float]
    variances: list[float]


class ChampionPointer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    parent_ref: str | None = None
    canary: SkillCanary | None = None
    promoted_by_decision: str
    revision_ref: str
    subject: RevisionSubject


class StoredFreshRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    canonical_url: str
    logical_graph: str
    result: FreshResult
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    supersedes: str | None = None


class DistilledScorerManifest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    persisted_at_ms: Annotated[int, Field(ge=0)]
    score_count: Annotated[int, Field(ge=0)]
    score_digest: Digest256
    scorer_id: str
    scorer_revision: Annotated[int, Field(ge=0)]


class DriftPolicyNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    logical_graph: str
    region_budget: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class ShardGenerationNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    generation: Annotated[int, Field(ge=0)]
    logical_graph: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    shard_id: Annotated[int, Field(ge=0)]


class StoredFeedback(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    event: FeedbackEvent
    premises: list[str]
    producer: str
    recorded_at_ms: Annotated[int, Field(ge=0)]


class SessionNoteStored(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    note_id: str
    record_digest: str
    run_receipt_digest: str
    stored: bool


class JudgeInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blind_id: str
    output_digest: str
    prompt_digest: str


class LineageRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    lineage_id: str
    object_id: str
    operation: MaterialOperation
    parent_content_digests: list[str]
    source_artifact_digest: str
    transform_name: str
    transform_version: str


class MaterialClass(str, Enum):
    ATTESTED = "attested"
    REPOSITORY_SNAPSHOT = "repository_snapshot"


class MaterialOperation(str, Enum):
    UPSERT = "upsert"
    DELETE = "delete"


class MethodGetNodes(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetNodes"]


class MethodAgentComponent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AgentComponent"]
    params: MethodAgentComponentParams


class MethodNodeCount(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["NodeCount"]


class MethodNodeCountBySource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["NodeCountBySource"]


class MethodNodeIds(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["NodeIds"]


class MethodGetEdges(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetEdges"]


class MethodClearGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ClearGraph"]


class MethodEdgeCount(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["EdgeCount"]


class MethodTopologicalSort(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TopologicalSort"]


class MethodFindCycle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FindCycle"]


class MethodDegreeCentralityAll(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DegreeCentralityAll"]


class MethodBetweennessCentrality(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BetweennessCentrality"]


class MethodConnectedComponents(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ConnectedComponents"]


class MethodStronglyConnectedComponents(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StronglyConnectedComponents"]


class MethodMinimumSpanningTree(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MinimumSpanningTree"]


class MethodGraphColoring(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GraphColoring"]


class MethodMetrics(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Metrics"]


class MethodToMsgpack(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ToMsgpack"]


class MethodGetLedger(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetLedger"]


class MethodClearLedger(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ClearLedger"]


class MethodAuditVerify(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AuditVerify"]


class MethodFork(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Fork"]


class MethodListGraphs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ListGraphs"]


class MethodCatalogList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CatalogList"]


class MethodClusterMembers(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ClusterMembers"]


class MethodListRegisteredServers(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ListRegisteredServers"]
    params: MethodListRegisteredServersParams


class MethodFleetCatalog(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FleetCatalog"]
    params: MethodFleetCatalogParams


class MethodListChannels(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ListChannels"]


class MethodPing(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Ping"]


class MethodHealth(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Health"]


class MethodShutdown(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Shutdown"]


class MethodIndexRepository(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IndexRepository"]
    params: MethodIndexRepositoryParams


class MethodStaleMaterializations(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StaleMaterializations"]


class MethodTsListSeries(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TsListSeries"]


class MethodBlobGc(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BlobGc"]


class MethodGetRdf(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetRdf"]


class MethodDropNamedGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DropNamedGraph"]


class MethodOwlReason(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["OwlReason"]
    params: MethodOwlReasonParams


class MethodAgentAssemble(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AgentAssemble"]
    params: MethodAgentAssembleParams


class MethodDecisionCommit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DecisionCommit"]
    params: MethodDecisionCommitParams


class MethodSolve(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Solve"]
    params: MethodSolveParams


class MethodConnectorPack(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ConnectorPack"]
    params: MethodConnectorPackParams


class MethodSourceIngest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SourceIngest"]
    params: MethodSourceIngestParams


class MethodSourceIngestStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SourceIngestStatus"]
    params: MethodSourceIngestStatusParams


class MethodWriteBack(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["WriteBack"]
    params: MethodWriteBackParams


class MethodGraphSchema(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GraphSchema"]
    params: MethodGraphSchemaParams


class MethodGraphSchemaList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GraphSchemaList"]


class MethodEdgeIndex(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["EdgeIndex"]
    params: MethodEdgeIndexParams


class MethodPolicyEvolution(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PolicyEvolution"]
    params: MethodPolicyEvolutionParams


class FinanceRecordKind(str, Enum):
    ACCOUNT = "Account"
    ACTIVITY = "Activity"
    LOT = "Lot"
    POSITION = "Position"
    PORTFOLIO_GROUP = "PortfolioGroup"
    STRATEGY_SPEC = "StrategySpec"
    STRATEGY_RUN = "StrategyRun"
    LEVERAGE_TERMS = "LeverageTerms"
    DEBATE_ROUND = "DebateRound"
    TRADE_JOURNAL_ENTRY = "TradeJournalEntry"
    SENTIMENT_FUSION = "SentimentFusion"
    GEOPOLITICAL_RISK = "GeopoliticalRisk"
    STRATEGY_CARD = "StrategyCard"
    REGIME_MODEL = "RegimeModel"
    TRADING_POLICY = "TradingPolicy"


class FinanceRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record_id: str
    tenant: str
    fields: dict[str, str]


class MethodFinanceRecordPutParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: FinanceRecordKind
    schema_version: str
    record: FinanceRecord
    expected_head: int | None = Field(default=None, ge=0)


class MethodFinanceRecordGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: FinanceRecordKind
    record_id: str


class MethodFinanceRecordGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceRecordGet"]
    params: MethodFinanceRecordGetParams


class MethodFinanceRecordPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceRecordPut"]
    params: MethodFinanceRecordPutParams


class MethodUsageLiveLimits(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["UsageLiveLimits"]


class MethodConceptLineage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ConceptLineage"]
    params: MethodConceptLineageParams


class MethodOpenGraphSnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["OpenGraphSnapshot"]


class MethodGraphLiveLimits(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GraphLiveLimits"]


class MethodEngineCapabilities(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["EngineCapabilities"]


class MethodGetSchedulerConfig(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetSchedulerConfig"]


class MethodIngestWorkerStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IngestWorkerStatus"]


class MethodAgentAssembleParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: AssemblyRequest


class MethodAgentComponentParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: AgentComponentOp


class MethodConnectorPackParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: ConnectorPackOp


class MethodDecisionCommitParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DecisionCommitRequest


class MethodEdgeIndexParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: EdgeIndexOp


class MethodFleetCatalogParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: FleetCatalogOp


class MethodGraphSchemaParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: GraphSchemaOp


class MethodIndexRepositoryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    files_msgpack: _EgOctets
    scope: IndexRepositoryScope | None = None


class MethodListRegisteredServersParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: RegisteredServerListRequest


class MethodOwlReasonParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_base: str | None = None
    min_confidence: float
    ontology: str | None = None
    target_class: str | None = None


class MethodPolicyEvolutionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: PolicyEvolutionOp


class MethodSolveParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: SolveRequest


class MethodSourceIngestParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    full: bool = False
    request: SourceIngestionRequest


class MethodSourceIngestStatusParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    stream: str


class MethodWriteBackParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: WriteBackOp


class OutboxPulled(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    leases: list[MutationOutboxLease]
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class OutboxAcked(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str
    consumer: str
    ordinal: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class MutationOutboxStatusView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    head: OutboxHeadView | None = None
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    standing: OutboxConsumerStanding


class MutationStateDescriptor(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: str
    digest: str
    source_graph_version: Annotated[int, Field(ge=0)]
    target_graph_version: Annotated[int, Field(ge=0)]


class MutationSurface(str, Enum):
    GRAPH = "graph"
    TRANSACTION = "transaction"
    QUERY = "query"
    RDF = "rdf"
    LIFECYCLE = "lifecycle"
    JOB = "job"
    BROKER = "broker"
    OTHER = "other"


class OuParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    half_life: float
    mu: float
    sigma: float
    sigma_eq: float
    theta: float


class OuThresholds(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entry_long: float
    entry_short: float
    exit: float
    expected_return_per_unit_time: float
    z: float


class OutboxConsumerStanding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capacity: Annotated[int, Field(ge=0)]
    consumer: str
    dead_lettered: Annotated[int, Field(ge=0)]
    delivered: Annotated[int, Field(ge=0)]
    index_complete: bool
    inflight: Annotated[int, Field(ge=0)]
    inflight_is_lower_bound: bool
    lag_rows: Annotated[int, Field(ge=0)]
    lag_versions: Annotated[int, Field(ge=0)]
    live: bool
    oldest_pending_age_ms: Annotated[int, Field(ge=0)]
    pending: Annotated[int, Field(ge=0)]
    pending_is_lower_bound: bool
    saturated: bool
    topic: str | None = None


class OutboxDeadLetterPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    consumer: str
    items: BoundedVec_OutboxDeadLetterView_256
    next_after: OutboxPositionView | None = None
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class OutboxDeadLetterView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)]
    event_schema: str
    payload_digest: str
    position: OutboxPositionView
    topic: str


class OutboxHeadView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    age_ms: Annotated[int, Field(ge=0)]
    attempt: Annotated[int, Field(ge=0)]
    leased: bool
    position: OutboxPositionView


class PackBodyReconcileReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    next_run_after_ms: Annotated[int, Field(ge=0)]
    orphaned: Annotated[int, Field(ge=0)]
    released: Annotated[int, Field(ge=0)]
    scanned: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str


class PackRetiredPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: BoundedVec_ComponentDependency_1024
    position: Annotated[int, Field(ge=0, le=4294967295)]
    previous_page_digest: Digest256


class PackRetireResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str
    committed_version: Annotated[int, Field(ge=0)]
    connector: str
    retired_pages: list[PackRetiredPage]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str


class PenaltyPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    civil_only_min_intensity: float
    criminal_intensity_floor: float | None = None
    d_intensity_d_civil: float
    d_intensity_d_criminal: float
    enforcement_gated: bool
    verdict: PenaltyVerdict


class PenaltyVerdict(str, Enum):
    ENFORCEMENT_GATED = "enforcement_gated"
    CRIMINAL_SUPPRESSES = "criminal_suppresses"
    CRIMINAL_IS_THE_LEVER = "criminal_is_the_lever"


class PipelineClassifiedRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    label: int
    proba: list[float]


class PipelineValueRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    value: float


class PlacementEpoch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    epoch: Annotated[int, Field(ge=0)]


class PlacementMoveResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    epoch: Annotated[int, Field(ge=0)]
    graphs: list[GroupReshardResult]
    range: PlacementMoveResultRange
    target: Annotated[int, Field(ge=0)]
    tenant: str


class PolicyRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    classification: str
    legal_hold: bool | None = None
    object_id: str
    operation: MaterialOperation
    policy_id: str
    policy_version: str
    retention_policy: str | None = None
    subject_set_digest: str
    tenant: str


class PreferredExtensions(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    complete: bool
    extensions: list[list[str]]
    node_budget: Annotated[int, Field(ge=0)]
    nodes_explored: Annotated[int, Field(ge=0)]


class PrivacyAttestation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    policy_version: str
    sanitized_payload_digest: str
    sanitizer_version: str


class QuantumExpectationResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    backend_id: str
    circuit_hash: str
    exact: bool
    expectation_value: float
    fidelity_hint: float | None = None
    formalism: str | None = None
    noise_model_id: str | None = None
    observable_qubits: list[Annotated[int, Field(ge=0)]]
    operation: QuantumOperationKind
    peak_memory_bytes: Annotated[int, Field(ge=0)]
    planner: QuantumPlannerReport
    proposal: bool
    seed: Annotated[int, Field(ge=0)] | None = None
    shots: Annotated[int, Field(ge=0)] | None = None
    stderr: float
    wall_time_ms: Annotated[int, Field(ge=0)]


class QuantumOperationKind(str, Enum):
    RANK = "rank"
    OPTIMIZE_QAOA = "optimize_qaoa"
    EXPECTATION = "expectation"


class QuantumPlannerAuditEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    note: str
    rule: str


class QuantumPlannerReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    audit_trail: list[QuantumPlannerAuditEntry]
    backend_override_requested: str | None = None
    chosen_backend: str
    chosen_family: str | None = None
    rule: str


class QuantumQaoaResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    backend_id: str
    circuit_hash: str
    cut_value: float
    exact: bool
    fidelity_hint: float | None = None
    formalism: str | None = None
    noise_model_id: str | None = None
    operation: QuantumOperationKind
    p_layers: Annotated[int, Field(ge=0)]
    partition: dict[str, Annotated[int, Field(ge=0, le=255)]]
    peak_memory_bytes: Annotated[int, Field(ge=0)]
    planner: QuantumPlannerReport
    proposal: bool
    seed: Annotated[int, Field(ge=0)] | None = None
    shots: Annotated[int, Field(ge=0)] | None = None
    variational_optimizer: str
    wall_time_ms: Annotated[int, Field(ge=0)]


class QuantumRankResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    backend_id: str
    circuit_hash: str
    exact: bool
    fidelity_hint: float | None = None
    formalism: str | None = None
    noise_model_id: str | None = None
    operation: QuantumOperationKind
    peak_memory_bytes: Annotated[int, Field(ge=0)]
    planner: QuantumPlannerReport
    proposal: bool
    ranked_candidates: list[QuantumRankedCandidate]
    seed: Annotated[int, Field(ge=0)] | None = None
    shots: Annotated[int, Field(ge=0)] | None = None
    wall_time_ms: Annotated[int, Field(ge=0)]


class QuantumRankedCandidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    probability: float
    rank: Annotated[int, Field(ge=0)]
    weight: float


class RbacGrantRemoval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    removed: bool


class RbacPolicyListing(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    grants: list[Grant]
    roles: list[Role]


class HydrationRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    plan_digest: Digest256
    readback_receipt_digest: Digest256
    run_output_digest: Digest256
    workflow_id: str
    workflow_revision: Annotated[int, Field(ge=0)]
    write_receipt_digest: Digest256


class RegimeResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    initial_probs: list[float]
    log_likelihood: float
    means: list[float]
    n_iterations: Annotated[int, Field(ge=0)]
    states: list[Annotated[int, Field(ge=0)]]
    stds: list[float]
    transition_matrix: list[list[float]]


class RevisionRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    author: str = ""
    created_ms: Annotated[int, Field(ge=0)]
    digest: str
    evaluation_receipt_id: str | None = None
    id: str
    stage: RevisionStage
    subject_kind: str
    subject_ref: str


class RevisionReviewReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    receipt_ref: str
    revision_id: str
    stage: RevisionStage


class RiskFinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    detector: ShortcutDetector
    nodes: list[str]
    value: float


class RiskReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    findings: list[RiskFinding]


class RiskThresholds(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    co_coverage: float
    exposed_constant: float
    prior_knowledge: float
    single_clue: float


class ScanCounts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bearish: Annotated[int, Field(ge=0)]
    bullish: Annotated[int, Field(ge=0)]
    stale: Annotated[int, Field(ge=0)]
    total: Annotated[int, Field(ge=0)]
    unavailable: Annotated[int, Field(ge=0)]
    warming: Annotated[int, Field(ge=0)]


class ScanPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    counts: ScanCounts
    rows: list[ScanRow]
    superseded: Annotated[int, Field(ge=0)]


class ScanRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    change_since_flip_bps: int | None = None
    data_status: DataStatus
    direction: Direction | None = None
    flip_reference_price: int | None = None
    key_digest: str
    last_close: int | None = None
    last_flip_at: int | None = None
    listing_id: str
    timeframe: Timeframe


class SearchTaskRejection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: str
    detector: ShortcutDetector
    report: RiskReport
    thresholds: RiskThresholds


class SemanticBindingPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: list[SemanticBinding]
    next_cursor: str | None = None


class SemanticMutationReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str
    mutation_digest: SemanticDigest
    replayed: bool
    source_version: Annotated[int, Field(ge=0)]
    target_version: Annotated[int, Field(ge=0)]


class SemanticOutboxStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    consecutive_claims: Annotated[int, Field(ge=0)]
    standing: OutboxConsumerStanding
    total_claims: Annotated[int, Field(ge=0)]


class SemanticSqlSourcePageAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    complete: bool
    next_cursor: _EgOctets | None = None
    receipts: list[SemanticMutationReceipt]


class SemanticSqlSourceReconciliationAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    complete: bool
    page_count: Annotated[int, Field(ge=0)]
    receipts: list[SemanticMutationReceipt]
    rows_seen: Annotated[int, Field(ge=0)]
    source_bytes_seen: Annotated[int, Field(ge=0)]
    source_revision: str
    wakeup_consumed: bool


class SemanticStageLeaseEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    intent: SemanticStageIntent
    lease: MutationOutboxLease
    queue_class: SemanticQueueClass


class SemanticStageLeasePage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: list[SemanticStageLeaseEntry]
    more_available: bool
    queue_class: SemanticQueueClass


class ServedModalityApplyDisposition(str, Enum):
    APPLIED = "Applied"
    IDEMPOTENTREPLAY = "IdempotentReplay"


class ServedModalityApplyOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    disposition: ServedModalityApplyDisposition
    event_sequence: Annotated[int, Field(ge=0)]
    observation_version: Annotated[int, Field(ge=0)]


class ServedModalityAuthority(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    access_policy_ref: str
    maximum_classification: ServedModalityClassification
    purpose_ref: str
    tenant_ref: str


class ServedModalityCapabilities(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    component_not_applicable: Annotated[int, Field(ge=0)]
    component_pass: Annotated[int, Field(ge=0)]
    component_ready: bool
    component_total: Annotated[int, Field(ge=0)]


class ServedModalityClassification(str, Enum):
    PUBLIC = "public"
    INTERNAL = "internal"
    CONFIDENTIAL = "confidential"
    RESTRICTED = "restricted"


class ServedModalityEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    access_policy_ref: str
    kind: ServedModalityEventKind
    observation_version: Annotated[int, Field(ge=0)]
    occurrence_id: str
    sequence: Annotated[int, Field(ge=0)]
    tenant_ref: str


class ServedModalityEventKind(str, Enum):
    INGESTED = "ingested"
    UPDATED = "updated"
    DELETED = "deleted"
    MOVED_TO_COLD = "moved_to_cold"
    RESTORED = "restored"
    REINDEXED = "reindexed"


class ServedModalityStats(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    active_records: Annotated[int, Field(ge=0)]
    events: Annotated[int, Field(ge=0)]
    modality_index_postings: Annotated[int, Field(ge=0)]
    native_index_keys: Annotated[int, Field(ge=0)]
    native_index_postings: Annotated[int, Field(ge=0)]
    segment_index_postings: Annotated[int, Field(ge=0)]
    snapshot_bytes: Annotated[int, Field(ge=0)]
    tombstoned_records: Annotated[int, Field(ge=0)]
    total_records: Annotated[int, Field(ge=0)]


class ServedModalityTombstoneCollection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    collected: Annotated[int, Field(ge=0)]


class ShortcutDetector(str, Enum):
    SINGLE_CLUE = "single_clue"
    CO_COVERAGE = "co_coverage"
    EXPOSED_CONSTANT = "exposed_constant"
    PRIOR_KNOWLEDGE = "prior_knowledge"


class SignalAdvanced(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    flips: list[TrendFlip]
    state: SignalCheckpoint


class SignalReplay(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    current: list[TrendFlip]
    records: list[FlipRecord]
    state: SignalCheckpoint


class StatechartDefinitionId(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    def_id: str


class StatechartInstanceList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    count: Annotated[int, Field(ge=0)]
    instance_ids: list[str]


class VersionExpectationGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: Annotated[int, Field(ge=0)]


class VersionExpectationNative(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    native: Annotated[int, Field(ge=0)]


class VizCapabilityEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    level: str
    mark: str
    notes: str | None = None
    status: str
    surface: str
    target_wave: str | None = None


class VizCapabilityMatrix(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: list[VizCapabilityEntry]


class VizProvenanceRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algo_family: str
    algo_name: str
    content_fingerprint: Annotated[int, Field(ge=0)]
    dataset_ref: str
    exact: bool
    format: str
    height_px: Annotated[int, Field(ge=0)]
    lod_tier: str
    produced_at_unix_ms: int
    query_hash: str
    result_ref: str
    row_count: Annotated[int, Field(ge=0)]
    wall_time_ms: Annotated[int, Field(ge=0)]
    width_px: Annotated[int, Field(ge=0)]


BoundedVec_ComponentDependency_1024 = Annotated[
    list[ComponentDependency],
    Field(
        max_length=1024,
    ),
]


BoundedVec_OutboxDeadLetterView_256 = Annotated[
    list[OutboxDeadLetterView],
    Field(
        max_length=256,
    ),
]


FinanceKalmanVolatilityResult = list[float]


FinancePurgedCpcvResult = list[CvSplit]


LeaseState = str | Literal["free"] | Literal["held"] | Literal["expired"]


PlacementMoveResultRangeItem0 = Annotated[int, Field(ge=0)]


PlacementMoveResultRangeItem1 = Annotated[int, Field(ge=0)]


PlacementMoveResultRange = Annotated[
    tuple[PlacementMoveResultRangeItem0, PlacementMoveResultRangeItem1],
    Field(
        min_length=2,
        max_length=2,
    ),
]


TenantId = str


VersionExpectation = (
    VersionExpectationGraph | VersionExpectationNative | Literal["unversioned"]
)


class DeriveTurn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    speaker: str
    text: str
    timestamp_ms: Annotated[int, Field(ge=0)]
    turn_id: str


class DeriveInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_prefix: str
    first_turn_id: str
    last_turn_id: str
    max_conclusions: Annotated[int, Field(ge=0, le=4294967295)]
    observer: ObserverRef
    scope_id: str
    session_id: str
    subject: str
    turns: list[DeriveTurn]


class CorrectionNearest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_ids: list[str]


class CandidateOutcomes(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    independent: Annotated[int, Field(ge=0)]
    mean_value: float
    rule_id: str
    task_class: str


class CorrectionOutcomes(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidates: list[CandidateOutcomes]


class RaiseOutcome(str, Enum):
    CREATED = "created"
    DEDUPLICATED = "deduplicated"
    REOPENED = "reopened"


class KnowledgeFlag(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    flag_id: str
    flag_kind: FlagKind
    knowledge_kind: KnowledgeKind
    raise_count: Annotated[int, Field(ge=0)]
    raised_at_ms: Annotated[int, Field(ge=0)]
    raised_by: str
    reopened: bool
    run_id: str
    state: FlagState
    suggested_correction: str | None = None
    target_ref: str
    tenant_id: str
    trace_node_id: str | None = None
    what_observed: str


class KnowledgeFlagReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    flag: KnowledgeFlag
    outcome: RaiseOutcome | None = None
    receipt_id: str


class KnowledgeFlagView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_class: str
    fixed_by: str | None = None
    flag: KnowledgeFlag
    flags: str | None = None
    observed_in: str | None = None
    raised_by: str
    resolved_by: str | None = None


class KnowledgeFlagList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    flags: list[KnowledgeFlag]


class TraceRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    run_id: str
    trace_node_id: str


class CorrectionRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    correction_id: str
    correction_node_id: str
    target: str | None = None


class PatternRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    count: Annotated[int, Field(ge=0)]
    gap_node_id: str
    signature: str


class SourceChangeRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_ms: Annotated[int, Field(ge=0)]
    change_node_id: str
    source_id: str


class CurationInputs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    corrections: list[CorrectionRef]
    due: bool
    flags: list[KnowledgeFlag]
    next_cursor: str | None = None
    patterns: list[PatternRef]
    source_changes: list[SourceChangeRef]
    traces: list[TraceRef]
    watermark_ms: Annotated[int, Field(ge=0)]


class CurationAdmitted(BaseModel):
    model_config = ConfigDict(
        extra="forbid", frozen=True, defer_build=True, populate_by_name=True
    )

    proposal_id: str
    receipt_id: str
    revision_id: str
    # MEDULLA-CONTRACT-R063: the field is `revision_stage`; the wire key stays `stage`.
    revision_stage: str = Field(alias="stage")


class FlagStateRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    flag_id: str
    state: FlagState


class CurationStatus(BaseModel):
    model_config = ConfigDict(
        extra="forbid", frozen=True, defer_build=True, populate_by_name=True
    )

    adopted: list[str]
    flags: list[FlagStateRow]
    proposal_id: str
    # MEDULLA-CONTRACT-R063: the field is `revision_stage`; the wire key stays `stage`.
    revision_stage: str = Field(alias="stage")


class LoopMetrics(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    flags_curated: Annotated[int, Field(ge=0)]
    flags_dismissed: Annotated[int, Field(ge=0)]
    flags_raised: Annotated[int, Field(ge=0)]
    median_flag_to_fix_ms: Annotated[int, Field(ge=0)]
    recurrence_ppm: Annotated[int, Field(ge=0)]


class FrictionGroup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    distinct_runs: Annotated[int, Field(ge=0)]
    first_ms: Annotated[int, Field(ge=0)]
    group_ref: str
    last_ms: Annotated[int, Field(ge=0)]
    report_count: Annotated[int, Field(ge=0)]
    skill_ref: str
    state: FrictionState


class FrictionFiled(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    counted: bool
    group: FrictionGroup
    receipt_id: str


class FrictionStepRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str
    at_ms: Annotated[int, Field(ge=0)]
    evidence_ref: str | None = None
    step_id: str
    to: FrictionState


class FrictionMoved(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    group: FrictionGroup
    step: FrictionStepRow


class FrictionGroups(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    groups: list[FrictionGroup]


class FrictionGroupView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    group: FrictionGroup
    report_ids: list[str]
    steps: list[FrictionStepRow]


class UsageAppended(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    appended: Annotated[int, Field(ge=0)]
    batch_digest: str


class UsagePriceStored(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: Annotated[int, Field(ge=0)]


class MethodConceptLineageParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: ConceptLineageOp


class CapacityAdjustmentProposal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    available_headroom: Annotated[int, Field(ge=0)]
    current_capacity: Annotated[int, Field(ge=0)]
    max_capacity: Annotated[int, Field(ge=0)]
    measured_load: Annotated[int, Field(ge=0)]
    min_capacity: Annotated[int, Field(ge=0)]
    policy_revision: Annotated[int, Field(ge=0)]
    premise_revision: Annotated[int, Field(ge=0)]
    proposal_digest: str
    proposal_id: str
    proposed_capacity: Annotated[int, Field(ge=0)]
    resource_class_iri: str
    tenant_id: str
    unit: str
    window_end_ms: Annotated[int, Field(ge=0)]
    window_start_ms: Annotated[int, Field(ge=0)]


class Observation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    available: Annotated[int, Field(ge=0)]
    epoch: Annotated[int, Field(ge=0)]
    unit: str


class CapacityRefusalCode(str, Enum):
    DIGEST_INVALID = "CAPACITY_PROPOSAL_DIGEST_INVALID"
    TENANT_MISMATCH = "CAPACITY_TENANT_MISMATCH"
    PREMISE_STALE = "CAPACITY_PREMISE_STALE"
    MEASUREMENT_INVALID = "CAPACITY_MEASUREMENT_INVALID"
    UNIT_MISMATCH = "CAPACITY_UNIT_MISMATCH"
    WINDOW_INVALID = "CAPACITY_WINDOW_INVALID"
    LIMIT_INVALID = "CAPACITY_LIMIT_INVALID"
    LIMIT_EXCEEDED = "CAPACITY_LIMIT_EXCEEDED"
    HEADROOM_EXCEEDED = "CAPACITY_HEADROOM_EXCEEDED"


class BundleExportReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bundle_ref: str
    manifest_digest: str
    size_bytes: Annotated[int, Field(ge=0)]


class ImportedGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    skipped: bool


class BundleImportReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    documents: Annotated[int, Field(ge=0)]
    embeddings: Annotated[int, Field(ge=0)]
    graphs: list[ImportedGraph]
    provenance: Annotated[int, Field(ge=0)]
    triples: Annotated[int, Field(ge=0)]


class GitExportPackReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    object_format: GitObjectFormat
    pack_ref: str
    pack_bytes: int


class GitRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    object_id: str
    ref: str


class ImportGitHistoryReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch_head: str
    imported: Annotated[int, Field(ge=0)]
    skipped: Annotated[int, Field(ge=0)]


class FittedTopicWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    floor_bp: Annotated[int, Field(ge=0)]
    holdout_precision_bp: Annotated[int, Field(ge=0)]
    topic: str


class RollbackEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    principal: str
    prior_role_set: list[str]
    schema_version: int


class OwnershipApplied(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    plan_digest: str
    principals: int


class BisectOutcome(str, Enum):
    NEEDS_VERDICT = "needs_verdict"
    CULPRIT = "culprit"


class BisectLink(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changeset: str
    commit: str


class BisectStepReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    link: BisectLink
    outcome: BisectOutcome
    remaining: Annotated[int, Field(ge=0)]


class BlameRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changeset_id: str
    commit: str
    line_count: Annotated[int, Field(ge=0)]
    start_line: Annotated[int, Field(ge=0)]


class PathGrant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    prefix: str
    principal: str
    read: bool
    repo: str
    write: bool


class PathHistoryEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    author_principal: str
    changeset_id: str
    commit: str
    created_at: Annotated[int, Field(ge=0)]
    message: str
    op: PathOp


class ReadBlameReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    runs: list[BlameRun]


class ReadPathHistoryReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: list[PathHistoryEntry]


class Citation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str
    turn_ids: list[str]


class ParticipantAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    abstained: AbstainReason | None = None
    citations: list[Citation]
    text: str


class CardClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str
    confidence_ppm: Annotated[int, Field(ge=0)]
    recency_ppm: Annotated[int, Field(ge=0)]
    text: str


class ParticipantCard(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claims: list[CardClaim]
    computed_at_ms: int
    digest: str
    observer: ObserverRef
    subject: str
    token_estimate: Annotated[int, Field(ge=0)]


class DerivationStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    oldest_pending_age_ms: Annotated[int, Field(ge=0)]
    pending: Annotated[int, Field(ge=0)]
    scope_id: str
    session_id: str
    subject: str


class ActiveSpaceRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dimensions: Annotated[int, Field(ge=0)]
    graph: str
    space_digest: str


class ContentClass(str, Enum):
    PROSE = "prose"
    DOCUMENT = "document"
    COMMENT = "comment"
    GENERATED = "generated"
    LOCKFILE = "lockfile"
    VENDORED = "vendored"
    MINIFIED = "minified"


class ContextSpan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_end: Annotated[int, Field(ge=0)]
    context_start: Annotated[int, Field(ge=0)]
    context_text: str
    document_id: str
    document_revision: Annotated[int, Field(ge=0)]
    match_end: Annotated[int, Field(ge=0)]
    match_start: Annotated[int, Field(ge=0)]
    text_digest: str


class DigestRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    ref_id: str


class EntityKind(str, Enum):
    AGENT = "agent"
    TOOL = "tool"
    SKILL = "skill"


class ExecutionRoutingCategory(str, Enum):
    MODEL = "model"
    PROMPT = "prompt"
    SKILL = "skill"
    TOOL = "tool"
    HARNESS_MODE = "harness_mode"
    ACCOUNT_MODE = "account_mode"
    SANDBOX_CONFIGURATION = "sandbox_configuration"


class FailureIngestResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    filed: list[str]
    patterns: list[FailurePattern]
    skipped: list[SkippedPattern] = Field(default_factory=list)


class FailurePattern(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    count: Annotated[int, Field(ge=0)]
    first_seen: Annotated[int, Field(ge=0)]
    last_seen: Annotated[int, Field(ge=0)]
    members: Annotated[list[str], Field(max_length=1024)]
    minimal_steps: Annotated[list[str], Field(max_length=256)]
    signature: Signature


class FanoutAggregate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    aggregate_digest: str
    delivery: FinalDelivery | None = None
    entries: list[FanoutEntry]
    op: AggregationOp
    outputs: list[str]
    reducer_id: str | None = None
    summaries: SummaryAccount | None = None


class FanoutEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: FanoutOutcome
    task_id: str
    value: str


class FinalDelivery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_digest: str
    child_receipt_ids: list[str]
    coordinator: str
    delivery_digest: str
    plan_digest: str
    readback_id: str
    schema_id: str
    schema_version: Annotated[int, Field(ge=0)]


class GapTopic(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    members: list[str] = Field(default_factory=list)
    signature: Signature
    status: GapStatus


class GenerationBootstrapReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    items: Annotated[int, Field(ge=0)]
    logical: str
    model_ref: ModelRef
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    shadow_graph: str
    space_digest: str
    verdict: str


class GenerationSpaceRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    active: ActiveSpaceRead | None = None
    logical: str
    model_space_digest: str | None = None


class IngestionLane(str, Enum):
    FAST = "fast"
    MEDIUM = "medium"
    SLOW = "slow"


class IngestionLaneRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_lanes: list[str]


KnobName = str


class LedgerEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    closed_by: str | None = None
    feature_id: str
    match_ids: list[str]
    plan_id: str | None = None
    revision: Annotated[int, Field(ge=0)]
    status: LedgerStatus


class LedgerStatus(str, Enum):
    OPEN = "open"
    PLANNED = "planned"
    CLOSED = "closed"


class NlSlot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    required: bool
    slot_type: NlSlotType


class NlSlotTypeIri(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    slot_type: Literal["iri"]
    under: str


class NlSlotTypeInt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    slot_type: Literal["int"]


class NlSlotTypeText(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after: str
    slot_type: Literal["text"]


NlSlotType = Annotated[
    NlSlotTypeIri | NlSlotTypeInt | NlSlotTypeText,
    Field(discriminator="slot_type"),
]


class NlTemplateBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    labels: Annotated[list[str], Field(max_length=16)] = Field(default_factory=list)
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    slots: Annotated[list[NlSlot], Field(max_length=16)] = Field(default_factory=list)
    target: NlTarget
    utterances: Annotated[list[str], Field(max_length=64)]


class PointerState(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    active: PointerEvent | None = None
    history: Annotated[list[PointerEvent], Field(max_length=64)] = Field(
        default_factory=list
    )
    key: str
    stack: Annotated[list[PointerEvent], Field(max_length=64)] = Field(
        default_factory=list
    )


class ProposedStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action_ref: str
    step_id: str
    writes: bool


class PublicationReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    package_id: Annotated[str, Field(min_length=1)]
    publish_timestamp_ms: Annotated[int, Field(ge=0)]
    validation_result: RenderedPackageValidation


class ReadSpanResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    byte_end: Annotated[int, Field(ge=0)]
    byte_start: Annotated[int, Field(ge=0)]
    document_id: str
    line_end: Annotated[int, Field(ge=0)]
    line_start: Annotated[int, Field(ge=0)]
    revision: Annotated[int, Field(ge=0)]
    source_digest: str
    text: str
    toc_digest: str


class RecursiveTraceNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    child_ids: Annotated[list[str], Field(max_length=64)]
    evidence_refs: Annotated[list[DigestRef], Field(max_length=32)]
    input_refs: Annotated[list[DigestRef], Field(max_length=32)]
    kind: TraceNodeKind
    node_id: str
    output_refs: Annotated[list[DigestRef], Field(max_length=32)]
    parent_node_id: str | None = None
    run_id: str
    run_revision: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    source_revision: Annotated[int, Field(ge=0)]
    step_id: str
    step_revision: Annotated[int, Field(ge=0)]
    trace_snapshot_id: str


class RenderedPackageValidation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rendered_digest: Digest256
    run_history_digest: Digest256
    validation_passed: bool


class ResolutionTier(str, Enum):
    EXACT = "exact"
    EMBEDDING = "embedding"
    PROBABILISTIC = "probabilistic"


class RetrievalContextSearchResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    authorization_revision: Annotated[int, Field(ge=0)]
    index_digest: str
    next_cursor: str | None = None
    query_revision: Annotated[int, Field(ge=0)]
    spans: list[ContextSpan]


class RetrievalPlanKind(str, Enum):
    LEAN_RAG = "lean_rag"
    RECIPROCAL_RANK_FUSION = "reciprocal_rank_fusion"
    DIRECT_SPARQL = "direct_sparql"


class ReviewClass(str, Enum):
    INJECTION = "injection"
    AUTH_BYPASS = "auth_bypass"
    DATA_EXPOSURE = "data_exposure"
    CRYPTO_FLAW = "crypto_flaw"
    BUSINESS_LOGIC = "business_logic"


class RoutingPath(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector_id: str
    method_id: str
    parameter_digest: Digest256


Signature = str


class SkillMergeCandidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    a: str
    b: str
    cosine_ppm: Annotated[int, Field(ge=0)]
    evidence: Annotated[list[str], Field(max_length=32)]
    overlap_ppm: Annotated[int, Field(ge=0)]


class SkippedPattern(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: str
    count: Annotated[int, Field(ge=0)]
    signature: Signature


class StoredRetrievalOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: RetrievalOutcome
    producer: str
    recorded_at_ms: Annotated[int, Field(ge=0)]


class SummaryAccount(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    children: list[tuple[str, str, Annotated[int, Field(ge=0)]]]
    limit_tokens: Annotated[int, Field(ge=0)]
    remaining_tokens: Annotated[int, Field(ge=0)]
    total_tokens: Annotated[int, Field(ge=0)]


class TierEvaluation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    accept_rate_ppm: Annotated[int, Field(ge=0)]
    accepted: Annotated[int, Field(ge=0)]
    rejected: Annotated[int, Field(ge=0)]
    tier: ResolutionTier


class ToolSubsetRefusal(str, Enum):
    CAPABILITY_UNCOVERABLE = "capability_uncoverable"
    BUDGET_EXCEEDED = "budget_exceeded"


class TraceCritiqueNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    child_ids: list[str]
    evidence_refs: list[DigestRef] | None = None
    input_refs: list[DigestRef] | None = None
    kind: TraceNodeKind
    node_id: str
    output_refs: list[DigestRef] | None = None
    parent_node_id: str | None = None
    run_id: str
    run_revision: Annotated[int, Field(ge=0)]
    source_revision: Annotated[int, Field(ge=0)]
    step_id: str
    step_revision: Annotated[int, Field(ge=0)]


class TraceCritiquePage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ancestry: list[TraceCritiqueNode]
    next_cursor: str | None = None
    nodes: list[TraceCritiqueNode]
    root_node_id: str
    snapshot_id: str
    snapshot_revision: Annotated[int, Field(ge=0)]
    source_refs: list[TraceSourceRef]


class TraceNodeKind(str, Enum):
    CODE_RUN = "code_run"
    SUB_CALL = "sub_call"
    INTERMEDIATE = "intermediate"


class TraceSourceRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str
    source_revision: Annotated[int, Field(ge=0)]


class VerifierCase(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    case_id: str
    kind: str
    retest_artifact_digest: str | None = None
    state: VerifierCaseState


class VerifierCaseState(str, Enum):
    OPEN = "open"
    FIXED = "fixed"
    RETESTED = "retested"
    FAILED = "failed"


class WritebackAudit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approver: str | None = None
    as_of_ms: int
    change_set_id: str
    outcome: WritebackAuditOutcome
    proposal_id: str
    risk_tier: RiskTier


class WritebackAuditOutcomeReleased(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: Literal["released"]


class WritebackAuditOutcomeRefused(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: str
    outcome: Literal["refused"]


WritebackAuditOutcome = Annotated[
    WritebackAuditOutcomeReleased | WritebackAuditOutcomeRefused,
    Field(discriminator="outcome"),
]


class WritebackAuditRows(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rows: list[WritebackAudit]


class CapabilityOutcomeTrace(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    tenant_id: TenantId
    entity_id: str
    decision_id: str
    observed_q32: int
    prior_reward_q32: int
    new_reward_q32: int
    alpha_q32: int
    generation: Annotated[int, Field(ge=0, le=4294967295)]
    revision: Annotated[int, Field(ge=0)]
    source_ids: list[str]


class CapabilityRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    tenant_id: TenantId | None = None
    entity_id: str
    entity_kind: EntityKind
    capabilities: list[str]
    ontology_type: str | None = None
    policy_tags: list[str] = Field(default_factory=list)
    swappable_with: list[str] = Field(default_factory=list)
    embedding_version: str
    dim: Annotated[int, Field(ge=0, le=65535)]
    record_revision: Annotated[int, Field(ge=0)]
    applies_to: list[str] = Field(default_factory=list)
    executes: list[str] = Field(default_factory=list)
    pack: PackOrigin | None = None


class CapabilityReward(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    tenant_id: TenantId
    entity_id: str
    reward_q32: int
    outcome_count: Annotated[int, Field(ge=0)]
    generation: Annotated[int, Field(ge=0, le=4294967295)]
    updated_revision: Annotated[int, Field(ge=0)]


class CapabilityOutcomeApplied(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    reward: CapabilityReward
    trace: CapabilityOutcomeTrace
    replayed: bool


class RulePromotionResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rule_id: str
    verdict: RulePromotionVerdict
    published: bool
    definition_digest: str | None = None


class RulePromotionVerdictRejectedInvariantBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    invariant_iri: str


class RulePromotionVerdictRejectedInvariant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rejected_invariant: RulePromotionVerdictRejectedInvariantBody


RulePromotionVerdict = Literal["promotable"] | RulePromotionVerdictRejectedInvariant


class FlipRecordKind(str, Enum):
    EMITTED = "emitted"
    RETRACTED = "retracted"


class StopReason(str, Enum):
    NO_FINDINGS = "no_findings"
    ROUND_BOUND = "round_bound"


class Continuation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    loop_id: str
    round: Annotated[int, Field(ge=0)]
    stop: StopReason | None = None


class ContinuationRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    continuation: Continuation | None = None


class PathGrantList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    grants: list[PathGrant]
