# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: semantic.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import SemanticIndexOperation, SemanticQueueClass
from .shared_base_2 import SemanticDigest
from .shared_mutation import MutationOutboxLease, MutationOutboxRecord
from .shared_semantic import (
    SemanticAnnIndexIdentity,
    SemanticAnnIndexMethod,
    SemanticBindingState,
    SemanticLexicalIndexIdentity,
    SemanticPolicyComponents,
    SemanticPolicyIdentity,
    SemanticSourceSelector,
    SemanticVectorMetric,
)
from .shared_semantic_stage import (
    SemanticGenerationCheckpoint,
    SemanticStageIntent,
    SemanticStageScope,
)


class MethodSemanticIndex(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SemanticIndex"]
    params: MethodSemanticIndexParams


class MethodSemanticIndexParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: SemanticIndexOp


class SemanticActivationTarget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ann_index_identity: SemanticAnnIndexIdentity
    binding_digest: SemanticDigest
    binding_id: str
    composite_policy_digest: str
    generation: Annotated[int, Field(ge=0)]
    lexical_index_identity: SemanticLexicalIndexIdentity
    source_revision: str
    target_digest: SemanticDigest
    tenant_id: str
    vector_target_id: str


class SemanticActivePointer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    activated_at: str
    activation_receipt_digest: SemanticDigest
    ann_index_identity: SemanticAnnIndexIdentity
    binding_digest: SemanticDigest
    binding_id: str
    composite_policy_digest: str
    generation: Annotated[int, Field(ge=0)]
    lexical_index_identity: SemanticLexicalIndexIdentity
    source_revision: str
    tenant_id: str
    vector_target_id: str


class SemanticAnnIndexManifest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_digest: SemanticDigest
    binding_digest: SemanticDigest
    binding_id: str
    completed_at: str
    completed_receipt_digest: SemanticDigest
    generation: Annotated[int, Field(ge=0)]
    identity: SemanticAnnIndexIdentity
    source_revision: str
    vector_count: Annotated[int, Field(ge=0)]


class SemanticAnnIndexSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: SemanticAnnIndexMethod
    parameters_digest: str


class SemanticAuthorizationReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_scope: str
    authorization_receipt_digest: SemanticDigest
    authorized_at: str
    binding_digest: SemanticDigest
    binding_id: str
    effective_actor_scope: str
    generation: Annotated[int, Field(ge=0)]
    policy_decision_digest: str
    policy_identity: SemanticPolicyIdentity
    purpose_id: str
    scope: SemanticStageScope
    source_revision: str
    tenant_id: str


class SemanticBindingDraft(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_scope: str
    ann_index: SemanticAnnIndexSpec
    binding_id: str
    created_at: str
    dimension: Annotated[int, Field(ge=0)]
    effective_actor_scope: str
    generation: Annotated[int, Field(ge=0)]
    lexical_index: SemanticLexicalIndexSpec
    maintenance_policy_id: str
    metric: SemanticVectorMetric
    model: SemanticModelIdentity
    policy: SemanticPolicyComponents
    purpose_id: str
    source_field_set_digest: str
    source_revision: str
    source_schema_digest: str
    source_selector: SemanticSourceSelector
    tenant_id: str


class SemanticDeadLetter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)]
    error_code: str
    failed_at: str
    failure_digest: SemanticDigest
    intent: SemanticStageIntent
    reason: str


class SemanticGenerationArtifactLexicalIndexManifest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact: Literal["lexical_index_manifest"]
    manifest: SemanticLexicalIndexManifest


class SemanticGenerationArtifactAnnIndexManifest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact: Literal["ann_index_manifest"]
    manifest: SemanticAnnIndexManifest


class SemanticGenerationArtifactActivation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact: Literal["activation"]
    pointer: SemanticActivePointer
    target: SemanticActivationTarget


SemanticGenerationArtifact = Annotated[
    SemanticGenerationArtifactLexicalIndexManifest
    | SemanticGenerationArtifactAnnIndexManifest
    | SemanticGenerationArtifactActivation,
    Field(discriminator="artifact"),
]


class SemanticGenerationCheckpointUpdate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_previous_checkpoint_digest: SemanticDigest | None = None
    expected_previous_completed_count: Annotated[int, Field(ge=0)]
    member: SemanticGenerationMember
    successor: SemanticGenerationCheckpoint


class SemanticGenerationMember(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_digest: SemanticDigest
    receipt_digest: SemanticDigest
    source_entity_id: str
    source_revision: str


class SemanticGraphProjectionManifest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_digest: SemanticDigest
    binding_id: str
    completed_at: str
    completed_receipt_digest: SemanticDigest
    generation: Annotated[int, Field(ge=0)]
    manifest_digest: SemanticDigest
    projection_content_digest: SemanticDigest
    projection_entity_digest: SemanticDigest
    source_entity_id: str
    source_manifest_digest: SemanticDigest
    source_revision: str


class SemanticIndexApproval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_scope: str
    approval_digest: SemanticDigest
    approval_id: str
    approved_at_ms: Annotated[int, Field(ge=0)]
    binding_id: str
    effective_actor_scope: str
    expires_at_ms: Annotated[int, Field(ge=0)]
    operation: SemanticIndexOperation
    policy_digest: str
    purpose_id: str
    tenant_id: str


class SemanticIndexCommandSemanticBindingCreate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    draft: SemanticBindingDraft
    operation: Literal["semantic_binding_create"]


class SemanticIndexCommandSemanticBindingGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    operation: Literal["semantic_binding_get"]


class SemanticIndexCommandSemanticBindingList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    filter: SemanticIndexFilter
    operation: Literal["semantic_binding_list"]


class SemanticIndexCommandSemanticBindingRefresh(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    expected_generation: Annotated[int, Field(ge=0)]
    operation: Literal["semantic_binding_refresh"]


class SemanticIndexCommandSemanticBindingDisable(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    expected_generation: Annotated[int, Field(ge=0)]
    operation: Literal["semantic_binding_disable"]


class SemanticIndexCommandSemanticBindingDrop(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    expected_generation: Annotated[int, Field(ge=0)]
    operation: Literal["semantic_binding_drop"]


class SemanticIndexCommandSemanticSearch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    filter: SemanticIndexFilter
    operation: Literal["semantic_search"]
    probe: SemanticSearchProbe


class SemanticIndexCommandSemanticQueueStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str | None = None
    operation: Literal["semantic_queue_status"]


SemanticIndexCommand = Annotated[
    SemanticIndexCommandSemanticBindingCreate
    | SemanticIndexCommandSemanticBindingGet
    | SemanticIndexCommandSemanticBindingList
    | SemanticIndexCommandSemanticBindingRefresh
    | SemanticIndexCommandSemanticBindingDisable
    | SemanticIndexCommandSemanticBindingDrop
    | SemanticIndexCommandSemanticSearch
    | SemanticIndexCommandSemanticQueueStatus,
    Field(discriminator="operation"),
]


class SemanticIndexFilter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_results: Annotated[int, Field(ge=0)]
    required_source_revision: str | None = None
    source_entity_ids: list[str]


class SemanticIndexOpAdmitBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    draft: SemanticBindingDraft
    idempotency_key: str
    op: Literal["admit_binding"]
    tenant_id: str


class SemanticIndexOpRefreshBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    draft: SemanticBindingDraft
    expected_generation: Annotated[int, Field(ge=0)]
    idempotency_key: str
    op: Literal["refresh_binding"]
    source_manifest: SemanticSqlSourceManifestDraft
    tenant_id: str


class SemanticIndexOpTransitionBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    expected_generation: Annotated[int, Field(ge=0)]
    idempotency_key: str
    next_state: SemanticBindingState
    op: Literal["transition_binding"]
    tenant_id: str


class PromotionModality(str, Enum):
    TEXT = "text"
    IMAGE = "image"
    AUDIO = "audio"


class PromotionProbePoint(str, Enum):
    VECTOR = "S4"
    ANN_INDEX = "S5"


class ProbeSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ground_truth: list[list[Annotated[int, Field(ge=0)]]]
    k: Annotated[int, Field(ge=0)]
    queries: list[list[float]]
    recall_floor: float


class SemanticModelConfig(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model_id: str
    model_version: Annotated[int, Field(ge=0)]
    modalities: list[PromotionModality]
    probe_set: dict[str, ProbeSet]
    probe_set_digests: dict[str, str]


class SemanticIndexOpInstallModelConfig(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    config: SemanticModelConfig
    idempotency_key: str
    op: Literal["install_model_config"]
    tenant_id: str


class SemanticIndexOpRecordProbeMeasurement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    generation: Annotated[int, Field(ge=0)]
    lease: MutationOutboxLease
    modality: PromotionModality
    op: Literal["record_probe_measurement"]
    retrieved: list[list[Annotated[int, Field(ge=0)]]]
    stage: PromotionProbePoint
    tenant_id: str


class SemanticIndexOpDropBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    expected_generation: Annotated[int, Field(ge=0)]
    idempotency_key: str
    op: Literal["drop_binding"]
    tenant_id: str


class SemanticIndexOpAdmitSourceRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    op: Literal["admit_source_record"]
    record: MutationOutboxRecord
    tenant_id: str


class SemanticIndexOpAdmitSourcePage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    cursor: str | None = None
    op: Literal["admit_source_page"]
    record: MutationOutboxRecord
    tenant_id: str


class SemanticIndexOpAdmitSourceReconcile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    op: Literal["admit_source_reconcile"]
    record: MutationOutboxRecord
    tenant_id: str


class SemanticIndexOpAdmitSourceReplacement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    draft: SemanticBindingDraft
    op: Literal["admit_source_replacement"]
    record: MutationOutboxRecord
    source_manifest: SemanticSqlSourceManifestDraft
    tenant_id: str


class SemanticIndexOpSubscribeStageConsumer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    consumer: str
    op: Literal["subscribe_stage_consumer"]
    tenant_id: str


class SemanticIndexOpClaimStageLeases(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    consumer: str
    lease_ms: Annotated[int, Field(ge=0)]
    limit: Annotated[int, Field(ge=0)]
    op: Literal["claim_stage_leases"]
    queue_class: SemanticQueueClass
    tenant_id: str


class SemanticIndexOpValidateStageLease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    consumer: str
    lease: MutationOutboxLease
    op: Literal["validate_stage_lease"]
    tenant_id: str


class SemanticIndexOpStageStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    consumer: str
    op: Literal["stage_status"]
    queue_class: SemanticQueueClass
    tenant_id: str


class SemanticIndexOpCompleteStage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact: SemanticStageArtifact
    binding_id: str
    lease: MutationOutboxLease
    op: Literal["complete_stage"]
    successor: SemanticStageIntent | None = None
    tenant_id: str
    transition: SemanticStageTransition


class SemanticIndexOpCompleteGenerationStage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact: SemanticGenerationArtifact
    binding_id: str
    lease: MutationOutboxLease
    op: Literal["complete_generation_stage"]
    successor: SemanticStageIntent | None = None
    tenant_id: str
    transition: SemanticStageTransition


class SemanticIndexOpCompleteSqlSourceStage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    lease: MutationOutboxLease
    op: Literal["complete_sql_source_stage"]
    page_cursor: str | None = None
    successor: SemanticStageIntent | None = None
    tenant_id: str
    transition: SemanticStageTransition


class SemanticIndexOpReplayCompletedSqlSourceStage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    expected_intent: SemanticStageIntent
    lease: MutationOutboxLease
    op: Literal["replay_completed_sql_source_stage"]
    tenant_id: str


class SemanticIndexOpReleaseStageLease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    lease: MutationOutboxLease
    op: Literal["release_stage_lease"]
    tenant_id: str


class SemanticIndexOpGetBindingRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["get_binding_request"]
    request: SemanticIndexRequest


class SemanticIndexOpBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    op: Literal["binding"]
    tenant_id: str


class SemanticIndexOpSqlSourceManifest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    generation: Annotated[int, Field(ge=0)]
    op: Literal["sql_source_manifest"]
    source_entity_id: str
    tenant_id: str


class SemanticIndexOpListBindings(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    cursor: str | None = None
    filter: SemanticIndexFilter
    op: Literal["list_bindings"]
    tenant_id: str


class SemanticIndexOpLiveGeneration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    op: Literal["live_generation"]
    tenant_id: str


SemanticIndexOp = Annotated[
    SemanticIndexOpAdmitBinding
    | SemanticIndexOpRefreshBinding
    | SemanticIndexOpTransitionBinding
    | SemanticIndexOpDropBinding
    | SemanticIndexOpInstallModelConfig
    | SemanticIndexOpAdmitSourceRecord
    | SemanticIndexOpAdmitSourcePage
    | SemanticIndexOpAdmitSourceReconcile
    | SemanticIndexOpAdmitSourceReplacement
    | SemanticIndexOpSubscribeStageConsumer
    | SemanticIndexOpClaimStageLeases
    | SemanticIndexOpValidateStageLease
    | SemanticIndexOpStageStatus
    | SemanticIndexOpCompleteStage
    | SemanticIndexOpCompleteGenerationStage
    | SemanticIndexOpCompleteSqlSourceStage
    | SemanticIndexOpReplayCompletedSqlSourceStage
    | SemanticIndexOpRecordProbeMeasurement
    | SemanticIndexOpReleaseStageLease
    | SemanticIndexOpGetBindingRequest
    | SemanticIndexOpBinding
    | SemanticIndexOpSqlSourceManifest
    | SemanticIndexOpListBindings
    | SemanticIndexOpLiveGeneration,
    Field(discriminator="op"),
]


class SemanticIndexRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_scope: str
    approval: SemanticIndexApproval | None = None
    command: SemanticIndexCommand
    effective_actor_scope: str
    policy_identity: SemanticPolicyIdentity
    purpose_id: str
    request_id: str
    tenant_id: str


class SemanticLexicalIndexManifest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_digest: SemanticDigest
    binding_digest: SemanticDigest
    binding_id: str
    completed_at: str
    completed_receipt_digest: SemanticDigest
    generation: Annotated[int, Field(ge=0)]
    identity: SemanticLexicalIndexIdentity
    row_count: Annotated[int, Field(ge=0)]
    source_revision: str


class SemanticLexicalIndexSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    analyzer_config_digest: str
    analyzer_id: str
    analyzer_revision: str


class SemanticModelIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model_digest: str
    model_id: str
    model_revision: str
    preprocess_digest: str


class SemanticSearchProbeCanonicalText(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model_digest: str
    preprocess_digest: str
    probe: Literal["canonical_text"]
    text: str


class SemanticSearchProbeVector(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    probe: Literal["vector"]
    vector: SemanticVector


SemanticSearchProbe = Annotated[
    SemanticSearchProbeCanonicalText | SemanticSearchProbeVector,
    Field(discriminator="probe"),
]


class SemanticSourceKind(str, Enum):
    SQL = "sql"
    GRAPH = "graph"


class SemanticSqlSourceIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    catalog_id: str
    column_id: str
    record_identity_digest: SemanticDigest
    schema_id: str
    source_identity_digest: SemanticDigest
    source_kind: SemanticSourceKind = SemanticSourceKind.SQL
    table_id: str
    tenant_scope: str


class SemanticSqlSourceManifest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    authorization_receipt_digest: SemanticDigest
    binding_digest: SemanticDigest
    binding_id: str
    completed_at: str
    completed_receipt_digest: SemanticDigest
    generation: Annotated[int, Field(ge=0)]
    manifest_digest: SemanticDigest
    source_acl_digest: str
    source_acl_revision: Annotated[int, Field(ge=0)]
    source_content_digest: SemanticDigest
    source_entity_id: str
    source_field_set_digest: str
    source_identity: SemanticSqlSourceIdentity
    source_revision: str
    source_schema_digest: str
    source_schema_revision: Annotated[int, Field(ge=0)]


class SemanticSqlSourceManifestDraft(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    authorization_receipt_digest: SemanticDigest
    binding_digest: SemanticDigest
    binding_id: str
    completed_at: str
    completed_receipt_digest: SemanticDigest
    generation: Annotated[int, Field(ge=0)]
    source_acl_digest: str
    source_acl_revision: Annotated[int, Field(ge=0)]
    source_content_digest: SemanticDigest
    source_field_set_digest: str
    source_identity: SemanticSqlSourceIdentity
    source_revision: str
    source_schema_digest: str
    source_schema_revision: Annotated[int, Field(ge=0)]


class SemanticStageArtifactNone(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact: Literal["none"]


class SemanticStageArtifactSqlSourceManifest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact: Literal["sql_source_manifest"]
    authorization: SemanticAuthorizationReceipt
    manifest: SemanticSqlSourceManifest


class SemanticStageArtifactGraphProjectionManifest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact: Literal["graph_projection_manifest"]
    manifest: SemanticGraphProjectionManifest


class SemanticStageArtifactVector(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact: Literal["vector"]
    vector: SemanticVector


class SemanticStageArtifactDeadLetter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact: Literal["dead_letter"]
    dead_letter: SemanticDeadLetter


SemanticStageArtifact = Annotated[
    SemanticStageArtifactNone
    | SemanticStageArtifactSqlSourceManifest
    | SemanticStageArtifactGraphProjectionManifest
    | SemanticStageArtifactVector
    | SemanticStageArtifactDeadLetter,
    Field(discriminator="artifact"),
]


class SemanticStageOutcome(str, Enum):
    COMPLETED = "completed"
    IDEMPOTENT_NOOP = "idempotent_noop"
    DEFERRED_BACKPRESSURED = "deferred_backpressured"
    PARKED_AWAITING_PREDECESSOR = "parked_awaiting_predecessor"
    REJECTED_DEAD_LETTER = "rejected_dead_letter"


class SemanticStageReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    completed_at: str
    cursor: str
    intent_digest: SemanticDigest
    outcome: SemanticStageOutcome
    output_digest: SemanticDigest


class SemanticStageTransition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    generation_checkpoint: SemanticGenerationCheckpointUpdate | None = None
    intent: SemanticStageIntent
    receipt: SemanticStageReceipt


class SemanticVector(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_digest: SemanticDigest
    binding_id: str
    dimension: Annotated[int, Field(ge=0)]
    generation: Annotated[int, Field(ge=0)]
    model_digest: str
    policy_digest: str
    preprocess_digest: str
    purpose_id: str
    source_entity_id: str
    source_revision: str
    values: list[float]
    values_digest: SemanticDigest
