# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: ingestion calls.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import ComponentDependency, DecisionPolicyRef, Digest256, _EgOctets
from ..index_repository import ExtractedEdge, ExtractedNode
from .shared_base_1 import EmbeddingSpaceRef
from .shared_bounded import Severity, TriageDecision


class AsrOpTranscribeFile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    TranscribeFile: AsrOpTranscribeFileBody


class AsrOpTranscribeFileBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    audio_wav: _EgOctets
    language: str | None = None
    model_path: str
    model_sha256: str
    translate: bool | None = None
    window_ms: Annotated[int, Field(ge=0)] | None = None
    word_timing: bool | None = None


class MethodVerifyIngestReadback(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["VerifyIngestReadback"]
    params: MethodVerifyIngestReadbackParams


class MethodParseFile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ParseFile"]
    params: MethodParseFileParams


class MethodParseFiles(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ParseFiles"]
    params: MethodParseFilesParams


class MethodObserveScreen(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ObserveScreen"]
    params: MethodObserveScreenParams


class MethodAddEmbedding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AddEmbedding"]
    params: MethodAddEmbeddingParams


class MethodDeclareEmbeddingSpace(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeclareEmbeddingSpace"]
    params: MethodDeclareEmbeddingSpaceParams


class MethodSemanticSearch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SemanticSearch"]
    params: MethodSemanticSearchParams


class MethodDiscover(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Discover"]
    params: MethodDiscoverParams


class MethodAsr(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Asr"]
    params: MethodAsrParams


class MethodTelemetryDerive(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TelemetryDerive"]
    params: MethodTelemetryDeriveParams


class MethodMeasureIngestThroughputParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    corpus: str
    window_end_ms: int = Field(ge=0)


class MethodDataPrepDeclare(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DataPrepDeclare"]
    params: MethodDataPrepDeclareParams


class MethodDataPrepDeclarationRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DataPrepDeclarationRead"]
    params: MethodDataPrepDeclarationReadParams


class MethodOntologySlice(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["OntologySlice"]
    params: MethodOntologySliceParams


class MethodOntologySample(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["OntologySample"]
    params: MethodOntologySampleParams


class MethodExplainFact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ExplainFact"]
    params: MethodExplainFactParams


class MethodQuarantineRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["QuarantineRead"]
    params: MethodQuarantineReadParams


class MethodTranscriptRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TranscriptRead"]
    params: MethodTranscriptReadParams


class MethodDocumentDelete(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DocumentDelete"]
    params: MethodDocumentDeleteParams


class MethodGetTelemetrySnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetTelemetrySnapshot"]
    params: MethodGetTelemetrySnapshotParams


class MethodIncidentCorrelate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IncidentCorrelate"]
    params: MethodIncidentCorrelateParams


class MethodIncidentEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IncidentEvidence"]
    params: MethodIncidentEvidenceParams


class MethodIncidentRecordAnomaly(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IncidentRecordAnomaly"]
    params: MethodIncidentRecordAnomalyParams


class MethodIncidentRelatedClaims(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IncidentRelatedClaims"]
    params: MethodIncidentRelatedClaimsParams


class MethodIncidentSetStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IncidentSetStatus"]
    params: MethodIncidentSetStatusParams


class MethodQualityRulePut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["QualityRulePut"]
    params: MethodQualityRulePutParams


class MethodCredentialReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CredentialReceipt"]
    params: MethodCredentialReceiptParams


class MethodMeasureIngestThroughput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MeasureIngestThroughput"]
    params: MethodMeasureIngestThroughputParams


class MethodMeetingSummaryGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MeetingSummaryGet"]
    params: MethodMeetingSummaryGetParams


class MethodMeetingTranscriptRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MeetingTranscriptRead"]
    params: MethodMeetingTranscriptReadParams


class MethodMeetingSummaryContext(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MeetingSummaryContext"]
    params: MethodMeetingSummaryContextParams


class MethodMeetingTranscriptRevision(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MeetingTranscriptRevision"]
    params: MethodMeetingTranscriptRevisionParams


class CapabilityCohort(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    assets: list[str]
    capability_class: str


class ConsolidationRecommendation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    assets: list[str]
    capability_class: str
    cost_saving: Annotated[int, Field(ge=0)]
    overlap: float
    proposal_only: bool
    score: float
    tenant: str


class DriftValueScored(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    failed: list[str]
    satisfied: list[str]
    score: float
    state: Literal["scored"]


class DriftValueNotApplicable(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    state: Literal["not_applicable"]


class DriftScore(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    asset: str
    score: DriftValue
    standard: str | None = None


class StandardsDriftResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cohorts: list[CapabilityCohort]
    recommendations: list[ConsolidationRecommendation]
    scores: list[DriftScore]


class MethodStandardsDriftParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope: str | None = None
    standard: str | None = None


class MethodStandardsDrift(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StandardsDrift"]
    params: MethodStandardsDriftParams


class MethodRecordRelease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RecordRelease"]
    params: MethodRecordReleaseParams


class MethodRecordGateVerdict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RecordGateVerdict"]
    params: MethodRecordGateVerdictParams


class MethodRecordDeployment(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RecordDeployment"]
    params: MethodRecordDeploymentParams


class MethodDeployRecordPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeployRecordPut"]
    params: MethodDeployRecordPutParams


class MethodDeployRecordGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeployRecordGet"]
    params: MethodDeployRecordGetParams


class MethodDeployRecordList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeployRecordList"]
    params: MethodDeployRecordListParams


class MethodApprovalGateResolve(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ApprovalGateResolve"]
    params: MethodApprovalGateResolveParams


class MethodGoalList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GoalList"]
    params: MethodGoalListParams


class MethodGoalIterations(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GoalIterations"]
    params: MethodGoalIterationsParams


class MethodFileDefect(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FileDefect"]
    params: MethodFileDefectParams


class MethodTransitionDefect(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TransitionDefect"]
    params: MethodTransitionDefectParams


class MethodGetDefect(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetDefect"]
    params: MethodGetDefectParams


class MethodTriageDefect(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TriageDefect"]
    params: MethodTriageDefectParams


class MethodSpecStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SpecStatus"]
    params: MethodSpecStatusParams


class MethodConnectorRuns(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ConnectorRuns"]
    params: MethodConnectorRunsParams


class MethodConnectorRunRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ConnectorRunRecord"]
    params: MethodConnectorRunRecordParams


class MethodConnectorRunGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ConnectorRunGet"]
    params: MethodConnectorRunGetParams


class MethodSourceConnectionGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SourceConnectionGet"]
    params: MethodSourceConnectionGetParams


class MethodSourceConnectionList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SourceConnectionList"]
    params: MethodSourceConnectionListParams


class MethodSourceMappingGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SourceMappingGet"]
    params: MethodSourceMappingGetParams


class MethodSourceMappingControl(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SourceMappingControl"]
    params: MethodSourceMappingControlParams


class MethodAddEmbeddingParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    embedding: list[float]
    node_id: str


class MethodDeclareEmbeddingSpaceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    space: EmbeddingSpaceRef


class MethodAsrParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: AsrOp


class DiscoverMode(str, Enum):
    STANDARD = "standard"
    DEEP = "deep"


class HopFilter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edge_labels: list[str] = Field(default_factory=list)
    graph: str | None = None
    language: str | None = None
    node_labels: list[str] = Field(default_factory=list)


class MethodDiscoverParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_ref: str | None = None
    as_of: int | None = None
    capability: str | None = None
    document_set_ids: list[str] = Field(default_factory=list)
    hop_filter: HopFilter | None = None
    hops: Annotated[int, Field(ge=0)] = Field(default=0)
    k: Annotated[int, Field(ge=0)]
    keywords: list[str]
    mode: DiscoverMode = Field(default=DiscoverMode.STANDARD)
    perspectives: Annotated[int, Field(ge=0)] | None = None
    quality_policy_ref: str | None = None
    query_embedding: list[float]
    query_text: str | None = None
    seed_ids: list[str] = Field(default_factory=list)


class MethodObserveScreenParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    obs_msgpack: _EgOctets


class MethodParseFileParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    file_path: str
    source: _EgOctets


class MethodParseFilesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    files_msgpack: _EgOctets


class MethodSemanticSearchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n_results: Annotated[int, Field(ge=0)]
    query_embedding: list[float]


class MethodTelemetryDeriveParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_ms: Annotated[int, Field(ge=0)]
    policy_msgpack: _EgOctets
    streams: list[str] = Field(default_factory=list)
    to_ms: Annotated[int, Field(ge=0)]


class MethodVerifyIngestReadbackParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: VerifyIngestReadbackRequest


class ParseResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges: list[ExtractedEdge]
    nodes: list[ExtractedNode]
    symbols_extracted: Annotated[int, Field(ge=0)]


class ReadbackExpectation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content_digest: Digest256
    id: str
    revision: Annotated[int, Field(ge=0)]


class ReadbackReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    grant_revision: Annotated[int, Field(ge=0)]
    graph_revision: Annotated[int, Field(ge=0)]
    matched_ids: list[str]
    mismatched_ids: list[str]
    principal: str
    verdict: ReadbackVerdict
    write_receipt_digest: Digest256


class ReadbackVerdict(str, Enum):
    MATCHED = "matched"
    MISMATCHED = "mismatched"


class HydrationRunClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    plan_digest: Digest256
    run_output_digest: Digest256
    workflow_id: str
    workflow_revision: Annotated[int, Field(ge=0)]


class VerifyIngestReadbackRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_graph_revision: Annotated[int, Field(ge=0)]
    hydration_run: HydrationRunClaim | None = None
    results: list[ReadbackExpectation]
    write_receipt_digest: Digest256


class ScreenObservationResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed: bool
    edges: list[ExtractedEdge]
    element_count: Annotated[int, Field(ge=0)]
    frame_id: str
    hash: Annotated[int, Field(ge=0)]
    height: Annotated[int, Field(ge=0)]
    nodes: list[ExtractedNode]
    width: Annotated[int, Field(ge=0)]


class TriageDefectRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of_ms: Annotated[int, Field(ge=0)] | None = None
    culprit: str | None = None
    defect_id: str
    feature_schema: ComponentDependency
    graph: str
    path_owners: list[str] = []
    policy: DecisionPolicyRef
    tenant_id: str


class TriageDefectReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: TriageDecision
    edges_written: Annotated[int, Field(ge=0)]
    record_id: str


class TelemetryDeriveReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    anomalies: Annotated[int, Field(ge=0)]
    edges_written: Annotated[int, Field(ge=0)]
    fact_ids: list[str]
    ignored_metric_samples: Annotated[int, Field(ge=0)]
    incidents: Annotated[int, Field(ge=0)]
    invalid_declarations: Annotated[int, Field(ge=0)]
    nodes_written: Annotated[int, Field(ge=0)]
    observations: Annotated[int, Field(ge=0)]
    signals_read: Annotated[int, Field(ge=0)]
    unresolved: Annotated[int, Field(ge=0)]
    violations: Annotated[int, Field(ge=0)]


AsrOp = AsrOpTranscribeFile


ParseFilesResult = list[ParseResult]


DriftValue = DriftValueScored | DriftValueNotApplicable


SemanticSearchResultValueItem = Annotated[
    tuple[str, float],
    Field(
        min_length=2,
        max_length=2,
    ),
]


SemanticSearchResult = list[SemanticSearchResultValueItem]


class AnomalyReading(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_ms: Annotated[int, Field(ge=0)]
    baseline: float
    entity_ref: str
    observed: float
    signal: str


class DataPrepDeclaration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capability: str
    field_refs: list[str]
    policy_digest: Digest256


class OntologySliceRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_classes: Annotated[int, Field(ge=0)] = 32
    proposal_id: str | None = None
    unit_embedding: list[float] | None = None
    unit_text: str


class SliceClass(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    comment: str | None = None
    description: str
    iri: str
    label: str
    labels: list[str] = Field(default_factory=list)


class SliceProperty(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    allowed_values: list[str] = Field(default_factory=list)
    comment: str | None = None
    datatype: str | None = None
    domains: list[str]
    iri: str
    label: str
    max_count: Annotated[int, Field(ge=0)] | None = None
    min_count: Annotated[int, Field(ge=0)] | None = None
    ranges: list[str]


class OntologySlice(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bypassed: bool
    classes: list[SliceClass]
    properties: list[SliceProperty]
    slice_digest: str = ""


class SampleScope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    container_id: str | None = None
    document_ids: list[str] = Field(default_factory=list)


class OntologySampleRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_documents: Annotated[int, Field(ge=0)] = 20
    max_units: Annotated[int, Field(ge=0)] = 200
    scope: SampleScope
    seed: Annotated[int, Field(ge=0)] = 0


class SampleUnit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    atom_id: str
    document_id: str
    provenance_key: str
    text: str


class SampleStratum(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    chosen: Annotated[int, Field(ge=0)]
    container_id: str
    documents: Annotated[int, Field(ge=0)]
    media_type: str


class OntologySample(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    sample_id: str
    strata: list[SampleStratum]
    units: list[SampleUnit]


class ProposalState(str, Enum):
    DRAFT = "draft"
    ADMITTED = "admitted"


class ProposalRevisionReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base_proposal_id: str
    coverage: float
    failing_check: str | None = None
    proposal_id: str
    redundancy: float
    refusal: str | None = None
    state: ProposalState


class CqVerdictAnswered(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence: list[str]
    rows: list[dict[str, str]]
    verdict: Literal["answered"]


class CqVerdictUnanswerable(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    missing_terms: list[str]
    verdict: Literal["unanswerable"]


class CqVerdictEmpty(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    verdict: Literal["empty"]


class CqVerdictExpectationMissed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rows: list[dict[str, str]]
    verdict: Literal["expectation_missed"]


CqVerdict = Annotated[
    CqVerdictAnswered
    | CqVerdictUnanswerable
    | CqVerdictEmpty
    | CqVerdictExpectationMissed,
    Field(discriminator="verdict"),
]


class CqResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph_version: Annotated[int, Field(ge=0)]
    query_digest: str = ""
    question_id: str
    verdict: CqVerdict


class CompetencyCheckReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    proposal_id: str
    results: list[CqResult]
    sample_id: str


class ExplainFactRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_depth: Annotated[int, Field(ge=0)] = 8
    object: str
    predicate: str
    subject: str


class DataPrepDeclarationReadRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capability: str
    tenant: str


class DataPrepDeclarationView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content_digest: Digest256 | None = None
    declaration: DataPrepDeclaration | None = None


class DataPrepDeclareReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content_digest: Digest256 | None = None
    refusal_code: str | None = None
    refused: Annotated[int, Field(ge=0)] = 0
    unchanged: Annotated[int, Field(ge=0)]
    written: Annotated[int, Field(ge=0)]


class DataPrepDeclareRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    payload: Any
    tenant: str


class DocumentDeleteReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges_deleted: Annotated[int, Field(ge=0)]
    nodes_deleted: Annotated[int, Field(ge=0)]
    orphan_report: DocumentOrphanReport
    plan_digest: str
    tenant: str


class DocumentOrphanReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges_left: Annotated[int, Field(ge=0)]
    graph_rows_left: Annotated[int, Field(ge=0)]


class DocumentDeleteRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    document_id: str
    max_nodes: Annotated[int, Field(ge=0)] | None = None
    tenant: str


class IncidentRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence: list[AnomalyReading]
    id: str
    opened_at_ms: Annotated[int, Field(ge=0)]
    severity: IncidentSeverity
    signature_digest: str
    status: IncidentStatus
    status_history: list[IncidentStatus]
    tenant: str


class IncidentRelatedClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str
    entity_ref: str
    properties: Any


class IncidentSeverity(str, Enum):
    LOW = "low"
    MEDIUM = "medium"
    HIGH = "high"


class IncidentStatus(str, Enum):
    OPEN = "open"
    ACKNOWLEDGED = "acknowledged"
    RESOLVED = "resolved"
    CLOSED = "closed"


class IncidentWriteReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    incident_ids: list[str]
    nodes_written: Annotated[int, Field(ge=0)]


class QualityDimension(str, Enum):
    COMPLETENESS = "completeness"
    UNIQUENESS = "uniqueness"
    VALIDITY = "validity"
    CONSISTENCY = "consistency"
    FRESHNESS = "freshness"
    ACCURACY = "accuracy"


class QualitySeverity(str, Enum):
    INFO = "info"
    WARNING = "warning"
    CRITICAL = "critical"


class QualityRule(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dimension: QualityDimension
    expression: str
    id: str
    severity: QualitySeverity
    target: str
    threshold: float


class RuleStateProposed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    state: Literal["proposed"]


class RuleStateApproved(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approver: str
    state: Literal["approved"]


class QualityRuleReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str
    rule_id: str
    state: RuleStateProposed | RuleStateApproved


class ChangeRequestState(str, Enum):
    OPEN = "open"
    APPROVED = "approved"
    REJECTED = "rejected"
    APPLIED = "applied"


class ChangeRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    target: str
    proposed_digest: str
    state: ChangeRequestState
    reviewers: list[str]


class Certification(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    asset: str
    level: str
    by: str
    expires_at: Annotated[int, Field(ge=0)]


class StewardshipReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    change_request: ChangeRequest | None = None
    certification: Certification | None = None
    owners: list[str]
    stewards: list[str]


class MeetingSummaryCommitReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    citation_count: Annotated[int, Field(ge=0)]
    claim_count: Annotated[int, Field(ge=0)]
    summary_id: str
    transcript_digest: str


class MeetingSummaryContext(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    citations: list[str]
    context_digest: str
    meeting_id: str
    policy_revision: str
    spans: list[SummarySpan]
    transcript_digest: str


class MeetingSummaryContextRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admission: SummaryAdmissionRef | None = None
    meeting_id: str
    policy: MeetingSummaryLimitPolicy
    segments: list[SummarySegmentText]
    transcript_digest: str


class MeetingSummaryLimitPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_segment_bytes: Annotated[int, Field(ge=0)]
    max_spans: Annotated[int, Field(ge=0)]
    max_tokens: Annotated[int, Field(ge=0)]


class MeetingTranscriptRevision(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base_revision: Annotated[int, Field(ge=0)]
    end_ms: Annotated[int, Field(ge=0)]
    finalization_digest: str | None = None
    idempotency_key: str
    meeting_id: str
    monotonic_event_sequence: Annotated[int, Field(ge=0)]
    new_revision: Annotated[int, Field(ge=0)]
    op: TranscriptRevisionOp
    ordered_segment_ids: list[str]
    provenance_ref: str
    speaker_ref: str | None = None
    start_ms: Annotated[int, Field(ge=0)]
    text_digest: str


class MeetingTranscriptReadRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after_seq: Annotated[int, Field(ge=0)] | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    meeting_id: str


class TranscriptEventRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    finalization_digest: str | None = None
    op: TranscriptRevisionOp | None = None
    revision: Annotated[int, Field(ge=0)]
    segment_ids: list[str] = Field(default_factory=list)
    sequence: Annotated[int, Field(ge=0)]
    text_digest: str


class MeetingTranscriptReadAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_revision: Annotated[int, Field(ge=0)]
    events: list[TranscriptEventRecord]
    finalization_digest: str | None = None
    last_sequence: Annotated[int, Field(ge=0)]
    meeting_id: str
    next_seq: Annotated[int, Field(ge=0)] | None = None
    segment_digests: dict[str, str] = Field(default_factory=dict)
    transcript_revision: Annotated[int, Field(ge=0)]


class MeetingSummaryGetRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    meeting_id: str
    summary_id: str | None = None


class MeetingTranscriptRevisionReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    finalization_digest: str | None = None
    meeting_id: str
    replayed: bool
    revision: Annotated[int, Field(ge=0)]


class MethodDataPrepDeclarationReadParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DataPrepDeclarationReadRequest


class MethodOntologySliceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: OntologySliceRequest


class MethodOntologySampleParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: OntologySampleRequest


class MethodExplainFactParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ExplainFactRequest


class MethodQuarantineReadParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str
    connector: str
    stream: str


class MethodTranscriptReadParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after_sequence: Annotated[int, Field(ge=0)] | None = None
    connector: str
    limit: Annotated[int, Field(ge=0)] | None = None
    session_id: str
    stream: str


class MethodDataPrepDeclareParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DataPrepDeclareRequest


class MethodDocumentDeleteParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DocumentDeleteRequest


class MethodGetTelemetrySnapshotParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    tenant: str


class MethodIncidentCorrelateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    anomalies: list[AnomalyReading]
    window_ms: Annotated[int, Field(ge=0)]


class MethodIncidentEvidenceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    incident_id: str


class MethodIncidentRecordAnomalyParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    anomaly: AnomalyReading
    window_ms: Annotated[int, Field(ge=0)]


class MethodIncidentRelatedClaimsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    incident_id: str
    limit: Annotated[int, Field(ge=0)] | None = None


class MethodIncidentSetStatusParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    incident_id: str
    status: IncidentStatus


class MethodQualityRulePutParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rule: QualityRule


class CredentialReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_ms: Annotated[int, Field(ge=0)]
    binding_digest: str
    client: str
    connector: str
    operation: str
    outcome: str
    resource: str
    tenant: str


class CredentialReceiptOpRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["record"]
    receipt: CredentialReceipt


CredentialReceiptOp = Annotated[CredentialReceiptOpRecord, Field(discriminator="op")]


class CredentialReceiptRecorded(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    receipt_id: str


class MethodCredentialReceiptParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: CredentialReceiptOp


class MethodMeetingSummaryGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: MeetingSummaryGetRequest


class MethodMeetingTranscriptReadParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: MeetingTranscriptReadRequest


class MethodMeetingSummaryContextParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: MeetingSummaryContextRequest


class MethodMeetingTranscriptRevisionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: MeetingTranscriptRevision


class SummaryAdmissionRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admission_digest: str
    model: str
    policy_revision: str
    provider: str


class SummarySegmentText(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    segment_id: str
    text: str


class SummarySpan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    segment_id: str
    span_id: str
    text: str


class TranscriptRevisionOp(str, Enum):
    APPEND = "append"
    CORRECT = "correct"
    DELETE_SEGMENT = "delete_segment"
    FINALIZE = "finalize"


GetTelemetrySnapshotResult = dict[str, float]


IncidentRelatedClaimsResult = list[IncidentRelatedClaim]


class DeploymentInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    environment: str
    finished_at: Annotated[int, Field(ge=0)]
    image_digest: str
    outcome: DeploymentOutcome
    started_at: Annotated[int, Field(ge=0)]
    workload: str


class DeploymentOutcome(str, Enum):
    SUCCEEDED = "succeeded"
    FAILED = "failed"
    ROLLED_BACK = "rolled_back"
    UNATTRIBUTED = "unattributed"


class DeployNodeResult(str, Enum):
    SUCCEEDED = "succeeded"
    FAILED = "failed"
    SKIPPED = "skipped"
    ROLLED_BACK = "rolled_back"


class DeployNodeOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: str | None = None
    node: str
    outcome: DeployNodeResult


class DeployRecordInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approver: str | None = None
    finished_at_ms: Annotated[int, Field(ge=0)] | None = None
    image_digests: list[str]
    nodes: list[DeployNodeOutcome]
    plan_digest: str
    started_at_ms: Annotated[int, Field(ge=0)] | None = None
    target: str


class DeployRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str
    recorded_at_ms: Annotated[int, Field(ge=0)]
    record: DeployRecordInput
    seal: str


class DeployRecordReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str
    node_id: str
    plan_digest: str
    recorded_at_ms: Annotated[int, Field(ge=0)]
    replayed: bool
    seal: str


class DeployRecordSummary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str
    all_succeeded: bool
    node_count: Annotated[int, Field(ge=0)]
    plan_digest: str
    recorded_at_ms: Annotated[int, Field(ge=0)]
    target: str


class DeployRecordPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    next_cursor: str | None = None
    records: list[DeployRecordSummary]


class ApprovalGate(str, Enum):
    NONE = "none"
    SINGLE = "single"
    TWO_PERSON = "two_person"
    UNRESOLVED = "unresolved"


class GateClass(str, Enum):
    LEGAL_FILING = "legal_filing"
    MONEY_MOVEMENT = "money_movement"
    PUBLISHING = "publishing"
    PRODUCTION_QA = "production_qa"


class ApprovalGateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    amount_minor: Annotated[int, Field(ge=0)] | None = None
    currency: str | None = None
    operation: str


class ApprovalGateAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approver_roles: list[str]
    expires_after_ms: Annotated[int, Field(ge=0)] | None = None
    gate: ApprovalGate
    gate_class: GateClass | None = None
    operation: str
    policy_digest: str
    rule_ids: list[str]


class GoalState(str, Enum):
    QUEUED = "queued"
    RUNNING = "running"
    SUCCEEDED = "succeeded"
    FAILED = "failed"
    CANCELLED = "cancelled"


class IterationOutcome(str, Enum):
    RUNNING = "running"
    SUCCEEDED = "succeeded"
    FAILED = "failed"
    CANCELLED = "cancelled"


class AgentGoal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    created_ms: Annotated[int, Field(ge=0)]
    goal_id: str
    run_id: str | None = None
    state: GoalState
    tenant_id: str
    title: str


class GoalIteration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ended_ms: Annotated[int, Field(ge=0)] | None = None
    goal_id: str
    iteration: Annotated[int, Field(ge=0)]
    outcome: IterationOutcome
    run_id: str
    started_ms: Annotated[int, Field(ge=0)]


class GoalControlReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    goal_id: str
    iteration: Annotated[int, Field(ge=0)] | None = None
    replayed: bool
    run_id: str | None = None
    state: GoalState


class GoalPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    goals: list[AgentGoal]
    next_cursor: str | None = None


class GoalIterations(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    iterations: list[GoalIteration]


class RunState(str, Enum):
    RUNNING = "running"
    SUCCEEDED = "succeeded"
    FAILED = "failed"
    CANCELLED = "cancelled"


class ConnectorRunInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connection_id: str
    counts: dict[str, Annotated[int, Field(ge=0)]] = Field(default_factory=dict)
    run_id: str
    state: RunState


class ConnectorRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connection_id: str
    counts: dict[str, Annotated[int, Field(ge=0)]] = Field(default_factory=dict)
    finished_ms: Annotated[int, Field(ge=0)] | None = None
    run_id: str
    started_ms: Annotated[int, Field(ge=0)]
    state: RunState


class ConnectorRunReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    finished_ms: Annotated[int, Field(ge=0)] | None = None
    node_id: str
    replayed: bool
    run_id: str
    started_ms: Annotated[int, Field(ge=0)]
    state: RunState


class ConnectorRunPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    next_cursor: str | None = None
    runs: list[ConnectorRun]


class SourceConnectionReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connection_id: str
    deleted: bool
    replayed: bool


class MappingState(str, Enum):
    PROPOSED = "proposed"
    APPROVED = "approved"


class SourceMapping(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connection_id: str
    digest: str
    mapping: dict[str, Any]
    state: MappingState


class SourceMappingOpPropose(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connection_id: str
    mapping: dict[str, Any]
    operation: Literal["propose"]


class SourceMappingOpApprove(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connection_id: str
    mapping_digest: str
    operation: Literal["approve"]


SourceMappingOp = Annotated[
    SourceMappingOpPropose | SourceMappingOpApprove,
    Field(discriminator="operation"),
]


class SourceMappingOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    mapping: dict[str, Any]
    replayed: bool
    state: MappingState


class MethodRecordDeploymentParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    deployment: DeploymentInput


class MethodDeployRecordPutParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record: DeployRecordInput


class MethodDeployRecordGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    plan_digest: str


class MethodDeployRecordListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None


class MethodApprovalGateResolveParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ApprovalGateRequest


class MethodGoalListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None


class MethodGoalIterationsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    goal_id: str


class DefectIntake(str, Enum):
    GATE_FAILURE = "gate_failure"
    RUN_FAILURE = "run_failure"
    INCIDENT = "incident"
    CONNECTOR_ISSUE = "connector_issue"
    DIRECT = "direct"


class DefectStatus(str, Enum):
    NEW = "new"
    TRIAGED = "triaged"
    FIXING = "fixing"
    FIXED = "fixed"
    VERIFIED = "verified"
    CLOSED = "closed"
    REJECTED = "rejected"


class DefectFileOutcome(str, Enum):
    CREATED = "created"
    ABSORBED = "absorbed"
    REOPENED = "reopened"


class Symptom(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    intake: DefectIntake
    observed_at: Annotated[int, Field(ge=0)]
    source_record_id: str
    text: str


class Defect(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    created_at: Annotated[int, Field(ge=0)]
    id: str
    intake: DefectIntake
    repo: str
    severity: Severity
    signature_digest: str
    status: DefectStatus
    symptoms: list[Symptom]
    title: str


class FileDefectRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    intake: DefectIntake
    observed_at: Annotated[int, Field(ge=0)]
    repo: str
    severity: Severity | None = None
    source_record_id: str
    text: str
    title: str


class FileDefectReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    defect_id: str
    node_id: str
    outcome: DefectFileOutcome
    status: DefectStatus
    symptoms: Annotated[int, Field(ge=0)]


class TransitionDefectRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    defect_id: str
    fix_changeset: str | None = None
    gate_id: str | None = None
    reason: str | None = None
    repo: str
    to: DefectStatus


class TransitionDefectReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_: DefectStatus = Field(..., alias="from")
    node_id: str
    to: DefectStatus


class GetDefectRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    defect_id: str
    repo: str


class GetDefectReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    defect: Defect
    fix_changeset: str | None = None
    node_id: str


class SpecState(str, Enum):
    SPECIFIED = "SPECIFIED"
    LANDED = "LANDED"
    VERIFIED = "VERIFIED"


class SpecRowState(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    landed_by: list[str]
    state: SpecState
    verified_by: list[str]
    withdrawn: bool


class SpecStatusAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    repo: str
    rev: str
    rows: list[SpecRowState]


class MethodFileDefectParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: FileDefectRequest


class MethodTransitionDefectParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: TransitionDefectRequest


class MethodGetDefectParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: GetDefectRequest


class MethodTriageDefectParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: TriageDefectRequest


class MethodSpecStatusParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    repo: str
    rev: str
    spec_id: str | None = None


class MethodConnectorRunsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connection_id: str | None = None
    cursor: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    state: RunState | None = None


class MethodConnectorRunRecordParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    run: ConnectorRunInput


class MethodConnectorRunGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    run_id: str


class MethodSourceConnectionGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connection_id: str


class MethodSourceConnectionListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None


class MethodSourceMappingGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connection_id: str


class MethodSourceMappingControlParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: SourceMappingOp


class MethodRecordGateVerdictParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changeset: str
    branch: str
    gate_id: str
    input_digest: str
    verdict: Literal["pass", "fail"]
    evidence_digest: str
    duration_ms: int


class MethodRecordReleaseParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    release: Release


class Release(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_digests: list[str]
    changeset_head: str
    git_ref: str
    published_at: Annotated[int, Field(ge=0)]
    repo: str
    version: str
