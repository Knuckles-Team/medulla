# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: cluster calls.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import DecisionPolicyRef, _EgOctets
from ..server_registry import ServerDesiredState, ServerTransport
from .shared_base_1 import GitObjectFormat
from .shared_op import ForeignSourceSpec, Plan


class CatalogListing(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    placements: list[CatalogPlacement]


class CatalogPlacement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    node: Annotated[int, Field(ge=0)] | None = None
    shard: Annotated[int, Field(ge=0)]


class ClusterDiscoverySnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    auth_binding: DiscoveryAuthBinding
    cluster_id: str
    groups: list[ClusterGroup]
    leader: ClusterLeader | None = None
    leaders: list[ClusterLeader]
    membership_epoch: Annotated[int, Field(ge=0)]
    placement_epoch: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0)]
    signature: str


class ClusterGroup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    group_id: Annotated[int, Field(ge=0)]
    leader_id: Annotated[int, Field(ge=0)] | None = None
    members: list[ClusterMember]


class ClusterLeader(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    group_id: Annotated[int, Field(ge=0)]
    node_id: Annotated[int, Field(ge=0)]


class ClusterMember(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    certificate: ClusterMemberCertificate
    client_endpoint: str
    health: str
    member_identity: str
    node_id: Annotated[int, Field(ge=0)]
    role: str
    tls_name: str | None = None


class ClusterMemberCertificate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str | None = None
    not_after_ms: Annotated[int, Field(ge=0)] | None = None
    not_before_ms: Annotated[int, Field(ge=0)] | None = None
    rotation_epoch: Annotated[int, Field(ge=0)]


class DiscoveryAuthBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_digest: str
    principal_digest: str
    tenant_digest: str


class DistResultLabels(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Labels: list[DistResultLabelsBodyItem]


class DistResultScores(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Scores: list[DistResultScoresBodyItem]


class GraphCreated(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    created: str


class GraphDeleted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    deleted: str


class GraphLifecycleHealth(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    all_resident_materializations_valid: bool
    catalog_graphs: Annotated[int, Field(ge=0)]
    complete_graphs: Annotated[int, Field(ge=0)]
    failed_graphs: Annotated[int, Field(ge=0)]
    partial_graphs: Annotated[int, Field(ge=0)]
    resident_graphs: Annotated[int, Field(ge=0)]


class Blocker(BaseModel):
    model_config = ConfigDict(
        extra="forbid", frozen=True, defer_build=True, populate_by_name=True
    )

    graph: str
    reason_code: str
    since_unix_ms: Annotated[int, Field(ge=0)]
    # MEDULLA-CONTRACT-R063: the Rust field is `state_text`; the wire key stays `state`.
    state_text: str = Field(alias="state")
    task: str | None = None


class GraphReadiness(BaseModel):
    model_config = ConfigDict(
        extra="forbid", frozen=True, defer_build=True, populate_by_name=True
    )

    graph: str
    reason_code: str | None = None
    since_unix_ms: Annotated[int, Field(ge=0)]
    # MEDULLA-CONTRACT-R063: the Rust field is `state_text`; the wire key stays `state`.
    state_text: str = Field(alias="state")


class Warmup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    gave_up: Annotated[int, Field(ge=0)]
    name: str
    reason: str | None = None
    since_unix_ms: Annotated[int, Field(ge=0)]
    state: str
    took_ms: Annotated[int, Field(ge=0)] | None = None
    waited_calls: Annotated[int, Field(ge=0)]
    waited_ms: Annotated[int, Field(ge=0)]
    waiting: Annotated[int, Field(ge=0)]


class ReadinessReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blockers: list[Blocker]
    certification_posture: bool = False
    graphs: list[GraphReadiness]
    ready: bool
    warmups: list[Warmup] = Field(default_factory=list)


class IngestMetricSample(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    labels: dict[str, str]
    name: str
    value: float


class IngestWorkerStatusReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    series: list[IngestMetricSample]


class HealthReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    build_profile: str
    graph_lifecycle: GraphLifecycleHealth
    mem_bytes: Annotated[int, Field(ge=0)]
    ops: list[str]
    readiness: ReadinessReport | None = None
    uptime_s: Annotated[int, Field(ge=0)]
    version: str


class MethodDeleteGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeleteGraph"]
    params: MethodDeleteGraphParams


class MethodReshard(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Reshard"]
    params: MethodReshardParams


class MethodCatalogAssign(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CatalogAssign"]
    params: MethodCatalogAssignParams


class MethodCatalogReassign(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CatalogReassign"]
    params: MethodCatalogReassignParams


class MethodCatalogRemove(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CatalogRemove"]
    params: MethodCatalogRemoveParams


class MethodRebalancePlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RebalancePlan"]
    params: MethodRebalancePlanParams


class MethodRebalanceExecute(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RebalanceExecute"]
    params: MethodRebalanceExecuteParams


class MethodRaftAddLearner(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RaftAddLearner"]
    params: MethodRaftAddLearnerParams


class MethodRaftChangeMembership(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RaftChangeMembership"]
    params: MethodRaftChangeMembershipParams


class MethodRegisterServer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RegisterServer"]
    params: MethodRegisterServerParams


class MethodPlacementRoute(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PlacementRoute"]
    params: MethodPlacementRouteParams


class MethodPlacementAdmin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PlacementAdmin"]
    params: MethodPlacementAdminParams


class MethodCancelRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CancelRequest"]
    params: MethodCancelRequestParams


class MethodRegisterForeignSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RegisterForeignSource"]
    params: MethodRegisterForeignSourceParams


class MethodRegisterGraphView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RegisterGraphView"]
    params: MethodRegisterGraphViewParams


class MethodListForeignSources(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ListForeignSources"]
    params: MethodListForeignSourcesParams


class MethodGetForeignSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetForeignSource"]
    params: MethodGetForeignSourceParams


class MethodProbeForeignSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProbeForeignSource"]
    params: MethodProbeForeignSourceParams


class MethodShareForeignSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ShareForeignSource"]
    params: MethodShareForeignSourceParams


class MethodUnshareForeignSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["UnshareForeignSource"]
    params: MethodUnshareForeignSourceParams


class MethodForeignSourceDetach(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ForeignSourceDetach"]
    params: MethodForeignSourceDetachParams


class MethodForeignSourceParity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ForeignSourceParity"]
    params: MethodForeignSourceParityParams


class MethodRegisterUdf(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RegisterUdf"]
    params: MethodRegisterUdfParams


class MethodGetMatView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetMatView"]
    params: MethodGetMatViewParams


class MethodRefreshMatView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RefreshMatView"]
    params: MethodRefreshMatViewParams


class MethodPlanMatViewDefine(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PlanMatViewDefine"]
    params: MethodPlanMatViewDefineParams


class MethodPlanMatViewGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PlanMatViewGet"]
    params: MethodPlanMatViewGetParams


class MethodPlanMatViewRefresh(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PlanMatViewRefresh"]
    params: MethodPlanMatViewRefreshParams


class MethodPlanMatViewDrop(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PlanMatViewDrop"]
    params: MethodPlanMatViewDropParams


class MethodCreateBranch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CreateBranch"]
    params: MethodCreateBranchParams


class MethodBranchDiff(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BranchDiff"]
    params: MethodBranchDiffParams


class MethodBranchMerge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BranchMerge"]
    params: MethodBranchMergeParams


class MethodBranchReadAt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BranchReadAt"]
    params: MethodBranchReadAtParams


class MethodRevertChangeset(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RevertChangeset"]
    params: MethodRevertChangesetParams


class MethodImportGitHistory(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ImportGitHistory"]
    params: MethodImportGitHistoryParams


class MethodBundleExport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BundleExport"]
    params: MethodBundleExportParams


class MethodBundleImport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BundleImport"]
    params: MethodBundleImportParams


class MethodGitExportPack(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GitExportPack"]
    params: MethodGitExportPackParams


class MethodGitRefsList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GitRefsList"]
    params: MethodGitRefsListParams


class MethodSetPathGrant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SetPathGrant"]
    params: MethodSetPathGrantParams


class MethodBisectStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BisectStep"]
    params: MethodBisectStepParams


class MethodReadBlame(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ReadBlame"]
    params: MethodReadBlameParams


class MethodReadPathHistory(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ReadPathHistory"]
    params: MethodReadPathHistoryParams


class MethodListPathGrants(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ListPathGrants"]
    params: MethodListPathGrantsParams


class MethodCancelRequestParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    target_req_id: Annotated[int, Field(ge=0)]


class MethodCatalogAssignParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    node: Annotated[int, Field(ge=0)] | None = None
    shard: Annotated[int, Field(ge=0)]


class MethodCatalogReassignParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    shard: Annotated[int, Field(ge=0)]


class MethodCatalogRemoveParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str


class MethodDeleteGraphParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph_name: str


class MethodGetMatViewParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class MethodPlacementAdminParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: PlacementAdminOp


class MethodPlacementRouteParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: PlacementRouteRequest


class MethodPlanMatViewDefineParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    name: str
    plan: Plan


class MethodPlanMatViewDropParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class MethodPlanMatViewGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class MethodPlanMatViewRefreshParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class MethodRaftAddLearnerParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    addr: str
    group: Annotated[int, Field(ge=0)] | None = None
    node_id: Annotated[int, Field(ge=0)]


class MethodRaftChangeMembershipParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    group: Annotated[int, Field(ge=0)] | None = None
    voters: list[Annotated[int, Field(ge=0)]]


class MethodRebalanceExecuteParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_moves: Annotated[int, Field(ge=0)] | None = None
    tolerance: float | None = None


class MethodRebalancePlanParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_moves: Annotated[int, Field(ge=0)] | None = None
    tolerance: float | None = None


class MethodRefreshMatViewParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class SourceQuota(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_concurrent: int
    max_rows: int
    max_wall_ms: int


class AccelerationPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    freshness_watermark: str | None = None
    hot_subset_predicate: str
    source_supports_copy: bool


class MethodRegisterForeignSourceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    acceleration: AccelerationPolicy | None = None
    name: str
    quota: SourceQuota | None = None
    source: ForeignSourceSpec


class MethodRegisterGraphViewParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    mapping: str
    name: str
    sources: list[ViewSource] = []
    tables: list[str] = []
    view: GraphView


class MethodListForeignSourcesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    pass


class MethodGetForeignSourceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class MethodProbeForeignSourceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class MethodShareForeignSourceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    grantees: list[str]
    name: str


class MethodUnshareForeignSourceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    grantees: list[str]
    name: str


class MethodForeignSourceDetachParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class MethodForeignSourceParityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    sample: int
    tables: list[str]


class MethodRegisterServerParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    desired: ServerDesiredState | None = None
    name: str
    resources_json: str | None = None
    transport: ServerTransport | None = None
    ttl_secs: Annotated[int, Field(ge=0)]
    url: str


class MethodRegisterUdfParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    wasm: _EgOctets


class MethodReshardParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    to_shard: Annotated[int, Field(ge=0)]


class NodeLabelMapping(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    label: str
    mapping_id: str
    ontology_class: str


class RelationshipTypeMapping(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_label: str
    join_condition: str
    join_mapping_ids: list[str]
    rel_type: str
    to_label: str


class GraphView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    mapping_digest: str
    node_labels: list[NodeLabelMapping]
    relationship_types: list[RelationshipTypeMapping]


class ViewSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dsn: str
    name: str
    table: str


class PlacementAdminOpAssign(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    group: Annotated[int, Field(ge=0)]
    operation: Literal["assign"]
    tenant: str


class PlacementAdminOpMove(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operation: Literal["move"]
    range_end: Annotated[int, Field(ge=0)]
    range_start: Annotated[int, Field(ge=0)]
    target: Annotated[int, Field(ge=0)]
    tenant: str


class PlacementAdminOpAbortMove(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    move_id: str
    operation: Literal["abort_move"]


PlacementAdminOp = Annotated[
    PlacementAdminOpAssign | PlacementAdminOpMove | PlacementAdminOpAbortMove,
    Field(discriminator="operation"),
]


class PlacementRouteRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    client_epoch: Annotated[int, Field(ge=0)]
    partition_ref: str
    schema_version: PlacementRouteRequestSchemaVersion
    tenant_ref: str


class PlacementRouteRequestSchemaVersion(str, Enum):
    V_1 = "1"


class PlacementRouteSchemaVersion(str, Enum):
    V_1 = "1"


class PlacementRouteWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    authoritative: bool
    endpoints: list[str]
    epoch: Annotated[int, Field(ge=0)]
    fencing_token: Annotated[int, Field(ge=0)]
    group: Annotated[int, Field(ge=0)]
    leader_ref: str | None = None
    partition_ref: str
    placed: bool
    route_id: str
    schema_version: PlacementRouteSchemaVersion
    stale: bool
    tenant_ref: str


class RebalanceExecution(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    executed: list[ShardReshardReport]


class RebalanceMove(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_shard: Annotated[int, Field(ge=0)]
    graph: str
    to_shard: Annotated[int, Field(ge=0)]


class RebalancePlanReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    moves: list[RebalanceMove]
    shards: list[ShardLoadSummary]


class ShardLoadSummary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graphs: Annotated[int, Field(ge=0)]
    shard: Annotated[int, Field(ge=0)]
    total: Annotated[int, Field(ge=0)]


class ShardReshardReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    audit: Annotated[int, Field(ge=0)]
    delta_edges: Annotated[int, Field(ge=0)]
    delta_nodes: Annotated[int, Field(ge=0)]
    edges: Annotated[int, Field(ge=0)]
    from_shard: Annotated[int, Field(ge=0)]
    graph: str
    ledger: Annotated[int, Field(ge=0)]
    no_op: bool
    nodes: Annotated[int, Field(ge=0)]
    semantic: Annotated[int, Field(ge=0)]
    to_shard: Annotated[int, Field(ge=0)]


DistResult = DistResultScores | DistResultLabels


DistResultLabelsBodyItem = Annotated[tuple[str, int], Field(min_length=2, max_length=2)]


DistResultScoresBodyItem = Annotated[
    tuple[str, float],
    Field(
        min_length=2,
        max_length=2,
    ),
]


class Branch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base_version: Annotated[int, Field(ge=0)]
    created_at: Annotated[int, Field(ge=0)]
    created_by: str
    deleted: bool
    graph: str
    head_commit: str
    name: str
    tenant: str


class MethodCreateBranchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base_engine_version: Annotated[int, Field(ge=0)] | None = None
    graph: str
    name: str
    tenant: str


class WireFeature(str, Enum):
    STARTUP = "startup"
    SIMPLE_QUERY = "simple_query"
    EXTENDED_QUERY = "extended_query"
    PREPARED_STATEMENTS = "prepared_statements"
    COPY_IN = "copy_in"
    COPY_OUT = "copy_out"
    CANCELLATION = "cancellation"
    TLS = "tls"


class IndexKind(str, Enum):
    SECONDARY = "secondary"
    PARTIAL = "partial"
    EXPRESSION = "expression"
    UNIQUE = "unique"


class ConstraintKind(str, Enum):
    UNIQUE = "unique"
    FOREIGN_KEY = "foreign_key"
    CHECK = "check"
    NOT_NULL = "not_null"
    SHACL = "shacl"


class EngineCapabilities(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    compat_matrix_digest: str | None = None
    constraint_kinds: list[ConstraintKind]
    index_kinds: list[IndexKind]
    pitr: bool
    replication: bool
    server_version: str
    wire_features: list[WireFeature]


class MethodBranchDiffParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch: str
    from_version: Annotated[int, Field(ge=0)] | None = Field(default=None)
    graph: str
    offset: Annotated[int, Field(ge=0)] = Field(default=0)
    tenant: str
    to_version: Annotated[int, Field(ge=0)] | None = Field(default=None)


class MethodBranchMergeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    merge_base: str | None = Field(default=None)
    policy: DecisionPolicyRef | None = Field(default=None)
    source: str
    target: str
    tenant: str


class MethodBranchReadAtParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch: str
    engine_version: Annotated[int, Field(ge=0)]
    graph: str
    tenant: str


class MethodSetPathGrantParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: SetPathGrantRequest


class MethodBisectStepParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: BisectStepRequest


class MethodReadBlameParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ReadBlameRequest


class MethodReadPathHistoryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ReadPathHistoryRequest


class MethodRevertChangesetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: RevertChangesetRequest


class MethodImportGitHistoryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ImportGitHistoryRequest


class BundleOnConflict(str, Enum):
    REFUSE = "refuse"
    SKIP = "skip"


class MethodBundleExportParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graphs: list[str]
    include_documents: bool = False
    include_embeddings: bool = False


class MethodBundleImportParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bundle_ref: str
    on_conflict: BundleOnConflict
    target_graph_prefix: str = ""


class MethodGitExportPackParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: GitExportPackRequest


class MethodGitRefsListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: GitRefsListRequest


class GitExportPackRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch: str
    haves: list[str] = Field(default_factory=list)
    repo: str
    wants: list[str]


class GitRefsListRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    repo: str


class ImportGitHistoryRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch: str
    head: str
    object_format: GitObjectFormat
    pack_digest: str
    repo: str


class BisectStepRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bad: str
    branch: str
    gate_id: str
    good: str | None = None
    repo: str


class SetPathGrantRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    prefix: str
    principal: str
    read: bool
    repo: str
    write: bool


class ReadBlameRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch: str
    path: str
    repo: str
    rev: str


class ReadPathHistoryRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch: str
    limit: Annotated[int, Field(ge=0)] = 0
    path: str
    repo: str
    rev: str


class RevertChangesetRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch: str
    changeset: str
    repo: str


class ListPathGrantsRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    principal: str
    repo: str | None = None


class MethodListPathGrantsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ListPathGrantsRequest
