# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: semantic index.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import SemanticIndexOperation, SemanticQueueClass
from .shared_base_2 import SemanticDigest, SemanticStage
from .shared_semantic import SemanticBinding, SemanticBindingState


class SemanticIndexErrorUnsupportedSelector(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["unsupported_selector"]
    selector: SemanticSelectorKind


class SemanticIndexErrorInvalidField(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["invalid_field"]
    field: str
    reason: str


class SemanticIndexErrorDigestMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["digest_mismatch"]
    subject: str


class SemanticIndexErrorGenerationMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actual: Annotated[int, Field(ge=0)]
    code: Literal["generation_mismatch"]
    expected: Annotated[int, Field(ge=0)]


class SemanticIndexErrorBindingStateMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actual: SemanticBindingState
    code: Literal["binding_state_mismatch"]
    expected: SemanticBindingState


class SemanticIndexErrorInvalidBindingStateTransition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["invalid_binding_state_transition"]
    from_: SemanticBindingState = Field(..., alias="from")
    to: SemanticBindingState


class SemanticIndexErrorPolicyUnresolved(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["policy_unresolved"]


class SemanticIndexErrorSourceRevisionStale(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["source_revision_stale"]


class SemanticIndexErrorPredecessorIncomplete(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["predecessor_incomplete"]
    required: SemanticStage


class SemanticIndexErrorPredecessorReceiptMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["predecessor_receipt_mismatch"]
    stage: SemanticStage


class SemanticIndexErrorStageScopeMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["stage_scope_mismatch"]
    stage: SemanticStage


class SemanticIndexErrorGenerationCheckpointMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["generation_checkpoint_mismatch"]


class SemanticIndexErrorGenerationIncomplete(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["generation_incomplete"]
    completed: Annotated[int, Field(ge=0)]
    expected: Annotated[int, Field(ge=0)]


class SemanticIndexErrorDuplicateSourceEntity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["duplicate_source_entity"]


class SemanticIndexErrorGenerationEntitySetMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["generation_entity_set_mismatch"]


class SemanticIndexErrorSourceManifestMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["source_manifest_mismatch"]


class SemanticIndexErrorGraphProjectionManifestMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["graph_projection_manifest_mismatch"]


class SemanticIndexErrorAuthorizationReceiptMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["authorization_receipt_mismatch"]


class SemanticIndexErrorLineageMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["lineage_mismatch"]


class SemanticIndexErrorUnsupportedAnnMetricPair(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["unsupported_ann_metric_pair"]


class SemanticIndexErrorSearchProbeModelMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["search_probe_model_mismatch"]


class SemanticIndexErrorMaintainedIndexUnavailable(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["maintained_index_unavailable"]


class SemanticIndexErrorApprovalRequired(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["approval_required"]


class SemanticIndexErrorApprovalOperationMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["approval_operation_mismatch"]


class SemanticIndexErrorApprovalDigestMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["approval_digest_mismatch"]


class SemanticIndexErrorApprovalExpired(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["approval_expired"]


class SemanticIndexErrorAuthorizationContextMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["authorization_context_mismatch"]


class SemanticIndexErrorCallerSetBindingState(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["caller_set_binding_state"]


class SemanticIndexErrorUnmanagedBindingResource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["unmanaged_binding_resource"]


class SemanticIndexErrorVectorBindingMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["vector_binding_mismatch"]


class SemanticIndexErrorActivePointerMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["active_pointer_mismatch"]


class SemanticIndexErrorIndexManifestMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["index_manifest_mismatch"]


class SemanticIndexErrorProgressReceiptMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["progress_receipt_mismatch"]


class SemanticIndexErrorDeadLetterIdentityMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["dead_letter_identity_mismatch"]


class SemanticIndexErrorStageArtifactMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["stage_artifact_mismatch"]


class SemanticIndexErrorCanonicalRecordTooLarge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["canonical_record_too_large"]


class SemanticIndexErrorMalformedCanonicalRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["malformed_canonical_record"]
    reason: str


class SemanticIndexErrorNonCanonicalRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["non_canonical_record"]


class SemanticIndexErrorOperationResultMismatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["operation_result_mismatch"]
    operation: SemanticIndexOperation


class SemanticIndexErrorMutationReceiptRequired(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["mutation_receipt_required"]
    operation: SemanticIndexOperation


class SemanticIndexErrorPartialMutationOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: Literal["partial_mutation_outcome"]
    operation: SemanticIndexOperation


SemanticIndexError = Annotated[
    SemanticIndexErrorUnsupportedSelector
    | SemanticIndexErrorInvalidField
    | SemanticIndexErrorDigestMismatch
    | SemanticIndexErrorGenerationMismatch
    | SemanticIndexErrorBindingStateMismatch
    | SemanticIndexErrorInvalidBindingStateTransition
    | SemanticIndexErrorPolicyUnresolved
    | SemanticIndexErrorSourceRevisionStale
    | SemanticIndexErrorPredecessorIncomplete
    | SemanticIndexErrorPredecessorReceiptMismatch
    | SemanticIndexErrorStageScopeMismatch
    | SemanticIndexErrorGenerationCheckpointMismatch
    | SemanticIndexErrorGenerationIncomplete
    | SemanticIndexErrorDuplicateSourceEntity
    | SemanticIndexErrorGenerationEntitySetMismatch
    | SemanticIndexErrorSourceManifestMismatch
    | SemanticIndexErrorGraphProjectionManifestMismatch
    | SemanticIndexErrorAuthorizationReceiptMismatch
    | SemanticIndexErrorLineageMismatch
    | SemanticIndexErrorUnsupportedAnnMetricPair
    | SemanticIndexErrorSearchProbeModelMismatch
    | SemanticIndexErrorMaintainedIndexUnavailable
    | SemanticIndexErrorApprovalRequired
    | SemanticIndexErrorApprovalOperationMismatch
    | SemanticIndexErrorApprovalDigestMismatch
    | SemanticIndexErrorApprovalExpired
    | SemanticIndexErrorAuthorizationContextMismatch
    | SemanticIndexErrorCallerSetBindingState
    | SemanticIndexErrorUnmanagedBindingResource
    | SemanticIndexErrorVectorBindingMismatch
    | SemanticIndexErrorActivePointerMismatch
    | SemanticIndexErrorIndexManifestMismatch
    | SemanticIndexErrorProgressReceiptMismatch
    | SemanticIndexErrorDeadLetterIdentityMismatch
    | SemanticIndexErrorStageArtifactMismatch
    | SemanticIndexErrorCanonicalRecordTooLarge
    | SemanticIndexErrorMalformedCanonicalRecord
    | SemanticIndexErrorNonCanonicalRecord
    | SemanticIndexErrorOperationResultMismatch
    | SemanticIndexErrorMutationReceiptRequired
    | SemanticIndexErrorPartialMutationOutcome,
    Field(discriminator="code"),
]


class SemanticIndexOutcomeAccepted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    disposition: Literal["accepted"]
    receipt_digest: SemanticDigest | None = None
    result: SemanticIndexResult


class SemanticIndexOutcomeDeferredBackpressured(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    disposition: Literal["deferred_backpressured"]
    receipt_digest: SemanticDigest


class SemanticIndexOutcomePartial(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    disposition: Literal["partial"]
    receipt_digest: SemanticDigest | None = None
    result: SemanticIndexResult


class SemanticIndexOutcomeRejected(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    disposition: Literal["rejected"]
    error: SemanticIndexError
    receipt_digest: SemanticDigest | None = None


class SemanticIndexOutcomeNotFound(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    disposition: Literal["not_found"]


SemanticIndexOutcome = Annotated[
    SemanticIndexOutcomeAccepted
    | SemanticIndexOutcomeDeferredBackpressured
    | SemanticIndexOutcomePartial
    | SemanticIndexOutcomeRejected
    | SemanticIndexOutcomeNotFound,
    Field(discriminator="disposition"),
]


class SemanticIndexResponse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operation: SemanticIndexOperation
    outcome: SemanticIndexOutcome
    request_id: str


class SemanticIndexResultBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding: SemanticBinding
    result: Literal["binding"]


class SemanticIndexResultBindingList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bindings: list[SemanticBinding]
    next_cursor: str | None = None
    result: Literal["binding_list"]


class SemanticIndexResultSearch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    hits: list[SemanticSearchHit]
    result: Literal["search"]
    warnings: list[str]


class SemanticIndexResultQueueStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    queues: list[SemanticQueueStatus]
    result: Literal["queue_status"]


class SemanticIndexResultEmpty(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    result: Literal["empty"]


SemanticIndexResult = Annotated[
    SemanticIndexResultBinding
    | SemanticIndexResultBindingList
    | SemanticIndexResultSearch
    | SemanticIndexResultQueueStatus
    | SemanticIndexResultEmpty,
    Field(discriminator="result"),
]


class SemanticQueueStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capacity: Annotated[int, Field(ge=0)]
    class_: SemanticQueueClass = Field(..., alias="class")
    consecutive_claim_percent: Annotated[int, Field(ge=0, le=255)]
    fairness_relaxation_count: Annotated[int, Field(ge=0)]
    inflight: Annotated[int, Field(ge=0)]
    lag_ms: Annotated[int, Field(ge=0)]
    lag_rows: Annotated[int, Field(ge=0)]
    live: bool
    oldest_age_ms: Annotated[int, Field(ge=0)]
    queue_profile_id: str
    rejection_count: Annotated[int, Field(ge=0)]
    retry_count: Annotated[int, Field(ge=0)]
    saturated: bool
    tenant_id: str
    trace_id: str


class SemanticSearchHit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ann_index_digest: SemanticDigest
    authorization_receipt_digest: SemanticDigest
    binding_digest: SemanticDigest
    binding_id: str
    freshness_lag_ms: Annotated[int, Field(ge=0)]
    fused_score: float
    fusion_explanation: str
    generation: Annotated[int, Field(ge=0)]
    generation_checkpoint_digest: SemanticDigest
    lexical_index_digest: SemanticDigest
    lexical_score: float | None = None
    lineage_digest: SemanticDigest
    model_digest: str
    policy_digest: str
    preprocess_digest: str
    purpose_id: str
    source_entity_id: str
    source_revision: str
    vector_score: float | None = None


class SemanticSelectorKind(str, Enum):
    SQL_COLUMN_REF = "sql_column_ref"
    GRAPH_TEXT_PROPERTY_REF = "graph_text_property_ref"
    CANONICAL_TEXT_ASSET = "canonical_text_asset"
    AGENT_LIBRARY_COMPOSITE = "agent_library_composite"
    MULTIMODAL_ASSET_REF = "multimodal_asset_ref"
    TIME_SERIES_WINDOW_REF = "time_series_window_ref"
    LAKEHOUSE_VECTOR_PROJECTION_REF = "lakehouse_vector_projection_ref"


# These name state types below their own definition, and the wire gate reads the
# resolved annotations (MEDULLA-DURABLE-KERNEL-R875.6, MEDULLA-CQ-ORCH-R821.1).
SemanticIndexErrorStageScopeMismatch.model_rebuild(force=True)
