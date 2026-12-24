# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: shared op.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_pred import Pred


class AttributionInputProperty(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Property: AttributionInputPropertyBody


class AttributionInputPropertyBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class AttributionMethodOwen(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Owen: AttributionMethodOwenBody


class AttributionMethodOwenBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    by: str


class AttributionMethodShapleySampled(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ShapleySampled: AttributionMethodShapleySampledBody


class AttributionMethodShapleySampledBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    samples: Annotated[int, Field(ge=0)]
    seed: Annotated[int, Field(ge=0)]


class AttributionValuePercentile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Percentile: AttributionValuePercentileBody


class AttributionValuePercentileBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    p: Annotated[int, Field(ge=0, le=255)]


class CepAttrPredSpecEq(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Eq: CepAttrPredSpecEqBody


class CepAttrPredSpecEqBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    field: str
    value: Any


class CepAttrPredSpecExists(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Exists: CepAttrPredSpecExistsBody


class CepAttrPredSpecExistsBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    field: str


class CepAttrPredSpecGt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Gt: CepAttrPredSpecGtBody


class CepAttrPredSpecGtBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    field: str
    value: float


class CepAttrPredSpecLt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Lt: CepAttrPredSpecLtBody


class CepAttrPredSpecLtBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    field: str
    value: float


class CepMatcherSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    key: str | None = None
    preds: list[CepAttrPredSpec] = Field(default_factory=list)


class CepNodeSpecAbsence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Absence: CepNodeSpecAbsenceBody


class CepNodeSpecAbsenceBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    a: CepMatcherSpec
    b: CepMatcherSpec
    within: Annotated[int, Field(ge=0)]


class CepNodeSpecSequence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Sequence: list[CepMatcherSpec]


class CepNodeSpecWithin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Within: CepNodeSpecWithinBody


class CepNodeSpecWithinBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    pattern: CepNodeSpec
    within: Annotated[int, Field(ge=0)]


class CepPatternSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    pattern: CepNodeSpec
    window: CepWindowSpec


class CepWindowSpecSliding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Sliding: CepWindowSpecSlidingBody


class CepWindowSpecSlidingBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    size: Annotated[int, Field(ge=0)]


class CepWindowSpecTumbling(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Tumbling: CepWindowSpecTumblingBody


class CepWindowSpecTumblingBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    size: Annotated[int, Field(ge=0)]


class CompanyCategory(str, Enum):
    ORGANIZATION = "organization"
    ROLE = "role"
    DATA_ASSET = "data_asset"
    PERMISSION = "permission"
    TIME_SERIES = "time_series"


class DeriveColumn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expr: SeriesExpr
    name: str


class EdgeDir(str, Enum):
    OUT = "Out"
    IN = "In"
    BOTH = "Both"


class ForeignCypherBackend(str, Enum):
    AGE = "Age"


class ForeignOperationCapabilities(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    key_filter_pushdown: bool | None = None
    raw: bool | None = None
    search: SearchIndexCapability | None = None


class ForeignSourceSpecA2a(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    A2a: ForeignSourceSpecA2aBody


class ForeignSourceSpecA2aBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent: str
    capabilities: ForeignOperationCapabilities | None = None
    skill: str


class ForeignSourceSpecApi(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Api: ForeignSourceSpecApiBody


class ForeignSourceSpecApiBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capabilities: ForeignOperationCapabilities | None = None
    operation: str


class ForeignSourceSpecBrainGuarded(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    BrainGuarded: ForeignSourceSpecBrainGuardedBody


class ForeignSourceSpecBrainGuardedBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    endpoint: str
    guard_policy: str
    id_field: str
    query: str
    score_field: str | None = None


class ForeignSourceSpecCypher(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Cypher: ForeignSourceSpecCypherBody


class ForeignSourceSpecCypherBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    backend: ForeignCypherBackend
    endpoint: str
    graph: str
    id_field: str
    query: str
    score_field: str | None = None


class ForeignSourceSpecEventStream(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    EventStream: ForeignSourceSpecEventStreamBody


class ForeignSourceSpecEventStreamBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capabilities: ForeignOperationCapabilities | None = None
    from_ms: Annotated[int, Field(ge=0)] | None = None
    server: str
    to_ms: Annotated[int, Field(ge=0)] | None = None
    tool: str


class ForeignSourceSpecGraphQl(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    GraphQl: ForeignSourceSpecGraphQlBody


class ForeignSourceSpecGraphQlBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capabilities: ForeignOperationCapabilities | None = None
    endpoint: str
    operation: str


class ForeignSourceSpecHttpJson(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    HttpJson: ForeignSourceSpecHttpJsonBody


class ForeignSourceSpecHttpJsonBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    field_map: HttpFieldMap
    json_path: str | None = None
    url: str


class ForeignSourceSpecMcp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Mcp: ForeignSourceSpecMcpBody


class ForeignSourceSpecMcpBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capabilities: ForeignOperationCapabilities | None = None
    server: str
    tool: str


class ForeignSourceSpecNamed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Named: ForeignSourceSpecNamedBody


class ForeignSourceSpecNamedBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class ForeignSourceSpecRemoteEngine(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    RemoteEngine: ForeignSourceSpecRemoteEngineBody


class ForeignSourceSpecRemoteEngineBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context: RequestContextClaims | None = None
    cypher: str | None = None
    endpoint: str
    graph: str
    id_field: str | None = None
    secret: str | None = None
    uql: str | None = None


class ForeignSourceSpecSparkBatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SparkBatch: ForeignSourceSpecSparkBatchBody


class ForeignSourceSpecSparkBatchBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_ref: str
    id_field: str
    score_field: str | None = None


class ForeignSourceSpecSql(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Sql: ForeignSourceSpecSqlBody


class ForeignSourceSpecSqlBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    columns: list[str] = Field(default_factory=list)
    dsn: str
    id_field: str
    query: str
    score_field: str | None = None


class ForeignSourceSpecTrino(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Trino: ForeignSourceSpecTrinoBody


class ForeignSourceSpecTrinoBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    catalog: str
    endpoint: str
    id_field: str
    query: str
    schema_: str = Field(..., alias="schema")
    score_field: str | None = None


class FuseClockTumbling(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    tumbling: FuseClockTumblingBody


class FuseClockTumblingBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    step_ns: int
    width_ns: int


class FuseClockUniform(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    uniform: FuseClockUniformBody


class FuseClockUniformBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_ns: int
    step_ns: int
    to_ns: int


class FuseInterp(str, Enum):
    NEAREST = "nearest"
    LINEAR = "linear"
    ASOF_HOLD = "asof_hold"


class FuseStream(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    interp: FuseInterp
    layer: str


class HttpFieldMap(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    columns: dict[str, str] | None = None
    id: str
    score: str | None = None


class MotifOp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    channel: str
    search: MotifSearch
    seed: Annotated[int, Field(ge=0)] | None = None
    top: Annotated[int, Field(ge=0)]


class MotifSearchDiscord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    discord: MotifSearchDiscordBody


class MotifSearchDiscordBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    length: Annotated[int, Field(ge=0)]


class MotifSearchLike(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    like: MotifSearchLikeBody


class MotifSearchLikeBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    shape: list[float]


class MotifSearchPairs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    pairs: MotifSearchPairsBody


class MotifSearchPairsBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    length: Annotated[int, Field(ge=0)]


class OpAsOf(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    AsOf: OpAsOfBody


class OpAsOfBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    axis: TimeAxis
    ts: float


class OpAttribute(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Attribute: OpAttributeBody


class OpAttributeBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    input: AttributionInput
    method: AttributionMethod
    value: AttributionValue


class OpBeliefAsOf(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    BeliefAsOf: OpBeliefAsOfBody


class OpBeliefAsOfBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ts: float


class OpCep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Cep: OpCepBody


class OpCepBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    pattern: CepPatternSpec


class OpCompanyContextScan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    CompanyContextScan: OpCompanyContextScanBody


class OpCompanyContextScanBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    category: CompanyCategory | None = None


class OpConfidenceOp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ConfidenceOp: dict[str, Any]


class OpContradicts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Contradicts: OpContradictsBody


class OpContradictsBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


# `Op::ContradictsEach` is a unit variant: its serde form is the bare string.
OpContradictsEach = Literal["ContradictsEach"]


class OpDecisionScan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    DecisionScan: OpDecisionScanBody


class OpDecisionScanBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    preds: list[Pred]


class OpDerive(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Derive: OpDeriveBody


class OpDeriveBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    columns: list[DeriveColumn]


class OpEvents(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Events: OpEventsBody


class OpEventsBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    channels: list[str]


class OpEvidenceFor(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    EvidenceFor: OpEvidenceForBody


# `Op::EvidenceForEach` is a unit variant: its serde form is the bare string.
OpEvidenceForEach = Literal["EvidenceForEach"]


class OpEvidenceForBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str


class OpExpand(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Expand: OpExpandBody


class OpExpandBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dir: EdgeDir
    edge_preds: list[Pred]
    max: Annotated[int, Field(ge=0)]
    min: Annotated[int, Field(ge=0)]
    rel: str | None = None


class OpExplainBelief(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ExplainBelief: OpExplainBeliefBody


class OpExplainBeliefBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class OpFilter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Filter: OpFilterBody


class OpFilterBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    preds: list[Pred]


class OpForeign(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Foreign: OpForeignBody


class OpForeignBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class GroupAggFunc(str, Enum):
    COUNT = "count"
    SUM = "sum"
    MIN = "min"
    MAX = "max"
    AVG = "avg"


class GroupAgg(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alias: str | None = None
    field: str | None = None
    func: GroupAggFunc


class OpGroup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Group: OpGroupBody


class OpGroupBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    aggs: list[GroupAgg]
    keys: list[str]


class OrderKey(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    descending: bool | None = None
    field: str


class OpOrder(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Order: OpOrderBody


class OpOrderBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    keys: list[OrderKey]


class OpSkip(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Skip: OpSkipBody


class OpSkipBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n: int


class OpRequireNonEmpty(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    RequireNonEmpty: OpRequireNonEmptyBody


class OpRequireNonEmptyBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: str


class OpForeignScan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ForeignScan: OpForeignScanBody


class OpForeignScanBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    join: bool | None = None
    source: ForeignSourceSpec


class OpFuseRrf(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    FuseRrf: OpFuseRrfBody


class OpFuseRrfBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branches: list[list[Op]]
    k: float


class OpLimit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Limit: OpLimitBody


class OpLimitBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    k: Annotated[int, Field(ge=0)]


class OpMotif(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Motif: OpMotifBody


class OpMotifBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    spec: MotifOp


class OpProbabilistic(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Probabilistic: OpProbabilisticBody


class OpProbabilisticBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query: ProbQuery


class OpProject(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Project: OpProjectBody


class OpProjectBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    channels: list[str]


class OpPropagate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Propagate: OpPropagateBody


class OpPropagateBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    default_transmission: float
    dir: EdgeDir
    edge_preds: list[Pred]
    hops: Annotated[int, Field(ge=0)]
    model: PropagateModel
    rel: str | None = None
    risk_history: RiskHistorySpec | None = None


class LayerWeight(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    layer: str
    weight: float


class RiskHistorySpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dataset: str
    from_ms: int
    layers: list[LayerWeight]
    to_ms: int


class OpRank(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Rank: OpRankBody


class OpRankBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query: list[float]


class OpRankEmbed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    RankEmbed: OpRankEmbedBody


class OpRankEmbedBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    text: str


class OpRankMentions(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    RankMentions: dict[str, Any]


class OpRankMmr(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    RankMmr: OpRankMmrBody


class OpRankMmrBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    k: Annotated[int, Field(ge=0)]
    lambda_: float = Field(..., alias="lambda")


class OpRankNodeDistance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    RankNodeDistance: OpRankNodeDistanceBody


class OpRankNodeDistanceBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    center: str


class OpRankText(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    RankText: OpRankTextBody


class OpRankTextBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query: str


class OpReason(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Reason: OpReasonBody


class OpReasonBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ontology: str | None = None
    target_class: str


class OpReproject(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Reproject: OpReprojectBody


class OpReprojectBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_epsg: Annotated[int, Field(ge=0)] | None = None
    to_epsg: Annotated[int, Field(ge=0)]


class OpScan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Scan: OpScanBody


class OpScanAll(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ScanAll: dict[str, Any]


class OpScanBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    label: str


class OpScanEdges(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ScanEdges: OpScanEdgesBody


class OpScanEdgesBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    preds: list[Pred]
    rel: str | None = None


class OpSensorAlign(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SensorAlign: OpSensorAlignBody


class OpSensorAlignBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    clock: FuseClock
    streams: list[FuseStream]
    tolerance_ns: Annotated[int, Field(ge=0)] | None = None


class OpSensorFuse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SensorFuse: OpSensorFuseBody


class OpSensorFuseBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    streams: list[str]
    tolerance_ns: Annotated[int, Field(ge=0)]


class OpSkill(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Skill: OpSkillBody


class OpSkillBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    spec: SkillOp


class OpSourceReliability(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SourceReliability: OpSourceReliabilityBody


class OpSourceReliabilityBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source_id: str


class OpSparqlBgp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SparqlBgp: OpSparqlBgpBody


class OpSparqlBgpBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query: str
    var: str


class OpSpatialOp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SpatialOp: OpSpatialOpBody


class OpSpatialOpBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: SpatialOpKind


class OpSpatialScan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SpatialScan: OpSpatialScanBody


class OpSpatialScanBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bbox: Annotated[list[float], Field(min_length=4, max_length=4)]
    layer: str


class OpSupportedBy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SupportedBy: OpSupportedByBody


class OpSupportedByBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class OpTensorOp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    TensorOp: OpTensorOpBody


class OpTensorOpBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: TensorOpKind


class OpTensorScan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    TensorScan: OpTensorScanBody


class OpTensorScanBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    layer: str


class OpTraverse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Traverse: OpTraverseBody


class OpTraverseBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max: Annotated[int, Field(ge=0)]
    min: Annotated[int, Field(ge=0)]
    rel: str


class OpTsScan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    TsScan: OpTsScanBody


class OpTsScanBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_: float = Field(..., alias="from")
    series: list[str]
    to: float


class OpUdf(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Udf: OpUdfBody


class OpUdfBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str


class OpUsageScan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    UsageScan: OpUsageScanBody


class OpUsageScanBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    view: UsageView


class OpValidateShape(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ValidateShape: OpValidateShapeBody


class OpValidateShapeBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fail_on_fatal: bool = False
    keep: ShapeKeep
    projection_base: str | None = None
    shape: str
    shapes: str


class OpWindow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Window: OpWindowBody


class OpWindowAgg(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    WindowAgg: OpWindowAggBody


class OpWindowAggBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agg: str
    secs: float


class OpWindowBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    secs: float


class Order(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    price: float
    quantity: float
    side: str
    timestamp: Annotated[int, Field(ge=0)]


class Plan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ops: list[Op]
    report_shortfall: bool | None = None
    scope: PlanScope | None = None


class PlanScope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    tenant: str
    clearance_labels: list[str] = []
    verified: bool = False
    leaves: list[PlanScopeLeaf] = []
    tenant_reach: list[str] = []


class PlanScopeLeaf(str, Enum):
    EDGE = "edge"
    GRAPH = "graph"
    VECTOR = "vector"


class ProbEvidenceSpecBernoulli(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    failures: float
    kind: Literal["bernoulli"]
    successes: float


class ProbEvidenceSpecGaussian(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["gaussian"]
    known_variance: float
    observations: list[float]


ProbEvidenceSpec = Annotated[
    ProbEvidenceSpecBernoulli | ProbEvidenceSpecGaussian,
    Field(discriminator="kind"),
]


class ProbQueryExpectation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["expectation"]


class ProbQueryMarginal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at: float | None = None
    kind: Literal["marginal"]
    label: str | None = None


class ProbQueryConditional(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence: ProbEvidenceSpec
    kind: Literal["conditional"]


class ProbQuerySample(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["sample"]
    seed: Annotated[int, Field(ge=0)]


ProbQuery = Annotated[
    ProbQueryExpectation | ProbQueryMarginal | ProbQueryConditional | ProbQuerySample,
    Field(discriminator="kind"),
]


class PropagateModelCascade(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cascade: PropagateModelCascadeBody


class PropagateModelCascadeBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    samples: Annotated[int, Field(ge=0)]
    seed: Annotated[int, Field(ge=0)]


class RequestContextClaims(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    audience: str
    delegation: list[str]
    delegation_id: str | None = None
    node: str | None = None
    policy_version: str
    principal: str
    priority: str | None = None
    roles: list[str]
    scopes: list[str]
    tenant: str


class ScoreKind(str, Enum):
    BM25 = "bm25"
    COSINE = "cosine"
    OPAQUE = "opaque"


class SearchIndexCapability(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    filters: bool
    full_text: bool
    max_k: Annotated[int, Field(ge=0)]
    score_kind: ScoreKind
    vector: bool


class SeriesExprCall(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Call: SeriesExprCallBody


class SeriesExprCallBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    args: list[SeriesExpr]
    func: SeriesFunc
    params: list[float]


class SeriesExprChannel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Channel: SeriesExprChannelBody


class SeriesExprChannelBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str


class SeriesExprConst(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Const: SeriesExprConstBody


class SeriesExprConstBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    value: float


class SeriesFunc(str, Enum):
    LAG = "lag"
    DIFF = "diff"
    RET = "ret"
    LOGRET = "logret"
    RMEAN = "rmean"
    RSTD = "rstd"
    RSUM = "rsum"
    RMIN = "rmin"
    RMAX = "rmax"
    RRANK = "rrank"
    ZSCORE = "zscore"
    EWMA = "ewma"
    EWMA_HALFLIFE = "ewma_halflife"
    ABS = "abs"
    SIGN = "sign"
    NEG = "neg"
    CLIP = "clip"
    ADD = "add"
    SUB = "sub"
    MUL = "mul"
    DIV = "div"
    RCORR = "rcorr"
    IC = "ic"
    WSUM = "wsum"
    KALMAN = "kalman"
    KBETA = "kbeta"
    GT = "gt"
    LT = "lt"
    GREATEST = "greatest"
    LEAST = "least"
    MPROFILE = "mprofile"


class ShapeKeep(str, Enum):
    CONFORMING = "conforming"
    VIOLATING = "violating"


class SkillOp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature: str
    horizons: list[Annotated[int, Field(ge=0)]]
    outcome: str
    resamples: Annotated[int, Field(ge=0)] | None = None
    seed: Annotated[int, Field(ge=0)] | None = None
    window: Annotated[int, Field(ge=0)]


class SpatialOpKindBuffer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Buffer: SpatialOpKindBufferBody


class SpatialOpKindBufferBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    distance: float


class SpatialOpKindDifference(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Difference: SpatialOpKindDifferenceBody


class SpatialOpKindDifferenceBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    wkt: str


class SpatialOpKindIntersection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Intersection: SpatialOpKindIntersectionBody


class SpatialOpKindIntersectionBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    wkt: str


class SpatialOpKindSimplify(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Simplify: SpatialOpKindSimplifyBody


class SpatialOpKindSimplifyBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    tolerance: float


class SpatialOpKindUnion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Union: SpatialOpKindUnionBody


class SpatialOpKindUnionBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    wkt: str


class UsageView(str, Enum):
    QUERIES = "queries"
    ASSETS = "assets"


class TensorElementwiseOp(str, Enum):
    ADD = "Add"
    SUB = "Sub"
    MUL = "Mul"
    DIV = "Div"


class TensorOpKindElementwise(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Elementwise: TensorOpKindElementwiseBody


class TensorOpKindElementwiseBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: TensorElementwiseOp
    scalar: float


class TensorOpKindReduce(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Reduce: TensorOpKindReduceBody


class TensorOpKindReduceBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    axis: Annotated[int, Field(ge=0)]
    kind: TensorReduceKind


class TensorOpKindSlice(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Slice: TensorOpKindSliceBody


class TensorOpKindSliceBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ranges: list[TensorOpKindSliceBodyRangesItem]


class TensorReduceKind(str, Enum):
    SUM = "Sum"
    MEAN = "Mean"
    MAX = "Max"
    MIN = "Min"


class TimeAxis(str, Enum):
    VALID = "Valid"
    TRANSACTION = "Transaction"


AttributionInput = Literal["Score"] | AttributionInputProperty


AttributionMethod = (
    Literal["Linear"]
    | Literal["Shapley"]
    | AttributionMethodShapleySampled
    | AttributionMethodOwen
)


AttributionValue = (
    str
    | Literal["Sum"]
    | AttributionValuePercentile
    | Literal["Max"]
    | Literal["Mean"]
    | Literal["Min"]
)


CepAttrPredSpec = (
    CepAttrPredSpecEq | CepAttrPredSpecGt | CepAttrPredSpecLt | CepAttrPredSpecExists
)


CepNodeSpec = CepNodeSpecSequence | CepNodeSpecWithin | CepNodeSpecAbsence


CepWindowSpec = CepWindowSpecSliding | CepWindowSpecTumbling


class ForeignSourceSpecSqliteFile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SqliteFile: ForeignSourceSpecSqliteFileBody


class ForeignSourceSpecSqliteFileBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    columns: list[str] = Field(default_factory=list)
    path: str
    table: str


class ForeignSourceSpecMetastoreBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    endpoint: str
    database_filter: str | None = None
    auth_ref: str


class ForeignSourceSpecMetastore(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Metastore: ForeignSourceSpecMetastoreBody


class ForeignSourceSpecWarehouseBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    config: WarehouseSourceConfig
    table: str
    columns: list[str] = Field(default_factory=list)
    id_column: str = ""
    prefer_flight_sql: bool = False
    snapshot_id: int | None = None


class ForeignSourceSpecWarehouse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Warehouse: ForeignSourceSpecWarehouseBody


class ForeignSourceSpecClickHouseBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    host: str
    port: Annotated[int, Field(ge=0, le=65535)]
    database: str
    tls: bool = False
    auth_ref: str | None = None
    table: str
    columns: list[str] = Field(default_factory=list)
    id_column: str = ""
    watermark: str | None = None


class ForeignSourceSpecClickHouse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ClickHouse: ForeignSourceSpecClickHouseBody


ForeignSourceSpec = (
    ForeignSourceSpecRemoteEngine
    | ForeignSourceSpecHttpJson
    | ForeignSourceSpecSql
    | ForeignSourceSpecNamed
    | ForeignSourceSpecTrino
    | ForeignSourceSpecCypher
    | ForeignSourceSpecSparkBatch
    | ForeignSourceSpecApi
    | ForeignSourceSpecMcp
    | ForeignSourceSpecA2a
    | ForeignSourceSpecGraphQl
    | ForeignSourceSpecBrainGuarded
    | ForeignSourceSpecSqliteFile
    | ForeignSourceSpecMetastore
    | ForeignSourceSpecWarehouse
    | ForeignSourceSpecClickHouse
    | ForeignSourceSpecEventStream
)


FuseClock = FuseClockUniform | FuseClockTumbling


MotifSearch = MotifSearchLike | MotifSearchPairs | MotifSearchDiscord


class OpClusterByEmbedding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ClusterByEmbedding: OpClusterByEmbeddingBody


class OpClusterByEmbeddingBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    k: Annotated[int, Field(ge=0)]


class OpDecay(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Decay: OpDecayBody


class OpDecayBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    half_life_secs: float


class OpScoreAtLeast(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ScoreAtLeast: OpScoreAtLeastBody


class OpScoreAtLeastBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    min: float


class OpEvaluateBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    spec: EvaluateOp


class OpEvaluate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Evaluate: OpEvaluateBody


class OpEvaluateRuleBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    spec: EvaluateRuleOp


class OpEvaluateRule(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    EvaluateRule: OpEvaluateRuleBody


Op = (
    OpScan
    | OpScanAll
    | OpFilter
    | OpTraverse
    | OpExpand
    | OpPropagate
    | OpRank
    | OpRankEmbed
    | OpRankNodeDistance
    | OpRankMentions
    | OpRankMmr
    | OpRankText
    | OpFuseRrf
    | OpReason
    | OpSparqlBgp
    | OpValidateShape
    | OpUdf
    | OpForeignScan
    | OpAsOf
    | OpWindow
    | OpWindowAgg
    | OpForeign
    | OpGroup
    | OpOrder
    | OpSkip
    | OpRequireNonEmpty
    | OpSpatialScan
    | OpReproject
    | OpSpatialOp
    | OpTensorScan
    | OpTensorOp
    | OpCep
    | OpSensorFuse
    | OpSensorAlign
    | OpTsScan
    | OpDerive
    | OpSkill
    | OpMotif
    | OpEvents
    | OpProbabilistic
    | OpEvidenceFor
    | OpEvidenceForEach
    | OpContradicts
    | OpContradictsEach
    | OpSupportedBy
    | OpBeliefAsOf
    | OpSourceReliability
    | OpConfidenceOp
    | OpExplainBelief
    | OpAttribute
    | OpDecisionScan
    | OpUsageScan
    | OpCompanyContextScan
    | OpScanEdges
    | OpLimit
    | OpProject
    | OpClusterByEmbedding
    | OpDecay
    | OpScoreAtLeast
    | OpEvaluate
    | OpEvaluateRule
)


PropagateModel = Literal["noisy_or"] | PropagateModelCascade


SeriesExpr = SeriesExprChannel | SeriesExprConst | SeriesExprCall


SpatialOpKind = (
    SpatialOpKindBuffer
    | Literal["ConvexHull"]
    | SpatialOpKindSimplify
    | Literal["Centroid"]
    | SpatialOpKindUnion
    | SpatialOpKindIntersection
    | SpatialOpKindDifference
)


TensorOpKind = TensorOpKindSlice | TensorOpKindReduce | TensorOpKindElementwise


TensorOpKindSliceBodyRangesItemItem0 = Annotated[int, Field(ge=0)]


TensorOpKindSliceBodyRangesItemItem1 = Annotated[int, Field(ge=0)]


TensorOpKindSliceBodyRangesItem = Annotated[
    tuple[TensorOpKindSliceBodyRangesItemItem0, TensorOpKindSliceBodyRangesItemItem1],
    Field(
        min_length=2,
        max_length=2,
    ),
]


class SourceReliabilityAbsent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    state: Literal["absent"]


class SourceReliabilityInsufficientHistory(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    min_support: Annotated[int, Field(ge=0)]
    state: Literal["insufficient_history"]
    trials: Annotated[int, Field(ge=0)]


class SourceReliabilityEstimated(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    lower: float
    mean: float
    state: Literal["estimated"]
    trials: Annotated[int, Field(ge=0)]
    upper: float


SourceReliability = Annotated[
    SourceReliabilityAbsent
    | SourceReliabilityInsufficientHistory
    | SourceReliabilityEstimated,
    Field(discriminator="state"),
]


class WarehouseSourceConfig(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: WarehouseSourceKind | None = None
    fields_: dict[str, str] = Field(..., alias="fields")


class WarehouseSourceKind(str, Enum):
    SNOWFLAKE = "snowflake"
    BIG_QUERY = "big_query"
    DUCK_DB = "duck_db"
    ICEBERG = "iceberg"


class EvaluateOp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kernel: str
    channels: list[str]
    params: list[tuple[str, float]] = Field(default_factory=list)


class EvaluateRuleOp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rule: str
    as_of_ms: int | None = None
    count: Annotated[int, Field(ge=0, le=4294967295)] | None = None
    text: str | None = None
    locale: str | None = None
