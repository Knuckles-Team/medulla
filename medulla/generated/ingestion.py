# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Generated ingestion engine-contract client surface."""

from __future__ import annotations

from typing import TYPE_CHECKING, Any

from pydantic import BaseModel, ConfigDict, TypeAdapter

from ._runtime import (
    OpaqueResult,
    contract_decoder,
    contract_sender,
    decode_result,
    expect_string,
    models,
)
from ._shared import _EgOctets
from .index_repository import (
    IndexRepositoryScope,
    IndexResult,
)
from .source_ingestion import (
    QuarantineReadView,
    SourceIngestionAccepted,
    SourceIngestionOutcome,
    SourceIngestionQuarantined,
    SourceIngestionRequest,
    SourceIngestStatus,
    TranscriptReadView,
)

if TYPE_CHECKING:
    from . import models as _models

    EnrichDocumentRequest = _models.MethodEnrichDocumentParams
    TelemetryDeriveRequest = _models.MethodTelemetryDeriveParams
    ServedModalityRequest = _models.MethodServedModalityParams
    ParseFileRequest = _models.MethodParseFileParams
    ParseFilesRequest = _models.MethodParseFilesParams
    ObserveScreenRequest = _models.MethodObserveScreenParams
    AddEmbeddingRequest = _models.MethodAddEmbeddingParams
    DeclareEmbeddingSpaceRequest = _models.MethodDeclareEmbeddingSpaceParams
    SemanticIndexRequest = _models.MethodSemanticIndexParams
    SemanticSearchRequest = _models.MethodSemanticSearchParams
    DiscoverRequest = _models.MethodDiscoverParams
    QuantumRequest = _models.MethodQuantumParams
    AsrRequest = _models.MethodAsrParams
    VizRequest = _models.MethodVizParams


class SourceIngestRequest(BaseModel):
    """Validate one engine-contract request body.

    Method:
        SourceIngest
    Request schema:
        contract/schemas/method.request.json
        #/methods/SourceIngest
    """

    model_config = ConfigDict(extra="forbid")

    full: bool = False
    request: SourceIngestionRequest


async def send_source_ingest(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> SourceIngestionAccepted | SourceIngestionQuarantined:
    """Send one engine-contract request.

    Method:
        SourceIngest
    Authorization:
        source:ingest
    Durability:
        GraphRedb
    Replay:
        OperationIdentity
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/SourceIngest
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CONFLICT
        - IDEMPOTENCY_CONFLICT
        - REDIRECTED
        - READ_ONLY
    """
    SourceIngestRequest.model_validate(params or {})
    payload = await client._send(
        "SourceIngest",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return TypeAdapter(SourceIngestionOutcome).validate_python(payload)


class SourceIngestStatusRequest(BaseModel):
    """Validate one engine-contract request body.

    Method:
        SourceIngestStatus
    Request schema:
        contract/schemas/method.request.json
        #/methods/SourceIngestStatus
    """

    model_config = ConfigDict(extra="forbid")

    connector: str
    stream: str


async def send_source_ingest_status(
    client: Any,
    request: SourceIngestStatusRequest,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> SourceIngestStatus:
    """Send one engine-contract request.

    Method:
        SourceIngestStatus
    Authorization:
        source:ingest
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/SourceIngestStatus
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    request = SourceIngestStatusRequest.model_validate(request)
    params = request.model_dump(
        mode="json", by_alias=True, exclude_unset=True, exclude_none=True
    )
    payload = await client._send(
        "SourceIngestStatus",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return SourceIngestStatus.model_validate(payload)


async def send_enrich_document(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        EnrichDocument
    Authorization:
        source:ingest
    Durability:
        GraphRedb
    Replay:
        OperationIdentity
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/EnrichDocument
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CONFLICT
        - IDEMPOTENCY_CONFLICT
        - REDIRECTED
        - READ_ONLY
    """
    models().MethodEnrichDocumentParams.model_validate(params or {})
    payload = await client._send(
        "EnrichDocument",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("EnrichDocument", payload)


def decode_enrich_document(result: OpaqueResult) -> _models.EnrichDocumentReceipt:
    """Validate this method's result against its contract model."""
    return decode_result("EnrichDocument", models().EnrichDocumentReceipt, result)


async def send_telemetry_derive(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        TelemetryDerive
    Authorization:
        telemetry:derive
    Durability:
        GraphRedb
    Replay:
        OperationIdentity
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/TelemetryDerive
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CONFLICT
        - IDEMPOTENCY_CONFLICT
        - REDIRECTED
        - READ_ONLY
    """
    models().MethodTelemetryDeriveParams.model_validate(params or {})
    payload = await client._send(
        "TelemetryDerive",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("TelemetryDerive", payload)


def decode_telemetry_derive(result: OpaqueResult) -> _models.TelemetryDeriveReceipt:
    """Validate this method's result against its contract model."""
    return decode_result("TelemetryDerive", models().TelemetryDeriveReceipt, result)


async def send_served_modality(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ServedModality
    Authorization:
        modality:write
    Durability:
        GraphRedb
    Replay:
        OperationIdentity
    Result:
        one declared body per request op
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/ServedModality
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CONFLICT
        - IDEMPOTENCY_CONFLICT
        - REDIRECTED
        - READ_ONLY
    """
    models().MethodServedModalityParams.model_validate(params or {})
    payload = await client._send(
        "ServedModality",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ServedModality", payload)


async def send_parse_file(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ParseFile
    Authorization:
        compute:parse
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Json
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/ParseFile
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodParseFileParams.model_validate(params or {})
    payload = await client._send(
        "ParseFile",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ParseFile", payload)


def decode_parse_file(result: OpaqueResult) -> _models.ParseResult:
    """Validate this method's result against its contract model."""
    return decode_result("ParseFile", models().ParseResult, result)


async def send_parse_files(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ParseFiles
    Authorization:
        compute:parse
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Json
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/ParseFiles
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodParseFilesParams.model_validate(params or {})
    payload = await client._send(
        "ParseFiles",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ParseFiles", payload)


def decode_parse_files(result: OpaqueResult) -> _models.ParseFilesResult:
    """Validate this method's result against its contract model."""
    return decode_result("ParseFiles", models().ParseFilesResult, result)


class IndexRepositoryRequest(BaseModel):
    """Validate one engine-contract request body.

    Method:
        IndexRepository
    Request schema:
        contract/schemas/method.request.json
        #/methods/IndexRepository
    """

    model_config = ConfigDict(extra="forbid")

    files_msgpack: _EgOctets
    scope: IndexRepositoryScope | None = None


async def send_index_repository(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> IndexResult:
    """Send one engine-contract request.

    Method:
        IndexRepository
    Authorization:
        source:ingest
    Durability:
        GraphRedb
    Replay:
        OperationIdentity
    Result:
        ResultPayload::Json
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/IndexRepository
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CONFLICT
        - IDEMPOTENCY_CONFLICT
        - REDIRECTED
        - READ_ONLY
    """
    IndexRepositoryRequest.model_validate(params or {})
    payload = await client._send(
        "IndexRepository",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return IndexResult.model_validate(payload)


async def send_observe_screen(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ObserveScreen
    Authorization:
        compute:vision
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Json
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/ObserveScreen
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodObserveScreenParams.model_validate(params or {})
    payload = await client._send(
        "ObserveScreen",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ObserveScreen", payload)


def decode_observe_screen(result: OpaqueResult) -> _models.ScreenObservationResult:
    """Validate this method's result against its contract model."""
    return decode_result("ObserveScreen", models().ScreenObservationResult, result)


async def send_add_embedding(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> str:
    """Send one engine-contract request.

    Method:
        AddEmbedding
    Authorization:
        node:write
    Durability:
        GraphRedb
    Replay:
        OperationIdentity
    Result:
        ResultPayload::String
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/AddEmbedding
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CONFLICT
        - IDEMPOTENCY_CONFLICT
        - REDIRECTED
        - READ_ONLY
    """
    models().MethodAddEmbeddingParams.model_validate(params or {})
    payload = await client._send(
        "AddEmbedding",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return expect_string("AddEmbedding", payload)


async def send_declare_embedding_space(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> str:
    """Send one engine-contract request.

    Method:
        DeclareEmbeddingSpace
    Authorization:
        node:write
    Durability:
        GraphRedb
    Replay:
        OperationIdentity
    Result:
        ResultPayload::String
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/DeclareEmbeddingSpace
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CONFLICT
        - IDEMPOTENCY_CONFLICT
        - REDIRECTED
        - READ_ONLY
    """
    models().MethodDeclareEmbeddingSpaceParams.model_validate(params or {})
    payload = await client._send(
        "DeclareEmbeddingSpace",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return expect_string("DeclareEmbeddingSpace", payload)


async def send_semantic_index(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        SemanticIndex
    Authorization:
        semantic:binding-write
    Durability:
        SemanticIndexRedb
    Replay:
        OperationIdentity
    Result:
        one declared body per request op
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/SemanticIndex
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CONFLICT
        - IDEMPOTENCY_CONFLICT
        - REDIRECTED
        - READ_ONLY
    """
    models().MethodSemanticIndexParams.model_validate(params or {})
    payload = await client._send(
        "SemanticIndex",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("SemanticIndex", payload)


async def send_semantic_search(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        SemanticSearch
    Authorization:
        compute:semantic
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/SemanticSearch
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodSemanticSearchParams.model_validate(params or {})
    payload = await client._send(
        "SemanticSearch",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("SemanticSearch", payload)


def decode_semantic_search(result: OpaqueResult) -> _models.SemanticSearchResult:
    """Validate this method's result against its contract model."""
    return decode_result("SemanticSearch", models().SemanticSearchResult, result)


async def send_discover(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        Discover
    Authorization:
        compute:semantic
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Json
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/Discover
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodDiscoverParams.model_validate(params or {})
    payload = await client._send(
        "Discover",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("Discover", payload)


def decode_discover(result: OpaqueResult) -> _models.DiscoverResult:
    """Validate this method's result against its contract model."""
    return decode_result("Discover", models().DiscoverResult, result)


async def send_quantum(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        Quantum
    Authorization:
        quantum:run
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        one declared body per request op
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/Quantum
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodQuantumParams.model_validate(params or {})
    payload = await client._send(
        "Quantum",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("Quantum", payload)


async def send_asr(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        Asr
    Authorization:
        asr:transcribe
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        one declared body per request op
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/Asr
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodAsrParams.model_validate(params or {})
    payload = await client._send(
        "Asr",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("Asr", payload)


async def send_viz(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        Viz
    Authorization:
        viz:render
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        one declared body per request op
    Result schema:
        contract/schemas/result.ingestion.json
        #/methods/Viz
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodVizParams.model_validate(params or {})
    payload = await client._send(
        "Viz",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("Viz", payload)


# Methods whose `{Id}Request` resolves to `models.Method{Id}Params` (EH-192).
_REQUEST_METHODS = frozenset(
    {
        "EnrichDocument",
        "TelemetryDerive",
        "ServedModality",
        "ParseFile",
        "ParseFiles",
        "ObserveScreen",
        "AddEmbedding",
        "DeclareEmbeddingSpace",
        "SemanticIndex",
        "SemanticSearch",
        "Discover",
        "Quantum",
        "Asr",
        "Viz",
    }
)


def __getattr__(name: str) -> Any:
    """Resolve a ``{Id}Request`` name to its generated model on first use."""
    method = name.removesuffix("Request")
    if name == method or method not in _REQUEST_METHODS:
        raise AttributeError(f"module {__name__!r} has no attribute {name!r}")
    return getattr(models(), f"Method{method}Params")


# Contract rows sent through the shared runtime sender (mirror the Rust serde types).
send_data_prep_declare = contract_sender(
    "DataPrepDeclare", "MethodDataPrepDeclareParams"
)
decode_data_prep_declare = contract_decoder("DataPrepDeclare", "DataPrepDeclareReceipt")
send_data_prep_declaration_read = contract_sender(
    "DataPrepDeclarationRead", "MethodDataPrepDeclarationReadParams"
)
decode_data_prep_declaration_read = contract_decoder(
    "DataPrepDeclarationRead", "DataPrepDeclarationView"
)
send_transcript_read = contract_sender("TranscriptRead", "MethodTranscriptReadParams")
send_quarantine_read = contract_sender("QuarantineRead", "MethodQuarantineReadParams")
send_ontology_slice = contract_sender("OntologySlice", "MethodOntologySliceParams")
decode_ontology_slice = contract_decoder("OntologySlice", "OntologySlice")
send_ontology_sample = contract_sender("OntologySample", "MethodOntologySampleParams")
decode_ontology_sample = contract_decoder("OntologySample", "OntologySample")
send_proposal_revise = contract_sender("ProposalRevise", "MethodProposalReviseParams")
decode_proposal_revise = contract_decoder("ProposalRevise", "ProposalRevisionReceipt")
send_competency_check = contract_sender(
    "CompetencyCheck", "MethodCompetencyCheckParams"
)
decode_competency_check = contract_decoder("CompetencyCheck", "CompetencyCheckReport")
send_explain_fact = contract_sender("ExplainFact", "MethodExplainFactParams")
decode_explain_fact = contract_decoder("ExplainFact", "FactExplanation")


def decode_transcript_read(result: OpaqueResult) -> TranscriptReadView:
    """Validate the TranscriptRead result against TranscriptReadView."""
    return decode_result("TranscriptRead", TranscriptReadView, result)


def decode_quarantine_read(result: OpaqueResult) -> QuarantineReadView:
    """Validate the QuarantineRead result against QuarantineReadView."""
    return decode_result("QuarantineRead", QuarantineReadView, result)


send_document_delete = contract_sender("DocumentDelete", "MethodDocumentDeleteParams")
decode_document_delete = contract_decoder("DocumentDelete", "DocumentDeleteReceipt")
send_verify_ingest_readback = contract_sender(
    "VerifyIngestReadback", "MethodVerifyIngestReadbackParams"
)
decode_verify_ingest_readback = contract_decoder(
    "VerifyIngestReadback", "ReadbackReceipt"
)
send_get_telemetry_snapshot = contract_sender(
    "GetTelemetrySnapshot", "MethodGetTelemetrySnapshotParams"
)
decode_get_telemetry_snapshot = contract_decoder(
    "GetTelemetrySnapshot", "GetTelemetrySnapshotResult"
)
send_standards_drift = contract_sender("StandardsDrift", "MethodStandardsDriftParams")
decode_standards_drift = contract_decoder("StandardsDrift", "StandardsDriftResult")
send_incident_correlate = contract_sender(
    "IncidentCorrelate", "MethodIncidentCorrelateParams"
)
decode_incident_correlate = contract_decoder(
    "IncidentCorrelate", "IncidentWriteReceipt"
)
send_incident_evidence = contract_sender(
    "IncidentEvidence", "MethodIncidentEvidenceParams"
)
decode_incident_evidence = contract_decoder("IncidentEvidence", "IncidentRecord")
send_incident_record_anomaly = contract_sender(
    "IncidentRecordAnomaly", "MethodIncidentRecordAnomalyParams"
)
decode_incident_record_anomaly = contract_decoder(
    "IncidentRecordAnomaly", "IncidentWriteReceipt"
)
send_incident_related_claims = contract_sender(
    "IncidentRelatedClaims", "MethodIncidentRelatedClaimsParams"
)
decode_incident_related_claims = contract_decoder(
    "IncidentRelatedClaims", "IncidentRelatedClaimsResult"
)
send_incident_set_status = contract_sender(
    "IncidentSetStatus", "MethodIncidentSetStatusParams"
)
decode_incident_set_status = contract_decoder(
    "IncidentSetStatus", "IncidentWriteReceipt"
)
send_quality_rule_put = contract_sender("QualityRulePut", "MethodQualityRulePutParams")
decode_quality_rule_put = contract_decoder("QualityRulePut", "QualityRuleReceipt")
send_classification_claim = contract_sender(
    "ClassificationClaim", "MethodClassificationClaimParams"
)
decode_classification_claim = contract_decoder(
    "ClassificationClaim", "ClassificationClaimResult"
)
send_glossary = contract_sender("Glossary", "MethodGlossaryParams")
decode_glossary_put_scheme = contract_decoder(
    "Glossary", "GlossaryReceipt", "put_scheme"
)
decode_glossary_put_term = contract_decoder("Glossary", "GlossaryReceipt", "put_term")
decode_glossary_transition = contract_decoder(
    "Glossary", "GlossaryReceipt", "transition"
)
decode_glossary_bind = contract_decoder("Glossary", "GlossaryReceipt", "bind")
decode_glossary_propose_description = contract_decoder(
    "Glossary", "GlossaryReceipt", "propose_description"
)
decode_glossary_review_description = contract_decoder(
    "Glossary", "GlossaryReceipt", "review_description"
)
send_credential_receipt = contract_sender(
    "CredentialReceipt", "MethodCredentialReceiptParams"
)
decode_credential_receipt = contract_decoder(
    "CredentialReceipt", "CredentialReceiptRecorded"
)
send_stewardship = contract_sender("Stewardship", "MethodStewardshipParams")
decode_stewardship_assign = contract_decoder(
    "Stewardship", "StewardshipReceipt", "assign"
)
decode_stewardship_revoke = contract_decoder(
    "Stewardship", "StewardshipReceipt", "revoke"
)
decode_stewardship_open_change_request = contract_decoder(
    "Stewardship", "StewardshipReceipt", "open_change_request"
)
decode_stewardship_review = contract_decoder(
    "Stewardship", "StewardshipReceipt", "review"
)
decode_stewardship_apply = contract_decoder(
    "Stewardship", "StewardshipReceipt", "apply"
)
decode_stewardship_certify = contract_decoder(
    "Stewardship", "StewardshipReceipt", "certify"
)
decode_stewardship_mark_critical = contract_decoder(
    "Stewardship", "StewardshipReceipt", "mark_critical"
)
send_dashboard_asset = contract_sender("DashboardAsset", "MethodDashboardAssetParams")
decode_dashboard_asset_save = contract_decoder(
    "DashboardAsset", "DashboardReceipt", "save"
)
decode_dashboard_asset_share = contract_decoder(
    "DashboardAsset", "DashboardReceipt", "share"
)
decode_dashboard_asset_grant = contract_decoder(
    "DashboardAsset", "DashboardReceipt", "grant"
)
decode_dashboard_asset_revoke = contract_decoder(
    "DashboardAsset", "DashboardReceipt", "revoke"
)
decode_dashboard_asset_delete = contract_decoder(
    "DashboardAsset", "DashboardReceipt", "delete"
)
decode_dashboard_asset_restore = contract_decoder(
    "DashboardAsset", "DashboardReceipt", "restore"
)
decode_dashboard_asset_get = contract_decoder(
    "DashboardAsset", "DashboardReceipt", "get"
)
decode_stewardship_set_trust_flag = contract_decoder(
    "Stewardship", "StewardshipReceipt", "set_trust_flag"
)
send_lineage_ingest = contract_sender("LineageIngest", "MethodLineageIngestParams")
decode_lineage_ingest = contract_decoder("LineageIngest", "LineageIngestReceipt")
send_measure_ingest_throughput = contract_sender(
    "MeasureIngestThroughput", "MethodMeasureIngestThroughputParams"
)
send_meeting_summary_commit = contract_sender(
    "MeetingSummaryCommit", "MethodMeetingSummaryCommitParams"
)
decode_meeting_summary_commit = contract_decoder(
    "MeetingSummaryCommit", "MeetingSummaryCommitReceipt"
)
send_meeting_summary_context = contract_sender(
    "MeetingSummaryContext", "MethodMeetingSummaryContextParams"
)
decode_meeting_summary_context = contract_decoder(
    "MeetingSummaryContext", "MeetingSummaryContext"
)
send_meeting_summary_get = contract_sender(
    "MeetingSummaryGet", "MethodMeetingSummaryGetParams"
)
decode_meeting_summary_get = contract_decoder(
    "MeetingSummaryGet", "MeetingSummaryGetAnswer"
)
send_meeting_transcript_read = contract_sender(
    "MeetingTranscriptRead", "MethodMeetingTranscriptReadParams"
)
decode_meeting_transcript_read = contract_decoder(
    "MeetingTranscriptRead", "MeetingTranscriptReadAnswer"
)
send_meeting_transcript_revision = contract_sender(
    "MeetingTranscriptRevision", "MethodMeetingTranscriptRevisionParams"
)
decode_meeting_transcript_revision = contract_decoder(
    "MeetingTranscriptRevision", "MeetingTranscriptRevisionReceipt"
)
send_record_deployment = contract_sender(
    "RecordDeployment", "MethodRecordDeploymentParams"
)
send_deploy_record_put = contract_sender(
    "DeployRecordPut", "MethodDeployRecordPutParams"
)
send_deploy_record_get = contract_sender(
    "DeployRecordGet", "MethodDeployRecordGetParams"
)
send_deploy_record_list = contract_sender(
    "DeployRecordList", "MethodDeployRecordListParams"
)
send_approval_gate_resolve = contract_sender(
    "ApprovalGateResolve", "MethodApprovalGateResolveParams"
)
decode_deploy_record_put = contract_decoder("DeployRecordPut", "DeployRecordReceipt")
decode_deploy_record_get = contract_decoder("DeployRecordGet", "DeployRecord")
decode_deploy_record_list = contract_decoder("DeployRecordList", "DeployRecordPage")
decode_approval_gate_resolve = contract_decoder(
    "ApprovalGateResolve", "ApprovalGateAnswer"
)
send_goal_list = contract_sender("GoalList", "MethodGoalListParams")
send_goal_iterations = contract_sender("GoalIterations", "MethodGoalIterationsParams")
send_goal_control = contract_sender("GoalControl", "MethodGoalControlParams")
send_file_defect = contract_sender("FileDefect", "MethodFileDefectParams")
send_transition_defect = contract_sender(
    "TransitionDefect", "MethodTransitionDefectParams"
)
send_get_defect = contract_sender("GetDefect", "MethodGetDefectParams")
send_triage_defect = contract_sender("TriageDefect", "MethodTriageDefectParams")
send_spec_status = contract_sender("SpecStatus", "MethodSpecStatusParams")
send_lifecycle_trace = contract_sender("LifecycleTrace", "MethodLifecycleTraceParams")
decode_file_defect = contract_decoder("FileDefect", "FileDefectReceipt")
decode_transition_defect = contract_decoder(
    "TransitionDefect", "TransitionDefectReceipt"
)
decode_get_defect = contract_decoder("GetDefect", "GetDefectReceipt")
decode_triage_defect = contract_decoder("TriageDefect", "TriageDefectReceipt")
decode_spec_status = contract_decoder("SpecStatus", "SpecStatusAnswer")
decode_lifecycle_trace = contract_decoder("LifecycleTrace", "LifecycleTraceAnswer")
send_connector_runs = contract_sender("ConnectorRuns", "MethodConnectorRunsParams")
send_connector_run_record = contract_sender(
    "ConnectorRunRecord", "MethodConnectorRunRecordParams"
)
decode_goal_list = contract_decoder("GoalList", "GoalPage")
decode_goal_iterations = contract_decoder("GoalIterations", "GoalIterations")
decode_goal_control = contract_decoder("GoalControl", "GoalControlReceipt")
decode_connector_runs = contract_decoder("ConnectorRuns", "ConnectorRunPage")
decode_connector_run_record = contract_decoder(
    "ConnectorRunRecord", "ConnectorRunReceipt"
)
send_connector_run_get = contract_sender(
    "ConnectorRunGet", "MethodConnectorRunGetParams"
)
send_source_connection_get = contract_sender(
    "SourceConnectionGet", "MethodSourceConnectionGetParams"
)
send_source_connection_list = contract_sender(
    "SourceConnectionList", "MethodSourceConnectionListParams"
)
send_source_connection_control = contract_sender(
    "SourceConnectionControl", "MethodSourceConnectionControlParams"
)
send_source_mapping_get = contract_sender(
    "SourceMappingGet", "MethodSourceMappingGetParams"
)
send_source_mapping_control = contract_sender(
    "SourceMappingControl", "MethodSourceMappingControlParams"
)
decode_connector_run_get = contract_decoder("ConnectorRunGet", "ConnectorRun")
decode_source_connection_get = contract_decoder(
    "SourceConnectionGet", "SourceConnection"
)
decode_source_connection_list = contract_decoder(
    "SourceConnectionList", "SourceConnectionPage"
)
decode_source_connection_control = contract_decoder(
    "SourceConnectionControl", "SourceConnectionReceipt"
)
decode_source_mapping_get = contract_decoder("SourceMappingGet", "SourceMapping")
decode_source_mapping_control = contract_decoder(
    "SourceMappingControl", "SourceMappingOutcome"
)
send_record_gate_verdict = contract_sender(
    "RecordGateVerdict", "MethodRecordGateVerdictParams"
)
send_record_release = contract_sender("RecordRelease", "MethodRecordReleaseParams")
send_semantic_enrich = contract_sender("SemanticEnrich", "MethodSemanticEnrichParams")
send_embedding_space_get = contract_sender(
    "EmbeddingSpaceGet", "MethodEmbeddingSpaceGetParams"
)
decode_embedding_space_get = contract_decoder(
    "EmbeddingSpaceGet", "EmbeddingSpaceReport"
)
