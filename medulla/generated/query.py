# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Generated query engine-contract client surface."""

from __future__ import annotations

from typing import TYPE_CHECKING, Any

from pydantic import BaseModel, ConfigDict

from ._runtime import (
    OpaqueResult,
    contract_decoder,
    contract_sender,
    decode_result,
    models,
)
from .managed_index import (
    EdgeIndexOp,
    EdgeIndexStatusView,
    EdgeSearchView,
)

if TYPE_CHECKING:
    from . import models as _models

    GetContextViewRequest = _models.MethodGetContextViewParams
    GetChangeEnvelopeRequest = _models.MethodGetChangeEnvelopeParams
    GetContentVersionRequest = _models.MethodGetContentVersionParams
    GetChangeCursorRequest = _models.MethodGetChangeCursorParams
    SqlRequest = _models.MethodSqlParams
    CypherQueryRequest = _models.MethodCypherQueryParams
    GraphQlRequest = _models.MethodGraphQlParams
    KnowledgeStreamRequest = _models.MethodKnowledgeStreamParams
    UnifiedQueryRequest = _models.MethodUnifiedQueryParams
    QueryForeignColumnsRequest = _models.MethodQueryForeignColumnsParams
    VerifySourceQueryApprovalRequest = _models.MethodVerifySourceQueryApprovalParams
    ForeignReadOpenRequest = _models.MethodForeignReadOpenParams
    ForeignReadChunkRequest = _models.MethodForeignReadChunkParams
    ForeignReadCompleteRequest = _models.MethodForeignReadCompleteParams
    ForeignReadAbortRequest = _models.MethodForeignReadAbortParams
    UqlRequest = _models.MethodUqlParams
    ExplainPlanRequest = _models.MethodExplainPlanParams
    ExplainProvenanceRequest = _models.MethodExplainProvenanceParams
    ExplainProvenanceByIdsRequest = _models.MethodExplainProvenanceByIdsParams
    ExplainPolicyRequest = _models.MethodExplainPolicyParams
    ExplainBeliefRequest = _models.MethodExplainBeliefParams
    EpistemicStatusRequest = _models.MethodEpistemicStatusParams
    WhatChangedRequest = _models.MethodWhatChangedParams
    RecomputeMaterializationRequest = _models.MethodRecomputeMaterializationParams
    MaterializationStatusRequest = _models.MethodMaterializationStatusParams
    ResolveConflictRequest = _models.MethodResolveConflictParams
    ExplainEvidenceRequest = _models.MethodExplainEvidenceParams
    CausalEstimateRequest = _models.MethodCausalEstimateParams
    CausalCounterfactualRequest = _models.MethodCausalCounterfactualParams
    CausalVerifyRequest = _models.MethodCausalVerifyParams
    RankByProvenanceRequest = _models.MethodRankByProvenanceParams
    NlQueryRequest = _models.MethodNlQueryParams
    NlQueryExplainRequest = _models.MethodNlQueryExplainParams
    NlQueryCorrectRequest = _models.MethodNlQueryCorrectParams
    NlQueryPlanRequest = _models.MethodNlQueryPlanParams
    TxnUnifiedQueryRequest = _models.MethodTxnUnifiedQueryParams
    TxnUqlRequest = _models.MethodTxnUqlParams
    EdgeSearchRequest = _models.MethodEdgeSearchParams
    SelectWebPagesRequest = _models.MethodSelectWebPagesParams
    DecideRequest = _models.MethodDecideParams


async def send_get_context_view(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        GetContextView
    Authorization:
        node:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Json
    Result schema:
        contract/schemas/result.query.json
        #/methods/GetContextView
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodGetContextViewParams.model_validate(params or {})
    payload = await client._send(
        "GetContextView",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("GetContextView", payload)


def decode_get_context_view(result: OpaqueResult) -> _models.ContextView:
    """Validate this method's result against its contract model."""
    return decode_result("GetContextView", models().ContextView, result)


async def send_get_change_envelope(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        GetChangeEnvelope
    Authorization:
        ingest:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/GetChangeEnvelope
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodGetChangeEnvelopeParams.model_validate(params or {})
    payload = await client._send(
        "GetChangeEnvelope",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("GetChangeEnvelope", payload)


def decode_get_change_envelope(result: OpaqueResult) -> _models.GetChangeEnvelopeResult:
    """Validate this method's result against its contract model."""
    return decode_result("GetChangeEnvelope", models().GetChangeEnvelopeResult, result)


async def send_get_content_version(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        GetContentVersion
    Authorization:
        ingest:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/GetContentVersion
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodGetContentVersionParams.model_validate(params or {})
    payload = await client._send(
        "GetContentVersion",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("GetContentVersion", payload)


def decode_get_content_version(result: OpaqueResult) -> _models.GetContentVersionResult:
    """Validate this method's result against its contract model."""
    return decode_result("GetContentVersion", models().GetContentVersionResult, result)


async def send_get_change_cursor(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        GetChangeCursor
    Authorization:
        ingest:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/GetChangeCursor
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodGetChangeCursorParams.model_validate(params or {})
    payload = await client._send(
        "GetChangeCursor",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("GetChangeCursor", payload)


def decode_get_change_cursor(result: OpaqueResult) -> _models.GetChangeCursorResult:
    """Validate this method's result against its contract model."""
    return decode_result("GetChangeCursor", models().GetChangeCursorResult, result)


async def send_sql(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        Sql
    Authorization:
        query:sql
    Durability:
        GraphRedb
    Replay:
        OperationIdentity
    Result:
        ResultPayload::Raw, caller-shaped: rows whose columns and value types are chosen
        by the caller's query text
    Result schema:
        contract/schemas/result.query.json
        #/methods/Sql
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CONFLICT
        - IDEMPOTENCY_CONFLICT
        - REDIRECTED
        - READ_ONLY
    """
    models().MethodSqlParams.model_validate(params or {})
    payload = await client._send(
        "Sql",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("Sql", payload)


async def send_cypher_query(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        CypherQuery
    Authorization:
        query:cypher
    Durability:
        GraphRedb
    Replay:
        OperationIdentity
    Result:
        ResultPayload::Raw, caller-shaped: rows whose columns and value types are chosen
        by the caller's query text
    Result schema:
        contract/schemas/result.query.json
        #/methods/CypherQuery
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CONFLICT
        - IDEMPOTENCY_CONFLICT
        - REDIRECTED
        - READ_ONLY
    """
    models().MethodCypherQueryParams.model_validate(params or {})
    payload = await client._send(
        "CypherQuery",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("CypherQuery", payload)


async def send_graph_ql(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        GraphQl
    Authorization:
        query:graphql
    Durability:
        GraphRedb
    Replay:
        OperationIdentity
    Result:
        ResultPayload::Raw, caller-shaped: rows whose columns and value types are chosen
        by the caller's query text
    Result schema:
        contract/schemas/result.query.json
        #/methods/GraphQl
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CONFLICT
        - IDEMPOTENCY_CONFLICT
        - REDIRECTED
        - READ_ONLY
    """
    models().MethodGraphQlParams.model_validate(params or {})
    payload = await client._send(
        "GraphQl",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("GraphQl", payload)


async def send_knowledge_stream(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        KnowledgeStream
    Authorization:
        query:stream
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/KnowledgeStream
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodKnowledgeStreamParams.model_validate(params or {})
    payload = await client._send(
        "KnowledgeStream",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("KnowledgeStream", payload)


def decode_knowledge_stream(result: OpaqueResult) -> _models.KnowledgeStreamBatch:
    """Validate this method's result against its contract model."""
    return decode_result("KnowledgeStream", models().KnowledgeStreamBatch, result)


async def send_unified_query(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        UnifiedQuery
    Authorization:
        query:unified
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/UnifiedQuery
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodUnifiedQueryParams.model_validate(params or {})
    payload = await client._send(
        "UnifiedQuery",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("UnifiedQuery", payload)


def decode_unified_query(result: OpaqueResult) -> _models.UnifiedQueryResult:
    """Validate this method's result against its contract model."""
    return decode_result("UnifiedQuery", models().UnifiedQueryResult, result)


async def send_query_foreign_columns(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        QueryForeignColumns
    Authorization:
        federation:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/QueryForeignColumns
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodQueryForeignColumnsParams.model_validate(params or {})
    payload = await client._send(
        "QueryForeignColumns",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("QueryForeignColumns", payload)


def decode_query_foreign_columns(
    result: OpaqueResult,
) -> _models.QueryForeignColumnsResult:
    """Validate this method's result against its contract model."""
    return decode_result(
        "QueryForeignColumns", models().QueryForeignColumnsResult, result
    )


async def send_verify_source_query_approval(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        VerifySourceQueryApproval
    Authorization:
        query:source-verify
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/VerifySourceQueryApproval
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodVerifySourceQueryApprovalParams.model_validate(params or {})
    payload = await client._send(
        "VerifySourceQueryApproval",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("VerifySourceQueryApproval", payload)


def decode_verify_source_query_approval(
    result: OpaqueResult,
) -> _models.SourceQueryApprovalValidity:
    """Validate this method's result against its contract model."""
    return decode_result(
        "VerifySourceQueryApproval", models().SourceQueryApprovalValidity, result
    )


async def send_foreign_read_open(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ForeignReadOpen
    Authorization:
        federation:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/ForeignReadOpen
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodForeignReadOpenParams.model_validate(params or {})
    payload = await client._send(
        "ForeignReadOpen",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ForeignReadOpen", payload)


def decode_foreign_read_open(result: OpaqueResult) -> _models.ForeignReadOpenResult:
    """Validate this method's result against its contract model."""
    return decode_result("ForeignReadOpen", models().ForeignReadOpenResult, result)


async def send_foreign_read_chunk(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ForeignReadChunk
    Authorization:
        federation:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/ForeignReadChunk
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodForeignReadChunkParams.model_validate(params or {})
    payload = await client._send(
        "ForeignReadChunk",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ForeignReadChunk", payload)


def decode_foreign_read_chunk(result: OpaqueResult) -> _models.ForeignReadChunkResult:
    """Validate this method's result against its contract model."""
    return decode_result("ForeignReadChunk", models().ForeignReadChunkResult, result)


async def send_foreign_read_complete(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ForeignReadComplete
    Authorization:
        federation:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/ForeignReadComplete
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodForeignReadCompleteParams.model_validate(params or {})
    payload = await client._send(
        "ForeignReadComplete",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ForeignReadComplete", payload)


def decode_foreign_read_complete(
    result: OpaqueResult,
) -> _models.ForeignReadCompleteResult:
    """Validate this method's result against its contract model."""
    return decode_result(
        "ForeignReadComplete", models().ForeignReadCompleteResult, result
    )


async def send_foreign_read_abort(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ForeignReadAbort
    Authorization:
        federation:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/ForeignReadAbort
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodForeignReadAbortParams.model_validate(params or {})
    payload = await client._send(
        "ForeignReadAbort",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ForeignReadAbort", payload)


def decode_foreign_read_abort(result: OpaqueResult) -> _models.ForeignReadAbortResult:
    """Validate this method's result against its contract model."""
    return decode_result("ForeignReadAbort", models().ForeignReadAbortResult, result)


async def send_uql(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        Uql
    Authorization:
        query:unified
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/Uql
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodUqlParams.model_validate(params or {})
    payload = await client._send(
        "Uql",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("Uql", payload)


def decode_uql(result: OpaqueResult) -> _models.UqlResult:
    """Validate this method's result against its contract model."""
    return decode_result("Uql", models().UqlResult, result)


async def send_explain_plan(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ExplainPlan
    Authorization:
        explain:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/ExplainPlan
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodExplainPlanParams.model_validate(params or {})
    payload = await client._send(
        "ExplainPlan",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ExplainPlan", payload)


def decode_explain_plan(result: OpaqueResult) -> _models.ExplainPlanResult:
    """Validate this method's result against its contract model."""
    return decode_result("ExplainPlan", models().ExplainPlanResult, result)


async def send_explain_provenance(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ExplainProvenance
    Authorization:
        explain:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/ExplainProvenance
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodExplainProvenanceParams.model_validate(params or {})
    payload = await client._send(
        "ExplainProvenance",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ExplainProvenance", payload)


def decode_explain_provenance(result: OpaqueResult) -> _models.EvidenceBundle:
    """Validate this method's result against its contract model."""
    return decode_result("ExplainProvenance", models().EvidenceBundle, result)


async def send_explain_provenance_by_ids(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ExplainProvenanceByIds
    Authorization:
        explain:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/ExplainProvenanceByIds
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodExplainProvenanceByIdsParams.model_validate(params or {})
    payload = await client._send(
        "ExplainProvenanceByIds",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ExplainProvenanceByIds", payload)


def decode_explain_provenance_by_ids(result: OpaqueResult) -> _models.EvidenceBundle:
    """Validate this method's result against its contract model."""
    return decode_result("ExplainProvenanceByIds", models().EvidenceBundle, result)


async def send_explain_policy(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ExplainPolicy
    Authorization:
        explain:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/ExplainPolicy
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodExplainPolicyParams.model_validate(params or {})
    payload = await client._send(
        "ExplainPolicy",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ExplainPolicy", payload)


def decode_explain_policy(result: OpaqueResult) -> _models.ExplainPolicyResult:
    """Validate this method's result against its contract model."""
    return decode_result("ExplainPolicy", models().ExplainPolicyResult, result)


async def send_explain_belief(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ExplainBelief
    Authorization:
        explain:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/ExplainBelief
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodExplainBeliefParams.model_validate(params or {})
    payload = await client._send(
        "ExplainBelief",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ExplainBelief", payload)


def decode_explain_belief(result: OpaqueResult) -> _models.ExplainBeliefResponse:
    """Validate this method's result against its contract model."""
    return decode_result("ExplainBelief", models().ExplainBeliefResponse, result)


async def send_epistemic_status(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        EpistemicStatus
    Authorization:
        explain:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/EpistemicStatus
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodEpistemicStatusParams.model_validate(params or {})
    payload = await client._send(
        "EpistemicStatus",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("EpistemicStatus", payload)


def decode_epistemic_status(result: OpaqueResult) -> _models.EpistemicStatusResult:
    """Validate this method's result against its contract model."""
    return decode_result("EpistemicStatus", models().EpistemicStatusResult, result)


async def send_what_changed(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        WhatChanged
    Authorization:
        explain:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/WhatChanged
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodWhatChangedParams.model_validate(params or {})
    payload = await client._send(
        "WhatChanged",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("WhatChanged", payload)


def decode_what_changed(result: OpaqueResult) -> _models.WhatChangedResult:
    """Validate this method's result against its contract model."""
    return decode_result("WhatChanged", models().WhatChangedResult, result)


async def send_recompute_materialization(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        RecomputeMaterialization
    Authorization:
        reasoning:write
    Durability:
        ReasoningProjection
    Replay:
        OperationIdentity
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/RecomputeMaterialization
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CONFLICT
        - IDEMPOTENCY_CONFLICT
        - REDIRECTED
        - READ_ONLY
    """
    models().MethodRecomputeMaterializationParams.model_validate(params or {})
    payload = await client._send(
        "RecomputeMaterialization",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("RecomputeMaterialization", payload)


def decode_recompute_materialization(
    result: OpaqueResult,
) -> _models.RecomputeMaterializationResult:
    """Validate this method's result against its contract model."""
    return decode_result(
        "RecomputeMaterialization", models().RecomputeMaterializationResult, result
    )


async def send_materialization_status(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        MaterializationStatus
    Authorization:
        explain:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/MaterializationStatus
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodMaterializationStatusParams.model_validate(params or {})
    payload = await client._send(
        "MaterializationStatus",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("MaterializationStatus", payload)


def decode_materialization_status(
    result: OpaqueResult,
) -> _models.MaterializationStatusResult:
    """Validate this method's result against its contract model."""
    return decode_result(
        "MaterializationStatus", models().MaterializationStatusResult, result
    )


class StaleMaterializationsRequest(BaseModel):
    """Validate one engine-contract request body.

    Method:
        StaleMaterializations
    Request schema:
        contract/schemas/method.request.json
        #/methods/StaleMaterializations
    """

    model_config = ConfigDict(extra="forbid")

    # Method::StaleMaterializations carries no request fields.


async def send_stale_materializations(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        StaleMaterializations
    Authorization:
        explain:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/StaleMaterializations
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    StaleMaterializationsRequest.model_validate(params or {})
    payload = await client._send(
        "StaleMaterializations",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("StaleMaterializations", payload)


def decode_stale_materializations(
    result: OpaqueResult,
) -> _models.StaleMaterializationsResult:
    """Validate this method's result against its contract model."""
    return decode_result(
        "StaleMaterializations", models().StaleMaterializationsResult, result
    )


async def send_resolve_conflict(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ResolveConflict
    Authorization:
        explain:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/ResolveConflict
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodResolveConflictParams.model_validate(params or {})
    payload = await client._send(
        "ResolveConflict",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ResolveConflict", payload)


def decode_resolve_conflict(result: OpaqueResult) -> _models.ResolveConflictResult:
    """Validate this method's result against its contract model."""
    return decode_result("ResolveConflict", models().ResolveConflictResult, result)


async def send_explain_evidence(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        ExplainEvidence
    Authorization:
        explain:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/ExplainEvidence
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodExplainEvidenceParams.model_validate(params or {})
    payload = await client._send(
        "ExplainEvidence",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("ExplainEvidence", payload)


def decode_explain_evidence(result: OpaqueResult) -> _models.ExplainEvidenceResult:
    """Validate this method's result against its contract model."""
    return decode_result("ExplainEvidence", models().ExplainEvidenceResult, result)


async def send_causal_estimate(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        CausalEstimate
    Authorization:
        explain:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/CausalEstimate
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodCausalEstimateParams.model_validate(params or {})
    payload = await client._send(
        "CausalEstimate",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("CausalEstimate", payload)


def decode_causal_estimate(result: OpaqueResult) -> _models.CausalEstimateResult:
    """Validate this method's result against its contract model."""
    return decode_result("CausalEstimate", models().CausalEstimateResult, result)


async def send_causal_counterfactual(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        CausalCounterfactual
    Authorization:
        explain:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/CausalCounterfactual
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodCausalCounterfactualParams.model_validate(params or {})
    payload = await client._send(
        "CausalCounterfactual",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("CausalCounterfactual", payload)


def decode_causal_counterfactual(
    result: OpaqueResult,
) -> _models.CausalCounterfactualResult:
    """Validate this method's result against its contract model."""
    return decode_result(
        "CausalCounterfactual", models().CausalCounterfactualResult, result
    )


async def send_causal_verify(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        CausalVerify
    Authorization:
        reasoning:run
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CAUSAL_OBSERVATIONS_INSUFFICIENT
        - CAUSAL_MODEL_INVALID
    """
    models().MethodCausalVerifyParams.model_validate(params or {})
    payload = await client._send(
        "CausalVerify",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("CausalVerify", payload)


def decode_causal_verify(result: OpaqueResult) -> _models.CausalVerdict:
    """Validate this method's result against its contract model."""
    return decode_result("CausalVerify", models().CausalVerdict, result)


async def send_justify_claim(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        JustifyClaim
    Authorization:
        reasoning:run
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CLAIM_NOT_DECIDABLE
        - DECLARATION_INVALID
        - DECLARATION_NEEDS_FILE
        - FILE_NOT_FOUND
        - PATH_OUTSIDE_WORKSPACE
        - PROJECT_NOT_FOUND
        - PROOF_DIGEST_MISMATCH
        - PROOF_GENERATION_STALE
        - PROVER_BUDGET_EXCEEDED
        - PROVER_UNAVAILABLE
        - TOO_MANY_DECLARATIONS
    """
    models().MethodJustifyClaimParams.model_validate(params or {})
    payload = await client._send(
        "JustifyClaim",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("JustifyClaim", payload)


def decode_justify_claim(result: OpaqueResult) -> _models.JustifyClaimResult:
    """Validate this method's result against its contract model."""
    return decode_result("JustifyClaim", models().JustifyClaimResult, result)


async def send_rank_by_provenance(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        RankByProvenance
    Authorization:
        explain:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/RankByProvenance
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodRankByProvenanceParams.model_validate(params or {})
    payload = await client._send(
        "RankByProvenance",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("RankByProvenance", payload)


def decode_rank_by_provenance(result: OpaqueResult) -> _models.RankByProvenanceResult:
    """Validate this method's result against its contract model."""
    return decode_result("RankByProvenance", models().RankByProvenanceResult, result)


async def send_nl_query(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        NlQuery
    Authorization:
        query:nl
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/NlQuery
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodNlQueryParams.model_validate(params or {})
    payload = await client._send(
        "NlQuery",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("NlQuery", payload)


def decode_nl_query(result: OpaqueResult) -> _models.NlQueryResult:
    """Validate this method's result against its contract model."""
    return decode_result("NlQuery", models().NlQueryResult, result)


async def send_nl_query_explain(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        NlQueryExplain
    Authorization:
        query:nl
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/NlQueryExplain
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodNlQueryExplainParams.model_validate(params or {})
    payload = await client._send(
        "NlQueryExplain",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("NlQueryExplain", payload)


def decode_nl_query_explain(result: OpaqueResult) -> _models.NlQueryExplainResult:
    """Validate this method's result against its contract model."""
    return decode_result("NlQueryExplain", models().NlQueryExplainResult, result)


async def send_nl_query_plan(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        NlQueryPlan
    Authorization:
        query:nl
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/NlQueryPlan
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodNlQueryPlanParams.model_validate(params or {})
    payload = await client._send(
        "NlQueryPlan",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("NlQueryPlan", payload)


async def send_nl_query_correct(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        NlQueryCorrect
    Authorization:
        query:nl:certify
    Durability:
        GraphRedb
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - NL_CORRECTION_UNAUTHORIZED
    """
    models().MethodNlQueryCorrectParams.model_validate(params or {})
    payload = await client._send(
        "NlQueryCorrect",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("NlQueryCorrect", payload)


def decode_nl_query_correct(result: OpaqueResult) -> _models.NlCorrection:
    """Validate this method's result against its contract model."""
    return decode_result("NlQueryCorrect", models().NlCorrection, result)


def decode_nl_query_plan(result: OpaqueResult) -> _models.NlQueryPlanResult:
    """Validate this method's result against its contract model."""
    return decode_result("NlQueryPlan", models().NlQueryPlanResult, result)


async def send_txn_unified_query(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        TxnUnifiedQuery
    Authorization:
        txn:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/TxnUnifiedQuery
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodTxnUnifiedQueryParams.model_validate(params or {})
    payload = await client._send(
        "TxnUnifiedQuery",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("TxnUnifiedQuery", payload)


def decode_txn_unified_query(result: OpaqueResult) -> _models.TxnUnifiedQueryResult:
    """Validate this method's result against its contract model."""
    return decode_result("TxnUnifiedQuery", models().TxnUnifiedQueryResult, result)


async def send_txn_uql(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        TxnUql
    Authorization:
        txn:read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/TxnUql
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodTxnUqlParams.model_validate(params or {})
    payload = await client._send(
        "TxnUql",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("TxnUql", payload)


def decode_txn_uql(result: OpaqueResult) -> _models.UqlResult:
    """Validate this method's result against its contract model."""
    return decode_result("TxnUql", models().UqlResult, result)


class EdgeIndexRequest(BaseModel):
    """Validate one engine-contract request body.

    Method:
        EdgeIndex
    Request schema:
        contract/schemas/method.request.json
        #/methods/EdgeIndex
    """

    model_config = ConfigDict(extra="forbid")

    op: EdgeIndexOp


async def send_edge_index(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> EdgeIndexStatusView:
    """Send one engine-contract request.

    Method:
        EdgeIndex
    Authorization:
        semantic:binding-write
    Durability:
        GraphRedb
    Replay:
        OperationIdentity
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/EdgeIndex
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
        - CONFLICT
        - IDEMPOTENCY_CONFLICT
        - REDIRECTED
        - READ_ONLY
    """
    EdgeIndexRequest.model_validate(params or {})
    payload = await client._send(
        "EdgeIndex",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return EdgeIndexStatusView.model_validate(payload)


async def send_edge_search(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> EdgeSearchView:
    """Send one engine-contract request.

    Method:
        EdgeSearch
    Authorization:
        semantic:binding-read
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/EdgeSearch
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodEdgeSearchParams.model_validate(params or {})
    payload = await client._send(
        "EdgeSearch",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return EdgeSearchView.model_validate(payload)


async def send_select_web_pages(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        SelectWebPages
    Authorization:
        query:decide
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/SelectWebPages
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodSelectWebPagesParams.model_validate(params or {})
    payload = await client._send(
        "SelectWebPages",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("SelectWebPages", payload)


def decode_select_web_pages(result: OpaqueResult) -> _models.SelectWebPagesAnswer:
    """Validate this method's result against its contract model."""
    return decode_result("SelectWebPages", models().SelectWebPagesAnswer, result)


async def send_decide(
    client: Any,
    params: dict[str, Any] | None = None,
    graph: str | None = None,
    *,
    idempotency_key: str | None = None,
) -> OpaqueResult:
    """Send one engine-contract request.

    Method:
        Decide
    Authorization:
        query:decide
    Durability:
        None
    Replay:
        NotReplayable
    Result:
        ResultPayload::Raw
    Result schema:
        contract/schemas/result.query.json
        #/methods/Decide
    Errors:
        - INVALID_ARGUMENT
        - ACCESS_DENIED
    """
    models().MethodDecideParams.model_validate(params or {})
    payload = await client._send(
        "Decide",
        params,
        graph,
        idempotency_key=idempotency_key,
    )
    return OpaqueResult("Decide", payload)


def decode_decide(result: OpaqueResult) -> _models.DecisionBatch:
    """Validate this method's result against its contract model."""
    return decode_result("Decide", models().DecisionBatch, result)


# Methods whose `{Id}Request` resolves to `models.Method{Id}Params` (EH-192).
_REQUEST_METHODS = frozenset(
    {
        "GetContextView",
        "GetChangeEnvelope",
        "GetContentVersion",
        "GetChangeCursor",
        "Sql",
        "CypherQuery",
        "GraphQl",
        "KnowledgeStream",
        "UnifiedQuery",
        "QueryForeignColumns",
        "VerifySourceQueryApproval",
        "ForeignReadOpen",
        "ForeignReadChunk",
        "ForeignReadComplete",
        "ForeignReadAbort",
        "Uql",
        "ExplainPlan",
        "ExplainProvenance",
        "ExplainProvenanceByIds",
        "ExplainPolicy",
        "ExplainBelief",
        "EpistemicStatus",
        "WhatChanged",
        "RecomputeMaterialization",
        "MaterializationStatus",
        "ResolveConflict",
        "ExplainEvidence",
        "CausalEstimate",
        "CausalCounterfactual",
        "CausalVerify",
        "RankByProvenance",
        "NlQuery",
        "NlQueryExplain",
        "NlQueryCorrect",
        "NlQueryPlan",
        "TxnUnifiedQuery",
        "TxnUql",
        "EdgeSearch",
        "SelectWebPages",
        "Decide",
    }
)


def __getattr__(name: str) -> Any:
    """Resolve a ``{Id}Request`` name to its generated model on first use."""
    method = name.removesuffix("Request")
    if name == method or method not in _REQUEST_METHODS:
        raise AttributeError(f"module {__name__!r} has no attribute {name!r}")
    return getattr(models(), f"Method{method}Params")


# Contract rows sent through the shared runtime sender (mirror the Rust serde types).
send_argument_map_evaluate = contract_sender(
    "ArgumentMapEvaluate", "MethodArgumentMapEvaluateParams"
)
decode_argument_map_evaluate = contract_decoder(
    "ArgumentMapEvaluate", "ExtensionResult"
)
send_argument_map_get = contract_sender("ArgumentMapGet", "MethodArgumentMapGetParams")
decode_argument_map_get = contract_decoder("ArgumentMapGet", "ArgumentMap")
send_argument_map_put = contract_sender("ArgumentMapPut", "MethodArgumentMapPutParams")
decode_argument_map_put = contract_decoder("ArgumentMapPut", "ArgumentMap")
send_retrieval_feedback_record = contract_sender(
    "RetrievalFeedbackRecord", "MethodRetrievalFeedbackRecordParams"
)
decode_retrieval_feedback_record = contract_decoder(
    "RetrievalFeedbackRecord", "RetrievalFeedbackEvent"
)
send_live_artifact_get = contract_sender(
    "LiveArtifactGet", "MethodLiveArtifactGetParams"
)
decode_live_artifact_get = contract_decoder("LiveArtifactGet", "LiveArtifactView")
send_live_artifact_put = contract_sender(
    "LiveArtifactPut", "MethodLiveArtifactPutParams"
)
decode_live_artifact_put = contract_decoder("LiveArtifactPut", "LiveArtifact")
send_live_artifact_refresh = contract_sender(
    "LiveArtifactRefresh", "MethodLiveArtifactRefreshParams"
)
decode_live_artifact_refresh = contract_decoder("LiveArtifactRefresh", "RefreshEntry")
send_approve_entity_link = contract_sender(
    "ApproveEntityLink", "MethodApproveEntityLinkParams"
)
send_catalog_usage = contract_sender("CatalogUsage", "MethodCatalogUsageParams")
send_catalog_read = contract_sender("CatalogRead", "MethodCatalogReadParams")
decode_catalog_read_browse = contract_decoder(
    "CatalogRead", "CatalogReadAnswer", "browse"
)
decode_catalog_read_search = contract_decoder(
    "CatalogRead", "CatalogReadAnswer", "search"
)
decode_catalog_read_detail = contract_decoder(
    "CatalogRead", "CatalogReadAnswer", "detail"
)
decode_catalog_read_governance = contract_decoder(
    "CatalogRead", "CatalogReadAnswer", "governance"
)
decode_catalog_read_proposals = contract_decoder(
    "CatalogRead", "CatalogReadAnswer", "proposals"
)
send_column_lineage = contract_sender("ColumnLineage", "MethodColumnLineageParams")
send_context_compile = contract_sender("ContextCompile", "MethodContextCompileParams")
send_corpus_retrieve = contract_sender("CorpusRetrieve", "MethodCorpusRetrieveParams")
send_indexless_retrieve = contract_sender(
    "IndexlessRetrieve", "MethodIndexlessRetrieveParams"
)
send_cross_source_question = contract_sender(
    "CrossSourceQuestion", "MethodCrossSourceQuestionParams"
)
send_supply_chain_impact = contract_sender(
    "SupplyChainImpact", "MethodSupplyChainImpactParams"
)
send_encode_document = contract_sender("EncodeDocument", "MethodEncodeDocumentParams")
send_encoded_document_search = contract_sender(
    "EncodedDocumentSearch", "MethodEncodedDocumentSearchParams"
)
send_resolve_viewport_selection = contract_sender(
    "ResolveViewportSelection", "MethodResolveViewportSelectionParams"
)
send_retrieval_round = contract_sender("RetrievalRound", "MethodRetrievalRoundParams")
send_schema_context = contract_sender("SchemaContext", "MethodSchemaContextParams")
send_source_coverage = contract_sender("SourceCoverage", "MethodSourceCoverageParams")
send_code_navigation = contract_sender("CodeNavigation", "MethodCodeNavigationParams")
send_stored_query_call = contract_sender(
    "StoredQueryCall", "MethodStoredQueryCallParams"
)
send_stored_query_get = contract_sender("StoredQueryGet", "MethodStoredQueryGetParams")
send_stored_query_list = contract_sender(
    "StoredQueryList", "MethodStoredQueryListParams"
)
send_stored_query_put = contract_sender("StoredQueryPut", "MethodStoredQueryPutParams")
send_stored_query_retire = contract_sender(
    "StoredQueryRetire", "MethodStoredQueryRetireParams"
)
send_viewport_query = contract_sender("ViewportQuery", "MethodViewportQueryParams")
send_projection_read = contract_sender("ProjectionRead", "MethodProjectionReadParams")
send_bookmark_semantic_search = contract_sender(
    "BookmarkSemanticSearch", "MethodBookmarkSemanticSearchParams"
)
send_bookmark_relations = contract_sender(
    "BookmarkRelations", "MethodBookmarkRelationsParams"
)
send_code_explanation_read = contract_sender(
    "CodeExplanationRead", "MethodCodeExplanationReadParams"
)
send_code_explanation_notes = contract_sender(
    "CodeExplanationNotes", "MethodCodeExplanationNotesParams"
)
send_design_skill_sequence_read = contract_sender(
    "DesignSkillSequenceRead", "MethodDesignSkillSequenceReadParams"
)
send_design_artifact_read = contract_sender(
    "DesignArtifactRead", "MethodDesignArtifactReadParams"
)
send_code_context = contract_sender("CodeContext", "MethodCodeContextParams")
send_code_health_sweep = contract_sender(
    "CodeHealthSweep", "MethodCodeHealthSweepParams"
)
send_diagnose = contract_sender("Diagnose", "MethodDiagnoseParams")
send_icv_violations = contract_sender("IcvViolations", "MethodIcvViolationsParams")
send_mine_topology = contract_sender("MineTopology", "MethodMineTopologyParams")
send_participant_read = contract_sender(
    "ParticipantRead", "MethodParticipantReadParams"
)
send_process_conformance = contract_sender(
    "ProcessConformance", "MethodProcessConformanceParams"
)
send_read_tree = contract_sender("ReadTree", "MethodReadTreeParams")
send_retrieval_context_search = contract_sender(
    "RetrievalContextSearch", "MethodRetrievalContextSearchParams"
)
send_spec_question = contract_sender("SpecQuestion", "MethodSpecQuestionParams")
