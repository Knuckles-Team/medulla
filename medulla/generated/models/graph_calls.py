# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: graph calls.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import EvidenceClass, _EgOctets
from ..policy_evolution import PolicyEvolutionRecord
from .shared_base_1 import (
    ForeignReadExecutionRef,
    MemoryRecord,
    MemorySnapshotHead,
    MemoryTier,
)


class CompactNodesResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    removed_nodes: list[str]


class DecayStats(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges_decayed: Annotated[int, Field(ge=0)]
    edges_pruned: Annotated[int, Field(ge=0)]
    nodes_decayed: Annotated[int, Field(ge=0)]
    nodes_pruned: Annotated[int, Field(ge=0)]


class GraphDiff(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges_added: list[GraphDiffEdgesAddedItem]
    edges_removed: list[GraphDiffEdgesRemovedItem]
    nodes_added: list[str]
    nodes_modified: list[str]
    nodes_removed: list[str]


class GraphMetrics(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    active_nodes: Annotated[int, Field(ge=0)]
    archived_nodes: Annotated[int, Field(ge=0)]
    compacted_nodes: Annotated[int, Field(ge=0)]
    edge_count: Annotated[int, Field(ge=0)]
    last_prune_removed: Annotated[int, Field(ge=0)]
    node_count: Annotated[int, Field(ge=0)]
    total_mutations: Annotated[int, Field(ge=0)]


class LoadReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    multivalue: Annotated[int, Field(ge=0)]
    removed: Annotated[int | None, Field(ge=0)] = None
    triples: Annotated[int, Field(ge=0)]


class RdfStageAck(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bytes: Annotated[int, Field(ge=0)]
    chunks: Annotated[int, Field(ge=0)]
    stage_id: str


class MethodAddNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AddNode"]
    params: MethodAddNodeParams


class MethodCreateNodeIfAbsent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CreateNodeIfAbsent"]
    params: MethodCreateNodeIfAbsentParams


class MethodRemoveNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RemoveNode"]
    params: MethodRemoveNodeParams


class MethodHasNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["HasNode"]
    params: MethodHasNodeParams


class MethodGetNodesByLabel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetNodesByLabel"]
    params: MethodGetNodesByLabelParams


class MethodGetNodeProperties(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetNodeProperties"]
    params: MethodGetNodePropertiesParams


class MethodCompareAndSetNodeFields(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CompareAndSetNodeFields"]
    params: MethodCompareAndSetNodeFieldsParams


class MethodCreateSummaryNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CreateSummaryNode"]
    params: MethodCreateSummaryNodeParams


class MethodConsolidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Consolidate"]
    params: MethodConsolidateParams


class MethodReinforce(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Reinforce"]
    params: MethodReinforceParams


class MethodDecayNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DecayNode"]
    params: MethodDecayNodeParams


class MethodDecayMemories(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DecayMemories"]
    params: MethodDecayMemoriesParams


class MethodEvictBelow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["EvictBelow"]
    params: MethodEvictBelowParams


class MethodMaintain(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Maintain"]
    params: MethodMaintainParams


class MethodSummaryChildren(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SummaryChildren"]
    params: MethodSummaryChildrenParams


class MethodSummariesAtLevel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SummariesAtLevel"]
    params: MethodSummariesAtLevelParams


class MethodAddSceneObject(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AddSceneObject"]
    params: MethodAddSceneObjectParams


class MethodSetPose(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SetPose"]
    params: MethodSetPoseParams


class MethodReparent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Reparent"]
    params: MethodReparentParams


class MethodWorldTransform(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["WorldTransform"]
    params: MethodWorldTransformParams


class MethodSceneChildren(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SceneChildren"]
    params: MethodSceneChildrenParams


class MethodStartTrajectory(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StartTrajectory"]
    params: MethodStartTrajectoryParams


class MethodAppendStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AppendStep"]
    params: MethodAppendStepParams


class MethodDiscountedReturn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DiscountedReturn"]
    params: MethodDiscountedReturnParams


class MethodBestTrajectory(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BestTrajectory"]
    params: MethodBestTrajectoryParams


class MethodGetNodePropertiesBatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetNodePropertiesBatch"]
    params: MethodGetNodePropertiesBatchParams


class MethodHasNodesBatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["HasNodesBatch"]
    params: MethodHasNodesBatchParams


class MethodAddEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AddEdge"]
    params: MethodAddEdgeParams


class MethodRemoveEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RemoveEdge"]
    params: MethodRemoveEdgeParams


class MethodInvalidateEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["InvalidateEdge"]
    params: MethodInvalidateEdgeParams


class MethodSupersedeEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SupersedeEdge"]
    params: MethodSupersedeEdgeParams


class MethodHasEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["HasEdge"]
    params: MethodHasEdgeParams


class MethodGetEdgesPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetEdgesPage"]
    params: MethodGetEdgesPageParams


class MethodGetEdgeProperties(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetEdgeProperties"]
    params: MethodGetEdgePropertiesParams


class MethodGetEdgePropertiesBatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetEdgePropertiesBatch"]
    params: MethodGetEdgePropertiesBatchParams


class MethodInDegree(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["InDegree"]
    params: MethodInDegreeParams


class MethodOutDegree(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["OutDegree"]
    params: MethodOutDegreeParams


class MethodGetPredecessors(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetPredecessors"]
    params: MethodGetPredecessorsParams


class MethodGetSuccessors(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetSuccessors"]
    params: MethodGetSuccessorsParams


class MethodGetNeighbors(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetNeighbors"]
    params: MethodGetNeighborsParams


class MethodGetNeighborsBatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetNeighborsBatch"]
    params: MethodGetNeighborsBatchParams


class MethodUnionGetNodeProperties(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["UnionGetNodeProperties"]
    params: MethodUnionGetNodePropertiesParams


class MethodUnionGetNodesByLabel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["UnionGetNodesByLabel"]
    params: MethodUnionGetNodesByLabelParams


class MethodUnionGetNeighbors(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["UnionGetNeighbors"]
    params: MethodUnionGetNeighborsParams


class MethodPruneByLifecycle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PruneByLifecycle"]
    params: MethodPruneByLifecycleParams


class MethodEvictLRU(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["EvictLRU"]
    params: MethodEvictLRUParams


class MethodDecaySweep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DecaySweep"]
    params: MethodDecaySweepParams


class MethodTouchNodes(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TouchNodes"]
    params: MethodTouchNodesParams


class MethodGetSubgraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetSubgraph"]
    params: MethodGetSubgraphParams


class MethodGetNeighborhood(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetNeighborhood"]
    params: MethodGetNeighborhoodParams


class MethodDiffAgainst(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DiffAgainst"]
    params: MethodDiffAgainstParams


class MethodCompactNodesByType(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CompactNodesByType"]
    params: MethodCompactNodesByTypeParams


class MethodReconcile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Reconcile"]
    params: MethodReconcileParams


class MethodApplyMutation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ApplyMutation"]
    params: MethodApplyMutationParams


class MethodRdfStageChunk(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RdfStageChunk"]
    params: MethodRdfStageChunkParams


class MethodRdfStageCommit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RdfStageCommit"]
    params: MethodRdfStageCommitParams


class MethodAddTriples(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AddTriples"]
    params: MethodAddTriplesParams


class MethodRemoveTriples(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RemoveTriples"]
    params: MethodRemoveTriplesParams


class MethodPolicyEvolutionStore(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PolicyEvolutionStore"]
    params: MethodPolicyEvolutionStoreParams


class MethodPolicySourceBind(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PolicySourceBind"]
    params: MethodPolicySourceBindParams


class FinanceReceiptState(str, Enum):
    DUE = "due"
    CLAIMED = "claimed"
    DELIVERED = "delivered"
    COMPLETED = "completed"
    MISSED = "missed"
    FAILED = "failed"


class FinanceReceiptEvent(str, Enum):
    CLAIM = "claim"
    DELIVER = "deliver"
    COMPLETE = "complete"
    MISS = "miss"
    FAIL = "fail"
    RETRY = "retry"


class FinanceReceiptView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    receipt_id: str
    receipt_kind: str
    receipt_state: FinanceReceiptState
    tenant_key: str
    idempotency_key: str
    event_id: str
    mode: str
    channel: str
    attempt: int = Field(ge=0)
    recorded_at: str


class FinanceReceiptPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    receipts: list[FinanceReceiptView]


class MethodFinanceReceiptTransitionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    receipt_id: str
    event: FinanceReceiptEvent


class MethodFinanceReceiptListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    tenant_key: str
    state: FinanceReceiptState | None = None
    kind: str | None = None
    limit: int | None = Field(default=None, ge=0)


class MethodBusHeartbeat(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BusHeartbeat"]
    params: MethodBusHeartbeatParams


class MethodBusRegister(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BusRegister"]
    params: MethodBusRegisterParams


class MethodBusRoster(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BusRoster"]
    params: MethodBusRosterParams


class MethodContextFacts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ContextFacts"]
    params: MethodContextFactsParams


class MethodFinanceAlertRaise(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceAlertRaise"]
    params: MethodFinanceAlertRaiseParams


class MethodFinanceFactorRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceFactorRecord"]
    params: MethodFinanceFactorRecordParams


class MethodFinanceOrderPromote(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceOrderPromote"]
    params: MethodFinanceOrderPromoteParams


class MethodFinanceReceiptTransition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceReceiptTransition"]
    params: MethodFinanceReceiptTransitionParams


class MethodFinanceReceiptList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceReceiptList"]
    params: MethodFinanceReceiptListParams


class MethodListMemorySnapshots(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ListMemorySnapshots"]
    params: MethodListMemorySnapshotsParams


class MethodReadMemorySnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ReadMemorySnapshot"]
    params: MethodReadMemorySnapshotParams


class MethodSchemaProjections(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SchemaProjections"]
    params: MethodSchemaProjectionsParams


class MethodArchitectureModelImport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ArchitectureModelImport"]
    params: MethodArchitectureModelImportParams


class MethodArchitectureModelExport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ArchitectureModelExport"]
    params: MethodArchitectureModelExportParams


class MethodArchitectureView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ArchitectureView"]
    params: MethodArchitectureViewParams


class MethodSourceSync(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SourceSync"]
    params: MethodSourceSyncParams


class MethodReadSpan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ReadSpan"]
    params: MethodReadSpanParams


class MethodAtomContext(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AtomContext"]
    params: MethodAtomContextParams


class MethodReadGraphChanges(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ReadGraphChanges"]
    params: MethodReadGraphChangesParams


# The PEP 604 `|` chain spelling of this 539-member union overflows vulture's
# AST recursion depth in the whole-repo pre-push scan; `typing.Union[...]` is a
# single subscript node, shallow at any member count.
class MethodMemoryRememberParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: MemoryRememberRequest


class MethodMemoryRemember(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MemoryRemember"]
    params: MethodMemoryRememberParams


class MethodMemoryExportParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: MemoryExportRequest


class MethodMemoryExport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MemoryExport"]
    params: MethodMemoryExportParams


class MethodAddEdgeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    properties_msgpack: _EgOctets
    source_id: str
    target_id: str


class MethodAddNodeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str
    properties_msgpack: _EgOctets


class MethodAddSceneObjectParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    parent: str | None = None
    pose_msgpack: _EgOctets


class MethodAddTriplesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    nquads: str | None = None
    ntriples: str | None = None
    replace_named: bool | None = None
    trig: str | None = None
    turtle: str | None = None


class MethodAppendStepParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action_msgpack: _EgOctets
    next_state_ref: str | None = None
    reward: float
    state_ref: str | None = None
    t: Annotated[int, Field(ge=0)]
    traj_id: str


class MethodApplyMutationParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    event_type: str
    idempotency_key: str | None = None
    query: str


class MethodRdfStageChunkParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    body: _EgOctets
    media_type: str
    seq: Annotated[int, Field(ge=0)]
    stage_id: str


class MethodRdfStageCommitParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    chunk_count: Annotated[int, Field(ge=0)]
    graph: str
    mode: str
    sha256: str
    stage_id: str


class MethodBestTrajectoryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    gamma: float
    traj_ids: list[str]


class MethodCompactNodesByTypeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_type: str
    threshold: Annotated[int, Field(ge=0)]


class MethodCompareAndSetNodeFieldsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    conditions_msgpack: _EgOctets
    node_id: str
    updates_msgpack: _EgOctets


class MethodConsolidateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admit_receipt_digests: list[str] = []
    episodic_ids: list[str]
    semantic_props_msgpack: _EgOctets


class MethodCreateNodeIfAbsentParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str
    properties_msgpack: _EgOctets


class MethodCreateSummaryNodeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    child_ids: list[str]
    level: Annotated[int, Field(ge=0)]
    props_msgpack: _EgOctets


class MethodDecayMemoriesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    half_life_ms: Annotated[int, Field(ge=0)]
    ids: list[str]
    now_ms: Annotated[int, Field(ge=0)]


class MethodDecayNodeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    half_life_ms: Annotated[int, Field(ge=0)]
    node_id: str
    now_ms: Annotated[int, Field(ge=0)]


class MethodDecaySweepParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    floor: float
    half_life_secs: float
    prune: bool


class MethodDiffAgainstParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    other_graph: str


class MethodDiscountedReturnParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    gamma: float
    traj_id: str


class MethodEvictBelowParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    delete: bool
    ids: list[str]
    threshold: float


class MethodEvictLRUParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_nodes: Annotated[int, Field(ge=0)]


class MethodGetEdgePropertiesBatchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges: list[MethodGetEdgePropertiesBatchParamsEdgesItem]


class MethodGetEdgePropertiesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source_id: str
    target_id: str


class MethodGetEdgesPageParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after: MethodGetEdgesPageParamsAfter | None = None
    limit: Annotated[int, Field(ge=0)]


class MethodGetNeighborhoodParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    depth: Annotated[int, Field(ge=0)] = 0
    edge_types: list[str] = Field(default_factory=list)
    exclude: list[str] = Field(default_factory=list)
    node_id: str
    per_node_limit: Annotated[int, Field(ge=0)] = 0
    total_limit: Annotated[int, Field(ge=0)] = 0


class MethodGetNeighborsBatchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_ids: list[str]


class MethodGetNeighborsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class MethodGetNodePropertiesBatchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_ids: list[str]


class MethodGetNodePropertiesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class MethodGetNodesByLabelParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after: str | None = None
    label: str
    limit: Annotated[int, Field(ge=0)]


class MethodGetPredecessorsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class MethodGetSubgraphParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_ids: list[str]


class MethodGetSuccessorsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class MethodHasEdgeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source_id: str
    target_id: str


class MethodHasNodeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class MethodHasNodesBatchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_ids: list[str]


class MethodInDegreeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class MethodInvalidateEdgeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    invalid_at: Annotated[int, Field(ge=0)]
    relationship: str
    source_id: str
    target_id: str
    tx_now: Annotated[int, Field(ge=0)]


class MethodMaintainParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    delete: bool
    evict_threshold: float
    half_life_ms: Annotated[int, Field(ge=0)]
    ids: list[str]
    now_ms: Annotated[int, Field(ge=0)]


class MethodOutDegreeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class MethodPolicyEvolutionStoreParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: StoredPolicyRecord


class MethodPolicySourceBindParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: PolicySourceBind


class MethodPruneByLifecycleParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_age_secs: Annotated[int, Field(ge=0)]
    min_score: float


class MethodReconcileParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph_name: str
    msgpack: _EgOctets


class MethodReinforceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str
    now_ms: Annotated[int, Field(ge=0)]
    weight: float


class MethodRemoveEdgeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    relationship: str | None = None
    source_id: str
    target_id: str


class MethodRemoveNodeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class MethodRemoveTriplesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ntriples: str | None = None
    turtle: str | None = None


class MethodReparentParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    new_parent: str | None = None
    node_id: str


class MethodSceneChildrenParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class MethodSetPoseParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str
    pose_msgpack: _EgOctets


class MethodStartTrajectoryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    props_msgpack: _EgOctets


class MethodSummariesAtLevelParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    level: Annotated[int, Field(ge=0)]


class MethodSummaryChildrenParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class MethodSupersedeEdgeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    prior_relationship: str
    prior_source: str
    prior_target: str
    properties_msgpack: _EgOctets
    source_id: str
    target_id: str
    tx_now: Annotated[int, Field(ge=0)]
    valid_at: Annotated[int, Field(ge=0)]


class MethodTouchNodesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_ids: list[str]


class MethodUnionGetNeighborsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graphs: list[str]
    node_id: str


class MethodUnionGetNodePropertiesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graphs: list[str]
    node_id: str


class MethodUnionGetNodesByLabelParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graphs: list[str]
    label: str
    limit: Annotated[int, Field(ge=0)]


class MethodWorldTransformParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class PolicyRecordStored(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    created: bool


class SourceNodeCount(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_count: Annotated[int, Field(ge=0)]
    source: str


class ClassNodeCount(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_: str = Field(..., alias="class")
    node_count: Annotated[int, Field(ge=0)]


class NodeCountBySourceResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    by_class: list[ClassNodeCount]
    by_source: list[SourceNodeCount]
    node_count: Annotated[int, Field(ge=0)]


class PruneStats(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges_removed: Annotated[int, Field(ge=0)]
    nodes_archived: Annotated[int, Field(ge=0)]
    nodes_removed: Annotated[int, Field(ge=0)]


class ScenePose(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rotation: SceneQuat
    scale: SceneVec3
    translation: SceneVec3


class SceneQuat(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    w: float
    x: float
    y: float
    z: float


class SceneVec3(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    x: float
    y: float
    z: float


class SparqlUpdateReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str | None = ""
    created_graphs: Annotated[int, Field(ge=0)]
    deleted: Annotated[int, Field(ge=0)]
    inserted: Annotated[int, Field(ge=0)]
    operations: Annotated[int, Field(ge=0)]
    replayed: bool | None = False
    request_sha256: str | None = ""
    updated_graphs: Annotated[int, Field(ge=0)]


class StoredPolicyRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record: PolicyEvolutionRecord
    record_id: str
    recorded_at_ms: Annotated[int, Field(ge=0)]
    recorded_by: str
    tenant_id: str


class SubgraphEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edge_type: str
    properties: Any
    source: str
    target: str


class SubgraphNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    node_type: str
    properties: Any


class SubgraphResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges: list[SubgraphEdge]
    nodes: list[SubgraphNode]


class HiddenCount(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    count: Annotated[int, Field(ge=0)]
    node_id: str


class NeighborhoodResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges: list[SubgraphEdge]
    graph_revision: Annotated[int, Field(ge=0)]
    hidden: list[HiddenCount]
    next_cursor: str | None = None
    nodes: list[SubgraphNode]
    truncated: bool


AppendStepResult = str | None


BestTrajectoryResult = str | None


PropertyBlob = _EgOctets


GetEdgePropertiesBatchResult = list[list[PropertyBlob]]


GetEdgesPageResultValueItemItem2 = Annotated[int, Field(ge=0)]


GetEdgesPageResultValueItem = Annotated[
    tuple[str, str, GetEdgesPageResultValueItemItem2, _EgOctets],
    Field(
        min_length=4,
        max_length=4,
    ),
]


GetEdgesPageResult = list[GetEdgesPageResultValueItem]


GetNeighborsBatchResultValueItemItem1 = list[str]


GetNeighborsBatchResultValueItem = Annotated[
    tuple[str, GetNeighborsBatchResultValueItemItem1],
    Field(
        min_length=2,
        max_length=2,
    ),
]


GetNeighborsBatchResult = list[GetNeighborsBatchResultValueItem]


GetNodePropertiesBatchResultValueItemItem1 = PropertyBlob | None


GetNodePropertiesBatchResultValueItem = Annotated[
    tuple[str, GetNodePropertiesBatchResultValueItemItem1],
    Field(
        min_length=2,
        max_length=2,
    ),
]


GetNodePropertiesBatchResult = list[GetNodePropertiesBatchResultValueItem]


GraphDiffEdgesAddedItem = Annotated[tuple[str, str], Field(min_length=2, max_length=2)]


GraphDiffEdgesRemovedItem = Annotated[
    tuple[str, str],
    Field(
        min_length=2,
        max_length=2,
    ),
]


HasNodesBatchResult = list[bool]


EvictBelowResultItem0 = list[str]


EvictBelowResultItem1 = list[str]


EvictBelowResultItem2 = list[str]


EvictBelowResult = Annotated[
    tuple[EvictBelowResultItem0, EvictBelowResultItem1, EvictBelowResultItem2],
    Field(
        min_length=3,
        max_length=3,
    ),
]


MaintainResultItem0 = Annotated[int, Field(ge=0)]


MaintainResultItem1 = list[str]


MaintainResultItem2 = list[str]


MaintainResultItem3 = list[str]


MaintainResult = Annotated[
    tuple[
        MaintainResultItem0,
        MaintainResultItem1,
        MaintainResultItem2,
        MaintainResultItem3,
    ],
    Field(
        min_length=4,
        max_length=4,
    ),
]


MethodGetEdgePropertiesBatchParamsEdgesItem = Annotated[
    tuple[str, str],
    Field(
        min_length=2,
        max_length=2,
    ),
]


MethodGetEdgesPageParamsAfterItem2 = Annotated[int, Field(ge=0)]


MethodGetEdgesPageParamsAfter = Annotated[
    tuple[str, str, MethodGetEdgesPageParamsAfterItem2],
    Field(
        min_length=3,
        max_length=3,
    ),
]


WorldTransformResult = ScenePose | None


class BusParticipant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capabilities: list[str]
    host_ref: str
    last_seen_ms: Annotated[int, Field(ge=0)]
    session_ref: str
    tenant: str


class BusRoster(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    participants: list[BusRosterEntry]


class BusRosterEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    live: bool
    participant: BusParticipant
    principal: str


class ContextFact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    authority: EvidenceClass
    fact_id: str
    object: str
    predicate: str
    schema_version: Annotated[int, Field(ge=0)] | None = None
    source_key: str
    subject: str
    token_estimate: Annotated[int, Field(ge=0)]


class ContextFactsRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_facts_per_node: Annotated[int, Field(ge=0)] | None = None
    node_ids: list[str]
    schema_version: Annotated[int, Field(ge=0)] | None = None
    token_budget: Annotated[int, Field(ge=0)]


class ContextFactsResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    facts: list[ContextFact]
    omitted_count: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0)] | None = None
    token_estimate_total: Annotated[int, Field(ge=0)]


class PolicySourceBind(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approver: str
    component_version: str
    policy_iri: str
    source_digest: str
    source_ref: str
    source_revision: str


class PolicySourceBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approver: str
    bound_at_ms: Annotated[int, Field(ge=0)]
    component_version: str
    policy_iri: str
    source_digest: str
    source_ref: str
    source_revision: str


class FinanceAlertEnvelope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    event_id: str
    kind: FinanceAlertKind
    listing_id: str
    message: str
    occurred_at_unix_nanos: int


class FinanceAlertKind(str, Enum):
    PRICE = "price"
    TREND_FLIP = "trend_flip"
    DCA_DUE = "dca_due"
    MARGIN_THRESHOLD = "margin_threshold"


class MemorySnapshotList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    heads: list[MemorySnapshotHead]
    next_cursor: ListCursor | None = None


class MemorySnapshotRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content: str
    head: MemorySnapshotHead
    search_state: SearchStateEvidence | None = None


class SearchStateEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    constraints_digest: str
    evidence_digest: str
    open_claims_digest: str
    premises: list[str]
    recovered_at_ms: Annotated[int, Field(ge=0)]
    search_run_id: str
    state_revision: Annotated[int, Field(ge=0)]
    transcript_digest: str


class MethodBusHeartbeatParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    now_ms: Annotated[int, Field(ge=0)]
    principal: str | None = None
    session_ref: str


class MethodBusRegisterParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    participant: BusParticipant
    principal: str | None = None


class MethodBusRosterParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    now_ms: Annotated[int, Field(ge=0)]
    tenant: str


class MethodContextFactsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ContextFactsRequest


class MethodFinanceAlertRaiseParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    envelope: FinanceAlertEnvelope


class MethodFinanceFactorRecordParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    factor_ids: list[str]
    forward_returns: list[float]
    provenance_keys: list[list[str]]
    signals: list[list[float]]


class GateReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_digest: str
    evidence_digest: str
    gate_id: str
    gate_revision: int = Field(ge=0)
    pass_fail: bool


class OrderPromoteRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approver: str | None = None
    candidate_revision: int = Field(ge=0)
    expected_promoted_revision: int | None = Field(default=None, ge=0)
    gate_receipts: list[GateReceipt]
    manifest_gate_ids: list[str]
    proposal_id: str
    required_gate_manifest_digest: str
    snapshot_digest: str
    tenant_id: str
    veto_reason: str | None = None


class MethodFinanceOrderPromoteParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: OrderPromoteRequest


class MethodListMemorySnapshotsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    prefix: str


class MethodReadMemorySnapshotParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    doc_id: str
    revision: Annotated[int, Field(ge=0)] | None = None


class MethodSchemaProjectionsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: SchemaProjectionsOp


class SchemaBoundary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    boundary_id: str
    mapping_ref: str
    required_scopes: list[str]
    tables: list[str]


class SchemaProjections(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    boundary_count: Annotated[int, Field(ge=0)] | None = None
    entries: list[SchemaBoundary]


class SchemaProjectionsOpList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["list"]


class SchemaProjectionsOpPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    boundary: SchemaBoundary
    op: Literal["put"]


FinanceReceiptTransitionResult = FinanceReceiptView


FinanceReceiptListResult = FinanceReceiptPage


ListCursor = str


SchemaProjectionsOp = Annotated[
    SchemaProjectionsOpPut | SchemaProjectionsOpList,
    Field(discriminator="op"),
]


class ViewScope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    repository_id: str
    revision: str | None = None


class MethodArchitectureModelExportParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope: str | None = None


class MethodArchitectureViewParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope: ViewScope


class MethodArchitectureModelImportParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    document: str
    expected_version: Annotated[int, Field(ge=0)] | None = None


class MethodReadGraphChangesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str
    limit: Annotated[int, Field(ge=0)]
    table: str | None = None


class MethodReadSpanParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    document_id: str
    line_end: Annotated[int, Field(ge=0)]
    line_start: Annotated[int, Field(ge=0)]
    revision: Annotated[int, Field(ge=0)]


class MethodAtomContextParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query: str
    token_budget: Annotated[int, Field(ge=0)] | None = None


class MethodSourceSyncParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_iri: str
    connection_iri: str
    foreign_execution: ForeignReadExecutionRef
    scope: str | None = None


class EpisodeSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    episode_id: str
    preceding: list[str] = Field(default_factory=list)
    session_id: str | None = None


class MemoryRememberRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    embedding: list[float] = Field(default_factory=list)
    episode: EpisodeSpec | None = None
    record: MemoryRecord


class MemoryExportRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    limit: Annotated[int, Field(ge=0)] | None = None


class MemoryExportManifest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    manifest_digest: str
    record_count: Annotated[int, Field(ge=0)]
    tiers: list[MemoryTier]
    truncated: bool


class MemoryExportResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    manifest: MemoryExportManifest
    records: list[MemoryRecord]
