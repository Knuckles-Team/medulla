# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: coordination calls.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import CapacityResourceClass, Digest256, LeasePriority, _EgOctets
from ..fleet_catalog import RenderedSkillPackage
from .shared_base_1 import (
    ControlLeaseStatus,
    ControlLeaseView,
    DevelopmentLaneQuotaCharge,
    GapStatus,
    ParamValue,
    ResourceRequirement,
)
from .shared_base_2 import NativeControlSchemaVersion
from .shared_bounded import DecisionJobRecord, TaskPlan, TaskPlanProposal
from .shared_mutation import MutationScopeIdentity
from .shared_work import (
    RequestContext,
    SubmitWorkItemRequest,
    WorkItemActor,
    WorkItemStatus,
    WorkItemSubmitter,
    WorkItemView,
)


class BlastRadius(str, Enum):
    LOCAL = "local"
    REPOSITORY = "repository"
    FLEET = "fleet"


class CapacityAcquireRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cost_budget_micros: Annotated[int, Field(ge=0)] | None = None
    demands: list[CapacityDemand]
    idempotency_key: str
    lease_id: str | None = None
    now_ms: Annotated[int, Field(ge=0)]
    owner_digest: str
    priority: LeasePriority
    queue_ttl_ms: Annotated[int, Field(ge=0)] | None = None
    schema_version: NativeControlSchemaVersion
    tenant_ref: str
    token_budget: Annotated[int, Field(ge=0)] | None = None
    ttl_ms: Annotated[int, Field(ge=0)]
    work_item_id: str


class CapacityAcquireResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    available: list[CapacityAvailability]
    decision: CapacityDecision
    leases: list[CapacityLease]
    message: str | None = None
    queue_position: Annotated[int, Field(ge=0)] | None = None
    schema_version: NativeControlSchemaVersion


class CapacityAvailability(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    available: Annotated[int, Field(ge=0)]
    cell_id: str
    requested: Annotated[int, Field(ge=0)]
    resource_class: CapacityResourceClass


class CapacityCell(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capacity: Annotated[int, Field(ge=0)]
    cell_id: str
    epoch: Annotated[int, Field(ge=0)]
    parent_id: str | None = None
    policy_digest: str
    reserved_floor: Annotated[int, Field(ge=0)]
    resource_class: CapacityResourceClass
    throttle: CapacityThrottle | None = None
    updated_at_ms: Annotated[int, Field(ge=0)]


class CapacityCellUpdateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cell: CapacityCell
    expected_epoch: Annotated[int, Field(ge=0)] | None = None
    now_ms: Annotated[int, Field(ge=0)]
    schema_version: NativeControlSchemaVersion


class CapacityCellUpdateResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cell: CapacityCell
    decision: CapacityDecision
    message: str | None = None
    schema_version: NativeControlSchemaVersion


class CapacityDecision(str, Enum):
    ACCEPTED = "accepted"
    REPLAYED = "replayed"
    RELEASED = "released"
    RENEWED = "renewed"
    RECLAIMED = "reclaimed"
    STARTED = "started"
    REVOKED = "revoked"
    EXHAUSTED = "exhausted"
    STALE_EPOCH = "stale_epoch"
    STALE_FENCE = "stale_fence"
    EXPIRED = "expired"
    NOT_FOUND = "not_found"
    IDEMPOTENCY_CONFLICT = "idempotency_conflict"
    INVALID = "invalid"
    BACKPRESSURE = "backpressure"


class CapacityDemand(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    amount: Annotated[int, Field(ge=0)]
    cell_id: str
    resource_class: CapacityResourceClass


class CapacityLease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_digest: str
    amount: Annotated[int, Field(ge=0)]
    cell_id: str
    cost_budget_micros: Annotated[int, Field(ge=0)] | None = None
    expires_at_ms: Annotated[int, Field(ge=0)]
    fence_token: Annotated[int, Field(ge=0)]
    idempotency_key: str
    issued_at_ms: Annotated[int, Field(ge=0)]
    lease_epoch: Annotated[int, Field(ge=0)]
    lease_id: str
    priority: LeasePriority
    queue_expires_at_ms: Annotated[int, Field(ge=0)] | None = None
    queue_seq: Annotated[int, Field(ge=0)] | None = None
    renewed_count: Annotated[int, Field(ge=0)]
    resource_class: CapacityResourceClass
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    state: CapacityLeaseState
    tenant_ref: str
    token_budget: Annotated[int, Field(ge=0)] | None = None
    transitions: list[CapacityTransitionRecord] = Field(default_factory=list)
    work_item_id: str


class CapacityLeaseState(str, Enum):
    REQUESTED = "requested"
    QUEUED = "queued"
    GRANTED = "granted"
    RUNNING = "running"
    RELEASED = "released"
    EXPIRED = "expired"
    REVOKED = "revoked"


class CapacityLeaseEvent(str, Enum):
    ENQUEUE = "Enqueue"
    GRANT = "Grant"
    START = "Start"
    RENEW = "Renew"
    RELEASE = "Release"
    EXPIRE = "Expire"
    REVOKE = "Revoke"


class CapacityTransitionRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_digest: str
    at_ms: Annotated[int, Field(ge=0)]
    cell_id: str
    event: CapacityLeaseEvent
    fence_token: Annotated[int, Field(ge=0)]
    from_: CapacityLeaseState = Field(..., alias="from")
    lease_id: str
    priority: LeasePriority
    queue_seq: Annotated[int, Field(ge=0)] | None = None
    to: CapacityLeaseState


class CapacityLeaseTransitions(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: list[CapacityTransitionRecord]
    lease_id: str


class CapacityLeaseFence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fence_token: Annotated[int, Field(ge=0)]
    lease_epoch: Annotated[int, Field(ge=0)]
    lease_id: str


class CapacityLeaseMutationRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    idempotency_key: str | None = None
    leases: list[CapacityLeaseFence]
    now_ms: Annotated[int, Field(ge=0)]
    owner_digest: str
    schema_version: NativeControlSchemaVersion
    tenant_ref: str
    ttl_ms: Annotated[int, Field(ge=0)] | None = None


class CapacityMutationResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: CapacityDecision
    leases: list[CapacityLease]
    message: str | None = None
    schema_version: NativeControlSchemaVersion


class CapacityReclaimRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cell_id: str | None = None
    cursor: str | None = None
    max_count: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]
    schema_version: NativeControlSchemaVersion
    tenant_ref: str


class CapacityReclaimResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: CapacityDecision
    next_cursor: str | None = None
    reclaimed_lease_ids: list[str]
    schema_version: NativeControlSchemaVersion


class CapacityStatusRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cell_id: str | None = None
    cursor: str | None = None
    lease_id: str | None = None
    max_count: Annotated[int, Field(ge=0)]
    schema_version: NativeControlSchemaVersion
    tenant_ref: str


class CapacityStatusResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cells: list[CapacityCell]
    leases: list[CapacityLease]
    next_cursor: str | None = None
    schema_version: NativeControlSchemaVersion
    transitions: list[CapacityLeaseTransitions] = Field(default_factory=list)


class CapacityThrottle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ceiling: Annotated[int, Field(ge=0)]
    history: list[ThrottleActionRecord]
    last_change_at_ms: Annotated[int, Field(ge=0)]
    last_window_end_ms: Annotated[int, Field(ge=0)]
    policy: CapacityThrottlePolicy


class CapacityThrottlePolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cooldown_ms: Annotated[int, Field(ge=0)]
    decrease_per_mille: Annotated[int, Field(ge=0)]
    error_budget_ppm: Annotated[int, Field(ge=0)]
    floor: Annotated[int, Field(ge=0)]
    increase_step: Annotated[int, Field(ge=0)]
    min_samples: Annotated[int, Field(ge=0)]
    recovery_ppm: Annotated[int, Field(ge=0)]


class CapacityThrottleRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cell_id: str
    now_ms: Annotated[int, Field(ge=0)]
    sample: ErrorBudgetSample
    schema_version: NativeControlSchemaVersion


class CapacityThrottleResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: ThrottleActionRecord
    cell: CapacityCell
    schema_version: NativeControlSchemaVersion


class CasWorkItemMetadataOutcome(str, Enum):
    APPLIED = "applied"
    CONFLICT = "conflict"
    NOT_FOUND = "not_found"


class CasWorkItemMetadataResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    outcome: CasWorkItemMetadataOutcome
    schema_version: CasWorkItemMetadataResultSchemaVersion
    work_item_id: str


class CasWorkItemMetadataResultSchemaVersion(str, Enum):
    V_1 = "1"


class CheckpointClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fencing_token: Annotated[int, Field(ge=0)]
    lease_epoch: Annotated[int, Field(ge=0)]
    worker_id: str


class CheckpointContent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content: str
    long_term: list[CheckpointMemoryRef]
    payload_digest: str
    short_term: list[CheckpointMemoryRef]


class CheckpointMemoryRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    document_id: str
    revision: Annotated[int, Field(ge=0)]


class ClaimWorkItemResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)] | None = None
    capability_digest: str | None = None
    catalog_digest: str | None = None
    changed_work_item_ids: list[str]
    claimed: bool
    delegation_id: str | None = None
    delegator_id: str | None = None
    fencing_token: Annotated[int, Field(ge=0)] | None = None
    kind: str | None = None
    lease_epoch: Annotated[int, Field(ge=0)] | None = None
    lease_expires_at_ms: Annotated[int, Field(ge=0)] | None = None
    lease_holder_ref: str | None = None
    max_attempts: Annotated[int, Field(ge=0)] | None = None
    model_digest: str | None = None
    payload_ref: str | None = None
    policy_digest: str | None = None
    reason: ClaimWorkItemResultReason
    schema_version: ClaimWorkItemResultSchemaVersion
    selected_agent_id: str | None = None
    submitter: WorkItemSubmitter | None = None
    tenant_in_flight: Annotated[int, Field(ge=0)] | None = None
    work_item_id: str | None = None


class ClaimWorkItemResultReason(str, Enum):
    CLAIMED = "claimed"
    EMPTY = "empty"
    TENANT_QUOTA = "tenant_quota"


class ClaimWorkItemResultSchemaVersion(str, Enum):
    V_1 = "1"


class ControlLeasePage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    leases: list[ControlLeaseView]
    next_cursor: str | None = None


class ControlLeaseTransition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    lease: ControlLeaseView | None = None
    outcome: ControlLeaseTransitionOutcome


class ControlLeaseTransitionOutcome(str, Enum):
    APPLIED = "applied"
    CONFLICT = "conflict"
    NOT_FOUND = "not_found"


class CurrentPlanPublished(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    payload_digest: str
    revision: Annotated[int, Field(ge=0)]
    run_id: str


class CurrentPlanSnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expires_at_ms: Annotated[int, Field(ge=0)]
    items: list[PlanItem]
    observed_at_ms: Annotated[int, Field(ge=0)]
    revision: Annotated[int, Field(ge=0)]
    run_id: str
    task_plan: TaskPlan | None = None


class DevelopmentLaneCleanupCompleteRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)]
    cleanup_attempt: Annotated[int, Field(ge=0)]
    cleanup_fencing_token: Annotated[int, Field(ge=0)]
    cleanup_lease_epoch: Annotated[int, Field(ge=0)]
    cleanup_work_item_fence: str
    cleanup_work_item_id: str
    expected_hold_revision: Annotated[int, Field(ge=0)]
    fencing_token: Annotated[int, Field(ge=0)]
    hold_id: str
    idempotency_key: str
    lease_epoch: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]
    owner_id: str
    removal_proof_ref: str
    schema_version: DevelopmentLaneCleanupCompleteRequestSchemaVersion
    tenant_ref: str
    work_item_fence: str
    work_item_id: str


class DevelopmentLaneCleanupCompleteRequestSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneCleanupCompleteResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    decision: DevelopmentLaneCleanupCompleteResultDecision
    hold: DevelopmentLaneHold | None = None
    hold_revision: Annotated[int, Field(ge=0)]
    lifecycle_revision: Annotated[int, Field(ge=0)]
    quota_charge: DevelopmentLaneQuotaCharge | None = None
    schema_version: DevelopmentLaneCleanupCompleteResultSchemaVersion
    tombstone: bool


class DevelopmentLaneCleanupCompleteResultDecision(str, Enum):
    ACCEPTED = "accepted"
    IDEMPOTENT = "idempotent"
    STALE = "stale"
    CONFLICT = "conflict"
    INPUT_CONFLICT = "input_conflict"
    QUOTA = "quota"
    POLICY = "policy"
    DRAINED = "drained"
    NOT_FOUND = "not_found"
    WRONG_KIND = "wrong_kind"
    WRONG_TENANT = "wrong_tenant"
    WRONG_OWNER = "wrong_owner"
    WRONG_ATTEMPT = "wrong_attempt"
    WRONG_LEASE_EPOCH = "wrong_lease_epoch"
    WRONG_FENCE = "wrong_fence"
    EXPIRED = "expired"
    TERMINAL = "terminal"
    CLEANUP_REQUIRED = "cleanup_required"
    EXCLUSIVITY = "exclusivity"
    INVALID = "invalid"


class DevelopmentLaneCleanupCompleteResultSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneFinishRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)]
    expected_hold_revision: Annotated[int, Field(ge=0)]
    fencing_token: Annotated[int, Field(ge=0)]
    hold_id: str
    idempotency_key: str
    lease_epoch: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]
    owner_id: str
    schema_version: DevelopmentLaneFinishRequestSchemaVersion
    tenant_ref: str
    terminal_state: DevelopmentLaneFinishRequestTerminalState
    work_item_fence: str
    work_item_id: str


class DevelopmentLaneFinishRequestSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneFinishRequestTerminalState(str, Enum):
    SUCCEEDED = "succeeded"
    FAILED = "failed"
    CANCELLED = "cancelled"
    DEAD_LETTER = "dead_letter"


class DevelopmentLaneFinishResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    decision: DevelopmentLaneFinishResultDecision
    hold: DevelopmentLaneHold | None = None
    hold_revision: Annotated[int, Field(ge=0)]
    lifecycle_revision: Annotated[int, Field(ge=0)]
    quota_charge: DevelopmentLaneQuotaCharge | None = None
    schema_version: DevelopmentLaneFinishResultSchemaVersion
    tombstone: bool


class DevelopmentLaneFinishResultDecision(str, Enum):
    ACCEPTED = "accepted"
    IDEMPOTENT = "idempotent"
    STALE = "stale"
    CONFLICT = "conflict"
    INPUT_CONFLICT = "input_conflict"
    QUOTA = "quota"
    POLICY = "policy"
    DRAINED = "drained"
    NOT_FOUND = "not_found"
    WRONG_KIND = "wrong_kind"
    WRONG_TENANT = "wrong_tenant"
    WRONG_OWNER = "wrong_owner"
    WRONG_ATTEMPT = "wrong_attempt"
    WRONG_LEASE_EPOCH = "wrong_lease_epoch"
    WRONG_FENCE = "wrong_fence"
    EXPIRED = "expired"
    TERMINAL = "terminal"
    CLEANUP_REQUIRED = "cleanup_required"
    EXCLUSIVITY = "exclusivity"
    INVALID = "invalid"


class DevelopmentLaneFinishResultSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneHold(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    active_count_charged: bool
    allocation_revision: Annotated[int, Field(ge=0)]
    attempt: Annotated[int, Field(ge=0)]
    base_ref: str
    base_sha: str
    branch: str
    cleanup_attempt: Annotated[int, Field(ge=0)] | None = None
    cleanup_fencing_token: Annotated[int, Field(ge=0)] | None = None
    cleanup_lease_epoch: Annotated[int, Field(ge=0)] | None = None
    cleanup_revision: Annotated[int, Field(ge=0)]
    cleanup_work_item_fence: str | None = None
    cleanup_work_item_id: str | None = None
    expires_at_ms: Annotated[int, Field(ge=0)]
    fairness_group: str
    fencing_token: Annotated[int, Field(ge=0)]
    hold_id: str
    hold_revision: Annotated[int, Field(ge=0)]
    host_ref: str
    host_target_alias: str | None = None
    host_target_kind: DevelopmentLaneHoldHostTargetKind
    input_fingerprint: str
    lane_id: str
    last_renewed_at_ms: Annotated[int, Field(ge=0)]
    lease_epoch: Annotated[int, Field(ge=0)]
    lifecycle_revision: Annotated[int, Field(ge=0)]
    observed_disk_bytes: Annotated[int, Field(ge=0)]
    owner_id: str
    predicted_disk_bytes: Annotated[int, Field(ge=0)]
    quota_charge: DevelopmentLaneQuotaCharge
    quota_policy_name: str
    quota_policy_version: str
    repository_id: str
    request_id: str
    retained_disk_bytes: Annotated[int, Field(ge=0)]
    schema_version: DevelopmentLaneHoldSchemaVersion
    session_id: str
    state: DevelopmentLaneHoldState
    tenant_ref: str
    tombstone: bool
    work_item_fence: str
    work_item_id: str
    workspace_ref: str
    worktree_locator: str


class DevelopmentLaneHoldHostTargetKind(str, Enum):
    LOCAL = "local"
    INVENTORY_ALIAS = "inventory_alias"


class DevelopmentLaneHoldSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneHoldState(str, Enum):
    ACTIVE = "active"
    EXPIRED = "expired"
    CLEANUP_PENDING = "cleanup_pending"
    CLEANED = "cleaned"
    ABSENT = "absent"


class DevelopmentLaneObserveRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)]
    expected_hold_revision: Annotated[int, Field(ge=0)]
    fencing_token: Annotated[int, Field(ge=0)]
    hold_id: str
    idempotency_key: str
    lease_epoch: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]
    observation_revision: Annotated[int, Field(ge=0)]
    observed_disk_bytes: Annotated[int, Field(ge=0)]
    owner_id: str
    schema_version: DevelopmentLaneObserveRequestSchemaVersion
    tenant_ref: str
    work_item_fence: str
    work_item_id: str


class DevelopmentLaneObserveRequestSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneObserveResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    decision: DevelopmentLaneObserveResultDecision
    hold: DevelopmentLaneHold | None = None
    hold_revision: Annotated[int, Field(ge=0)]
    lifecycle_revision: Annotated[int, Field(ge=0)]
    quota_charge: DevelopmentLaneQuotaCharge | None = None
    schema_version: DevelopmentLaneObserveResultSchemaVersion
    tombstone: bool


class DevelopmentLaneObserveResultDecision(str, Enum):
    ACCEPTED = "accepted"
    IDEMPOTENT = "idempotent"
    STALE = "stale"
    CONFLICT = "conflict"
    INPUT_CONFLICT = "input_conflict"
    QUOTA = "quota"
    POLICY = "policy"
    DRAINED = "drained"
    NOT_FOUND = "not_found"
    WRONG_KIND = "wrong_kind"
    WRONG_TENANT = "wrong_tenant"
    WRONG_OWNER = "wrong_owner"
    WRONG_ATTEMPT = "wrong_attempt"
    WRONG_LEASE_EPOCH = "wrong_lease_epoch"
    WRONG_FENCE = "wrong_fence"
    EXPIRED = "expired"
    TERMINAL = "terminal"
    CLEANUP_REQUIRED = "cleanup_required"
    EXCLUSIVITY = "exclusivity"
    INVALID = "invalid"


class DevelopmentLaneObserveResultSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneQueryRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    hold_id: str
    now_ms: Annotated[int, Field(ge=0)]
    schema_version: DevelopmentLaneQueryRequestSchemaVersion
    tenant_ref: str


class DevelopmentLaneQueryRequestSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneQueryResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: DevelopmentLaneQueryResultDecision
    hold: DevelopmentLaneHold | None = None
    hold_revision: Annotated[int, Field(ge=0)]
    lifecycle_revision: Annotated[int, Field(ge=0)]
    schema_version: DevelopmentLaneQueryResultSchemaVersion
    tombstone: bool


class DevelopmentLaneQueryResultDecision(str, Enum):
    ACCEPTED = "accepted"
    IDEMPOTENT = "idempotent"
    STALE = "stale"
    CONFLICT = "conflict"
    INPUT_CONFLICT = "input_conflict"
    QUOTA = "quota"
    POLICY = "policy"
    DRAINED = "drained"
    NOT_FOUND = "not_found"
    WRONG_KIND = "wrong_kind"
    WRONG_TENANT = "wrong_tenant"
    WRONG_OWNER = "wrong_owner"
    WRONG_ATTEMPT = "wrong_attempt"
    WRONG_LEASE_EPOCH = "wrong_lease_epoch"
    WRONG_FENCE = "wrong_fence"
    EXPIRED = "expired"
    TERMINAL = "terminal"
    CLEANUP_REQUIRED = "cleanup_required"
    EXCLUSIVITY = "exclusivity"
    INVALID = "invalid"


class DevelopmentLaneQueryResultSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneRenewRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)]
    expected_hold_revision: Annotated[int, Field(ge=0)]
    fencing_token: Annotated[int, Field(ge=0)]
    hold_id: str
    idempotency_key: str
    lease_epoch: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]
    owner_id: str
    schema_version: DevelopmentLaneRenewRequestSchemaVersion
    tenant_ref: str
    ttl_ms: Annotated[int, Field(ge=0)]
    work_item_fence: str
    work_item_id: str


class DevelopmentLaneRenewRequestSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneRenewResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    decision: DevelopmentLaneRenewResultDecision
    hold: DevelopmentLaneHold | None = None
    hold_revision: Annotated[int, Field(ge=0)]
    lifecycle_revision: Annotated[int, Field(ge=0)]
    quota_charge: DevelopmentLaneQuotaCharge | None = None
    schema_version: DevelopmentLaneRenewResultSchemaVersion
    tombstone: bool


class DevelopmentLaneRenewResultDecision(str, Enum):
    ACCEPTED = "accepted"
    IDEMPOTENT = "idempotent"
    STALE = "stale"
    CONFLICT = "conflict"
    INPUT_CONFLICT = "input_conflict"
    QUOTA = "quota"
    POLICY = "policy"
    DRAINED = "drained"
    NOT_FOUND = "not_found"
    WRONG_KIND = "wrong_kind"
    WRONG_TENANT = "wrong_tenant"
    WRONG_OWNER = "wrong_owner"
    WRONG_ATTEMPT = "wrong_attempt"
    WRONG_LEASE_EPOCH = "wrong_lease_epoch"
    WRONG_FENCE = "wrong_fence"
    EXPIRED = "expired"
    TERMINAL = "terminal"
    CLEANUP_REQUIRED = "cleanup_required"
    EXCLUSIVITY = "exclusivity"
    INVALID = "invalid"


class DevelopmentLaneRenewResultSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    decision: DevelopmentLaneResultDecision
    hold: DevelopmentLaneHold | None = None
    hold_revision: Annotated[int, Field(ge=0)]
    lifecycle_revision: Annotated[int, Field(ge=0)]
    quota_charge: DevelopmentLaneQuotaCharge | None = None
    schema_version: DevelopmentLaneResultSchemaVersion
    tombstone: bool


class DevelopmentLaneResultDecision(str, Enum):
    ACCEPTED = "accepted"
    IDEMPOTENT = "idempotent"
    STALE = "stale"
    CONFLICT = "conflict"
    INPUT_CONFLICT = "input_conflict"
    QUOTA = "quota"
    POLICY = "policy"
    DRAINED = "drained"
    NOT_FOUND = "not_found"
    WRONG_KIND = "wrong_kind"
    WRONG_TENANT = "wrong_tenant"
    WRONG_OWNER = "wrong_owner"
    WRONG_ATTEMPT = "wrong_attempt"
    WRONG_LEASE_EPOCH = "wrong_lease_epoch"
    WRONG_FENCE = "wrong_fence"
    EXPIRED = "expired"
    TERMINAL = "terminal"
    CLEANUP_REQUIRED = "cleanup_required"
    EXCLUSIVITY = "exclusivity"
    INVALID = "invalid"


class DevelopmentLaneResultSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneStatusRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    hold_id: str | None = None
    lane_id: str | None = None
    limit: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]
    schema_version: DevelopmentLaneStatusRequestSchemaVersion
    tenant_ref: str
    work_item_id: str | None = None


class DevelopmentLaneStatusRequestSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneStatusResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    complete: bool
    counters: DevelopmentLaneQuotaCharge
    holds: list[DevelopmentLaneHold]
    next_cursor: str | None = None
    schema_version: DevelopmentLaneStatusResultSchemaVersion
    tenant_active_count: Annotated[int, Field(ge=0)]
    tenant_retained_disk_bytes: Annotated[int, Field(ge=0)]
    tombstone: bool


class DevelopmentLaneStatusResultSchemaVersion(str, Enum):
    V_1 = "1"


class EnrichmentBudgetReservation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end_index: Annotated[int, Field(ge=0)]
    expected_next_index: Annotated[int, Field(ge=0)]
    expected_page_number: Annotated[int, Field(ge=0)]
    expected_remaining_units: Annotated[int, Field(ge=0)]
    page_key: str
    reserve_units: Annotated[int, Field(ge=0)]
    schema_version: NativeControlSchemaVersion
    snapshot_digest: str
    source_envelope: str
    total_budget_units: Annotated[int, Field(ge=0)]


class ErrorBudgetSample(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    errors: Annotated[int, Field(ge=0)]
    requests: Annotated[int, Field(ge=0)]
    window_end_ms: Annotated[int, Field(ge=0)]


class GapEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    generation: Annotated[int, Field(ge=0)]
    kind: str
    recorded_at_ms: Annotated[int, Field(ge=0)]
    reference: str


class GapEvidenceInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    kind: str
    reference: str


class GapListRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    limit: Annotated[int, Field(ge=0)]
    source: str | None = None
    status: GapStatus | None = None
    tenant: str


class GapPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    gaps: list[GapView]
    next_cursor: str | None = None


class GapSettleOutcome(str, Enum):
    RESOLVED = "resolved"
    DEFERRED = "deferred"
    RECORDED = "recorded"
    PENDING = "pending"
    UNCHANGED = "unchanged"
    NOT_FOUND = "not_found"


class GapSettleRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    gap_id: str
    idempotency_key: str
    tenant: str


class GapSettled(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    gap: GapView | None = None
    outcome: GapSettleOutcome


class GapTransitionOutcome(str, Enum):
    APPLIED = "applied"
    CONFLICT = "conflict"
    NOT_FOUND = "not_found"


class GapTransitionRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_revision: Annotated[int, Field(ge=0)]
    gap_id: str
    idempotency_key: str
    reference: str
    tenant: str
    to: GapTransitionTarget


class GapTransitionTarget(str, Enum):
    SPECIFIED = "specified"
    RESOLVED = "resolved"
    DEFERRED = "deferred"


class GapTransitioned(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    gap: GapView | None = None
    outcome: GapTransitionOutcome


class GapUpsertOutcome(str, Enum):
    CREATED = "created"
    MERGED = "merged"
    REOPENED = "reopened"
    UNCHANGED = "unchanged"


class GapUpsertRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    concept_ids: list[str] = Field(default_factory=list)
    domain: str | None = None
    evidence: list[GapEvidenceInput]
    gap_id: str
    idempotency_key: str
    severity_ppm: Annotated[int, Field(ge=0)]
    signature: str
    source: str
    statement: str
    tenant: str
    work: GapWorkSpec


class GapUpserted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    gap: GapView
    outcome: GapUpsertOutcome
    work_item_created: bool


class GapView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    concept_ids: list[str]
    created_at_ms: Annotated[int, Field(ge=0)]
    domain: str
    evidence: list[GapEvidence]
    evidence_count: Annotated[int, Field(ge=0)]
    gap_id: str
    generation: Annotated[int, Field(ge=0)]
    offer: WorkOfferView | None = None
    offer_version: Annotated[int, Field(ge=0)]
    priority_bucket: Annotated[int, Field(ge=0, le=255)]
    revision: Annotated[int, Field(ge=0)]
    severity_ppm: Annotated[int, Field(ge=0)]
    signature: str
    source: str
    spec_refs: list[str]
    statement: str
    status: GapStatus
    updated_at_ms: Annotated[int, Field(ge=0)]
    work: GapWorkSpec
    work_item_id: str


class GapWorkSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: str
    max_attempts: Annotated[int, Field(ge=0)]


class GetRunCheckpointRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_id: str
    current_claim: CheckpointClaim | None = None
    run_id: str
    tenant: str
    work_item_id: str


class GraphResourceStats(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges: Annotated[int, Field(ge=0)]
    graph: str
    hibernated: bool
    memory_bytes: Annotated[int, Field(ge=0)]
    nodes: Annotated[int, Field(ge=0)]
    tenant: str


class HostStartBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    configuration_digest: str
    interfaces: HostStartInterfaces
    policy_revision: str
    principal_ref: str
    session_expires_at_ms: Annotated[int, Field(ge=0)]
    session_ref: str
    web_logs: bool
    workspace_ref: str


class HostStartInterfaces(str, Enum):
    TERMINAL = "terminal"
    WEB = "web"
    BOTH = "both"


class IssueHostStartGrantRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding: HostStartBinding
    expires_at_ms: Annotated[int, Field(ge=0)]
    idempotency_key: str
    lease_id: str
    tenant: str


class LeaseRenewalRefusal(str, Enum):
    MISSING = "missing"
    FENCED = "fenced"


class ListControlLeasesRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    grant_match: dict[str, Any] | None = None
    kind: str | None = None
    limit: Annotated[int, Field(ge=0)]
    status: ControlLeaseStatus | None = None
    tenant: str


class MethodClaimNext(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ClaimNext"]
    params: MethodClaimNextParams


class MethodAcquireCapacity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AcquireCapacity"]
    params: MethodAcquireCapacityParams


class MethodRenewCapacity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RenewCapacity"]
    params: MethodRenewCapacityParams


class MethodReleaseCapacity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ReleaseCapacity"]
    params: MethodReleaseCapacityParams


class MethodReclaimExpiredCapacity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ReclaimExpiredCapacity"]
    params: MethodReclaimExpiredCapacityParams


class MethodReconcileCapacity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ReconcileCapacity"]
    params: MethodReconcileCapacityParams


class MethodCapacityStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CapacityStatus"]
    params: MethodCapacityStatusParams


class MethodUpdateCapacityCell(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["UpdateCapacityCell"]
    params: MethodUpdateCapacityCellParams


class MethodThrottleCapacityCell(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ThrottleCapacityCell"]
    params: MethodThrottleCapacityCellParams


class MethodSubmitWorkItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SubmitWorkItem"]
    params: MethodSubmitWorkItemParams


class MethodSubmitWorkItems(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SubmitWorkItems"]
    params: MethodSubmitWorkItemsParams


class MethodMintWorkItemClaimCapability(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MintWorkItemClaimCapability"]
    params: MethodMintWorkItemClaimCapabilityParams


class MethodVerifyWorkItemClaimCapability(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["VerifyWorkItemClaimCapability"]
    params: MethodVerifyWorkItemClaimCapabilityParams


class MethodRenewWorkItemLease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RenewWorkItemLease"]
    params: MethodRenewWorkItemLeaseParams


class MethodCancelWorkItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CancelWorkItem"]
    params: MethodCancelWorkItemParams


class MethodDeferWorkItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeferWorkItem"]
    params: MethodDeferWorkItemParams


class MethodReserveWorkItemResources(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ReserveWorkItemResources"]
    params: MethodReserveWorkItemResourcesParams


class MethodReleaseWorkItemResources(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ReleaseWorkItemResources"]
    params: MethodReleaseWorkItemResourcesParams


class MethodReclaimWorkItemResources(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ReclaimWorkItemResources"]
    params: MethodReclaimWorkItemResourcesParams


class MethodQueryWorkItemReservation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["QueryWorkItemReservation"]
    params: MethodQueryWorkItemReservationParams


class MethodResourceReservationStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ResourceReservationStatus"]
    params: MethodResourceReservationStatusParams


class MethodUpdateResourceHost(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["UpdateResourceHost"]
    params: MethodUpdateResourceHostParams


class MethodRenewDevelopmentLane(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RenewDevelopmentLane"]
    params: MethodRenewDevelopmentLaneParams


class MethodObserveDevelopmentLane(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ObserveDevelopmentLane"]
    params: MethodObserveDevelopmentLaneParams


class MethodFinishDevelopmentLane(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinishDevelopmentLane"]
    params: MethodFinishDevelopmentLaneParams


class MethodCleanupDevelopmentLane(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CleanupDevelopmentLane"]
    params: MethodCleanupDevelopmentLaneParams


class MethodQueryDevelopmentLane(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["QueryDevelopmentLane"]
    params: MethodQueryDevelopmentLaneParams


class MethodDevelopmentLaneStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DevelopmentLaneStatus"]
    params: MethodDevelopmentLaneStatusParams


class MethodResourceStatsPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ResourceStatsPage"]
    params: MethodResourceStatsPageParams


class MethodPublishRunCheckpoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PublishRunCheckpoint"]
    params: MethodPublishRunCheckpointParams


class MethodGetRunCheckpoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetRunCheckpoint"]
    params: MethodGetRunCheckpointParams


class MethodPublishCurrentPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PublishCurrentPlan"]
    params: MethodPublishCurrentPlanParams


class MethodGetCurrentPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetCurrentPlan"]
    params: MethodGetCurrentPlanParams


class MethodGetSessionUsage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetSessionUsage"]
    params: MethodGetSessionUsageParams


class MethodDowntimeSelections(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DowntimeSelections"]
    params: MethodDowntimeSelectionsParams


class MethodGetRunWorkItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetRunWorkItem"]
    params: MethodGetRunWorkItemParams


class MethodGetWorkItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetWorkItem"]
    params: MethodGetWorkItemParams


class MethodListWorkItemTransitions(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ListWorkItemTransitions"]
    params: MethodListWorkItemTransitionsParams


class MethodListWorkItems(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ListWorkItems"]
    params: MethodListWorkItemsParams


class MethodGetWorkItemOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetWorkItemOutcome"]
    params: MethodGetWorkItemOutcomeParams


class MethodIssueHostStartGrant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IssueHostStartGrant"]
    params: MethodIssueHostStartGrantParams


class MethodGetControlLease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetControlLease"]
    params: MethodGetControlLeaseParams


class MethodListControlLeases(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ListControlLeases"]
    params: MethodListControlLeasesParams


class MethodGapUpsert(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GapUpsert"]
    params: MethodGapUpsertParams


class MethodGapTransition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GapTransition"]
    params: MethodGapTransitionParams


class MethodGapSettle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GapSettle"]
    params: MethodGapSettleParams


class MethodWorkOfferPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["WorkOfferPut"]
    params: MethodWorkOfferPutParams


class MethodGapGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GapGet"]
    params: MethodGapGetParams


class MethodGapList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GapList"]
    params: MethodGapListParams


class MethodRetireSealedRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RetireSealedRecord"]
    params: MethodRetireSealedRecordParams


class MethodActionSubmit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ActionSubmit"]
    params: MethodActionSubmitParams


class MethodActionList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ActionList"]
    params: MethodActionListParams


class MethodGetAdmittedRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetAdmittedRequest"]
    params: MethodGetAdmittedRequestParams


class MethodGetEffectReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetEffectReceipt"]
    params: MethodGetEffectReceiptParams


class MethodGetShardWriterWidth(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetShardWriterWidth"]
    params: MethodGetShardWriterWidthParams


class MethodMarkWorkItemEffectStarted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MarkWorkItemEffectStarted"]
    params: MethodMarkWorkItemEffectStartedParams


class MethodRecordEffectReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RecordEffectReceipt"]
    params: MethodRecordEffectReceiptParams


class MethodSubmitAdmittedRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SubmitAdmittedRequest"]
    params: MethodSubmitAdmittedRequestParams


class MethodFailureIngest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FailureIngest"]
    params: MethodFailureIngestParams


class MethodPublishSkillPackage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PublishSkillPackage"]
    params: MethodPublishSkillPackageParams


class MethodProcessCompile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProcessCompile"]
    params: MethodProcessCompileParams


class MethodProcessDocumentImport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProcessDocumentImport"]
    params: MethodProcessDocumentImportParams


class MethodProcessModelImport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProcessModelImport"]
    params: MethodProcessModelImportParams


class MethodProcessDocumentExport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProcessDocumentExport"]
    params: MethodProcessDocumentExportParams


class MethodRunMetrics(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RunMetrics"]
    params: MethodRunMetricsParams


class MethodNodeBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["NodeBody"]
    params: MethodNodeBodyParams


class MethodRunTraceExport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RunTraceExport"]
    params: MethodRunTraceExportParams


class MethodIndexHarnessSessionBatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IndexHarnessSessionBatch"]
    params: MethodIndexHarnessSessionBatchParams


class MethodProcessModelDeploy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProcessModelDeploy"]
    params: MethodProcessModelDeployParams


class MethodProcessModelExport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProcessModelExport"]
    params: MethodProcessModelExportParams


class MethodObservationState(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ObservationState"]
    params: MethodObservationStateParams


class MethodHarnessEdit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["HarnessEdit"]
    params: MethodHarnessEditParams


class MethodTraceCritique(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TraceCritique"]
    params: MethodTraceCritiqueParams


class MethodTaskQueueEnqueue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TaskQueueEnqueue"]
    params: MethodTaskQueueEnqueueParams


class MethodIngestEnqueue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IngestEnqueue"]
    params: MethodIngestEnqueueParams


class MethodIngestQueueDepth(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IngestQueueDepth"]
    params: MethodIngestQueueDepthParams


class MethodTaskQueueClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TaskQueueClaim"]
    params: MethodTaskQueueClaimParams


class MethodTaskQueueRenew(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TaskQueueRenew"]
    params: MethodTaskQueueRenewParams


class MethodDeadLetterList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeadLetterList"]
    params: MethodDeadLetterListParams


class MethodDeadLetterRedrive(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeadLetterRedrive"]
    params: MethodDeadLetterRedriveParams


class MethodWorkerRegister(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["WorkerRegister"]
    params: MethodWorkerRegisterParams


class MethodAdmitWorkerTask(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AdmitWorkerTask"]
    params: MethodAdmitWorkerTaskParams


class MethodStartSourceDrain(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StartSourceDrain"]
    params: MethodStartSourceDrainParams


class MethodSourceDrainStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SourceDrainStatus"]
    params: MethodSourceDrainStatusParams


class ScmFeedbackKind(str, Enum):
    """The delivery-plane feedback kind (MEDULLA-SDLC-R019); the retrieval
    plane's same-named enum stays `FeedbackKind`."""

    check_changed = "check_changed"
    review_submitted = "review_submitted"
    review_comment = "review_comment"
    conversation_comment = "conversation_comment"
    proposal_merged = "proposal_merged"
    proposal_closed = "proposal_closed"
    proposal_reopened = "proposal_reopened"
    head_pushed = "head_pushed"
    policy_changed = "policy_changed"


class InputSource(str, Enum):
    person = "person"
    automation = "automation"


class DeliveryReportState(str, Enum):
    progress = "progress"
    waiting = "waiting"
    ready = "ready"
    blocked = "blocked"
    failed = "failed"
    dropped = "dropped"


class ProposalDecision(str, Enum):
    approve = "approve"
    reject = "reject"


class AnnHubPruning(str, Enum):
    disabled = "disabled"
    enabled = "enabled"


class ScmFeedbackEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admitted_principal: str | None = None
    connector: str
    event_id: str
    failed: bool = False
    kind: ScmFeedbackKind
    observed_at: int
    proposal_id: str
    source: InputSource
    summary: str


class DeliveryListRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    repo: str | None = None


class DeliveryReportWrite(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    assignment_id: str
    delivery_id: str
    evidence: list[str]
    proposal: str | None = None
    question: str | None = None
    state: DeliveryReportState
    summary: str


class DeliveryRespondRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer: str
    delivery_id: str


class DeliveryRetryRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    delivery_id: str
    run_trace_id: str


class DeliveryRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    delivery_id: str


class GoalTargetRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    kind: Literal["row"]
    repo: str


class GoalTargetCompetencyQuestion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    kind: Literal["competency_question"]


GoalTarget = Annotated[
    GoalTargetRow | GoalTargetCompetencyQuestion,
    Field(discriminator="kind"),
]


class Goal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    project: str
    statement: str
    targets: list[GoalTarget]


class PullRequestTarget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base: str
    head: str


class ProposalDecideRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: ProposalDecision
    id: str
    pull_request: PullRequestTarget | None = None
    reason: str
    reviewer: str


class RetentionMark(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    retain_until_ms: int


class InvalidationMark(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    invalidated_at_ms: int
    reason: str


class VisualObservation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    captured_at: str
    content_digest: str
    content_ref: str
    frame_id: str | None = None
    invalidation: InvalidationMark | None = None
    modality: str
    observation_id: str
    request_id: str
    retention: RetentionMark | None = None
    run_id: str
    schema_revision: int
    sequence: int | None = None
    source_operation_id: str
    tenant_id: str


class OrchestrationLimits(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    projection_batch: int = 100


class IngestRetryLimits(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base_delay_ms: int = 1000
    jitter_milli: int = 200
    max_attempts: int = 5
    max_delay_ms: int = 60000


class SchedulerConfig(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    """The scheduler knob bundle `SetSchedulerConfig` writes (R076.2)."""

    admit_retry_ms: int = 500
    analytics_lease_ms: int = 60000
    analytics_poll_ms: int = 250
    analytics_slots: int = 1
    analytics_workers: int = 1
    ann_hub_pruning: AnnHubPruning = AnnHubPruning.disabled
    ann_storage_ceiling_bytes: int = 2147483648
    architecture_view_max_containers: int = 512
    changeset_max_blob_bytes: int = 134217728
    cores_per_mille: int = 360
    document_max_bytes: int = 67108864
    enrich_timeout_ms: int = 5000
    history_confidence_floor_milli: int = 300
    history_max_commits: int = 100000
    history_max_files_per_commit: int = 200
    history_support_floor: int = 3
    hydration_scope_cap: int = 10000
    hydration_split_target_files: int = 2000
    index_max_working_bytes: int = 1073741824
    ingest_retry: IngestRetryLimits = Field(default_factory=IngestRetryLimits)
    lane_floors: dict[str, int] = Field(default_factory=dict)
    max_queue_depth: int
    memory_per_worker_bytes: int = 3221225472
    orchestration_limits: OrchestrationLimits = Field(
        default_factory=lambda: OrchestrationLimits(projection_batch=100),
    )
    process_compile_max_nodes: int = 100000
    process_document_max_bytes: int = 16777216
    process_document_max_depth: int = 64
    process_import_max_elements: int = 100000
    retry_after_ms: int = 250
    task_lease_ms: int = 60000
    total_workers: int
    tree_checkpoint_interval: int = 1000
    worker_ttl_ms: int = 30000


class CapacityRevokeRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    lease_id: str
    now_ms: Annotated[int, Field(ge=0)]
    reason: str
    schema_version: NativeControlSchemaVersion
    tenant_ref: str


class SynthesizeSearchTaskRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    answer_node: str
    graph: str
    schema_version: int
    tenant_id: str


class MethodDeliveryFeedbackParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    event: ScmFeedbackEvent


class MethodDeliveryListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DeliveryListRequest


class MethodDeliveryReportParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    write: DeliveryReportWrite


class MethodDeliveryRespondParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DeliveryRespondRequest


class MethodDeliveryRetryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DeliveryRetryRequest


class MethodDeliveryStatusParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DeliveryRef


class MethodDeliveryStopParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DeliveryRef


class MethodGoalPutParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    goal: Goal


class MethodProposalDecideParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ProposalDecideRequest


class MethodPutObservationParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    observation: VisualObservation


class MethodRevokeCapacityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CapacityRevokeRequest


class MethodSetSchedulerConfigParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    config: SchedulerConfig


class MethodStartCapacityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CapacityLeaseMutationRequest


class MethodSynthesizeSearchTaskParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: SynthesizeSearchTaskRequest


class MethodWorkerHeartbeatParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    worker_id: str


class MethodDeliveryFeedback(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeliveryFeedback"]
    params: MethodDeliveryFeedbackParams


class MethodDeliveryList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeliveryList"]
    params: MethodDeliveryListParams


class MethodDeliveryReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeliveryReport"]
    params: MethodDeliveryReportParams


class MethodDeliveryRespond(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeliveryRespond"]
    params: MethodDeliveryRespondParams


class MethodDeliveryRetry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeliveryRetry"]
    params: MethodDeliveryRetryParams


class MethodDeliveryStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeliveryStatus"]
    params: MethodDeliveryStatusParams


class MethodDeliveryStop(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DeliveryStop"]
    params: MethodDeliveryStopParams


class MethodGoalPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GoalPut"]
    params: MethodGoalPutParams


class MethodProposalDecide(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProposalDecide"]
    params: MethodProposalDecideParams


class MethodPutObservation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["PutObservation"]
    params: MethodPutObservationParams


class MethodRevokeCapacity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RevokeCapacity"]
    params: MethodRevokeCapacityParams


class MethodSetSchedulerConfig(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SetSchedulerConfig"]
    params: MethodSetSchedulerConfigParams


class MethodStartCapacity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StartCapacity"]
    params: MethodStartCapacityParams


class MethodSynthesizeSearchTask(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SynthesizeSearchTask"]
    params: MethodSynthesizeSearchTaskParams


class MethodWorkerHeartbeat(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["WorkerHeartbeat"]
    params: MethodWorkerHeartbeatParams


class MethodAcquireCapacityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CapacityAcquireRequest


class MethodCancelWorkItemParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    canceller: WorkItemActor | None = None
    idempotency_key: str
    now_ms: Annotated[int, Field(ge=0)]
    reason_ref: str | None = None
    tenant: str
    work_item_id: str


class MethodCapacityStatusParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CapacityStatusRequest


class MethodClaimNextParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    label: str
    updates_msgpack: _EgOctets


class MethodCleanupDevelopmentLaneParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DevelopmentLaneCleanupCompleteRequest


class MethodDeferWorkItemParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fencing_token: Annotated[int, Field(ge=0)]
    idempotency_key: str
    lease_epoch: Annotated[int, Field(ge=0)]
    next_retry_at_ms: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]
    reason_ref: str | None = None
    tenant: str
    work_item_id: str
    worker_id: str


class MethodDevelopmentLaneStatusParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DevelopmentLaneStatusRequest


class MethodFinishDevelopmentLaneParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DevelopmentLaneFinishRequest


class MethodGapGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    gap_id: str
    tenant: str


class MethodGapListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: GapListRequest


class MethodGapSettleParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: GapSettleRequest


class MethodGapTransitionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: GapTransitionRequest


class MethodGapUpsertParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: GapUpsertRequest


class MethodGetControlLeaseParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    lease_id: str
    tenant: str


class MethodGetCurrentPlanParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    run_id: str
    tenant: str


class MethodGetRunCheckpointParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: GetRunCheckpointRequest


class MethodGetRunWorkItemParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    run_id: str
    tenant: str


class MethodGetSessionUsageParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_id: str
    tenant: str


class MethodDowntimeSelectionsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after: str | None = None
    limit: int = 20


DowntimeJobState = Literal[
    "submitted",
    "running",
    "publishing",
    "cancel_requested",
    "backoff",
    "succeeded",
    "failed",
    "cancelled",
]


class DowntimeJobObservation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempts_made: Annotated[int, Field(ge=0, le=4294967295)]
    checkpoint_stage: str | None = None
    cpu_ms: Annotated[int, Field(ge=0)] | None = None
    has_checkpoint: bool
    has_lease: bool
    state: DowntimeJobState


class DowntimeSelected(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    intent: str
    iri: str
    job: DowntimeJobObservation | None = None
    job_id: str


DowntimeSkipReason = Literal[
    "precondition_false", "budget_does_not_fit", "lease_not_granted", "budget_required"
]


class DowntimeSkipped(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    iri: str
    reason: DowntimeSkipReason


class DowntimeSelectionRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_ms: int
    chosen: list[DowntimeSelected]
    selection_id: str
    skipped: list[DowntimeSkipped]


class DowntimeSelections(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    next_after: str | None = None
    selections: list[DowntimeSelectionRecord]


class MethodGetWorkItemOutcomeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    tenant: str
    work_item_id: str


class MethodGetWorkItemParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    include_lease_expiry: bool = False
    include_submitter: bool = False
    tenant: str
    work_item_id: str


class MethodIssueHostStartGrantParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: IssueHostStartGrantRequest


class MethodListControlLeasesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ListControlLeasesRequest


class MethodListWorkItemTransitionsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    limit: Annotated[int, Field(ge=0)] = 100
    tenant: str
    work_item_id: str


class MethodListWorkItemsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    include_lease_expiry: bool = False
    include_submitter: bool = False
    kind: str | None = None
    limit: Annotated[int, Field(ge=0)]
    metadata_match: dict[str, Any] | None = None
    submitter: str | None = None
    tenant: str


class MethodMintWorkItemClaimCapabilityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: WorkItemClaimCapabilityMintRequest


class MethodObserveDevelopmentLaneParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DevelopmentLaneObserveRequest


class MethodPublishCurrentPlanParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: PublishCurrentPlanRequest


class MethodPublishRunCheckpointParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: PublishRunCheckpointRequest


class MethodQueryDevelopmentLaneParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DevelopmentLaneQueryRequest


class MethodQueryWorkItemReservationParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ResourceReservationStatusRequest


class MethodReclaimExpiredCapacityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CapacityReclaimRequest


class MethodReclaimWorkItemResourcesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ResourceReservationRequest


class MethodReconcileCapacityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CapacityStatusRequest


class MethodReleaseCapacityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CapacityLeaseMutationRequest


class MethodReleaseWorkItemResourcesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ResourceReservationRequest


class MethodRenewCapacityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CapacityLeaseMutationRequest


class MethodRenewDevelopmentLaneParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DevelopmentLaneRenewRequest


class MethodRenewWorkItemLeaseParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fencing_token: Annotated[int, Field(ge=0)]
    lease_epoch: Annotated[int, Field(ge=0)]
    lease_ms: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]
    tenant: str
    work_item_id: str
    worker_id: str


class MethodReserveWorkItemResourcesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ResourceReservationRequest


class MethodResourceReservationStatusParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ResourceReservationStatusRequest


class MethodResourceStatsPageParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    summary: bool | None = None


class MethodRetireSealedRecordParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: RetireSealedRecordRequest


class MethodSubmitWorkItemParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: SubmitWorkItemRequest


class MethodSubmitWorkItemsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: SubmitWorkItemsRequest


class MethodThrottleCapacityCellParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CapacityThrottleRequest


class MethodUpdateCapacityCellParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CapacityCellUpdateRequest


class MethodUpdateResourceHostParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ResourceHostUpdateRequest


class MethodVerifyWorkItemClaimCapabilityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: WorkItemClaimCapabilityVerifyRequest


class MethodWorkOfferPutParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: WorkOfferPutRequest


class PlanItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    status: PlanStatus
    text: str


class PlanStatus(str, Enum):
    PENDING = "pending"
    IN_PROGRESS = "in_progress"
    DONE = "done"


class PublishCurrentPlanRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fencing_token: Annotated[int, Field(ge=0)]
    idempotency_key: str
    lease_epoch: Annotated[int, Field(ge=0)]
    snapshot: CurrentPlanSnapshot
    task_plan_proposal: TaskPlanProposal | None = None
    tenant: str
    worker_id: str


class PublishRunCheckpointRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_id: str
    expected_revision: Annotated[int, Field(ge=0)] | None = None
    fencing_token: Annotated[int, Field(ge=0)]
    idempotency_key: str
    lease_epoch: Annotated[int, Field(ge=0)]
    run_id: str
    snapshot: CheckpointContent
    tenant: str
    work_item_id: str
    worker_id: str


class ResourceCapacity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cpu_weight: Annotated[int, Field(ge=0)]
    disk_mib: Annotated[int, Field(ge=0)]
    memory_mib: Annotated[int, Field(ge=0)]
    process_slots: Annotated[int, Field(ge=0)]


class ResourceHostUpdateCapacitySnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cpu_weight: Annotated[int, Field(ge=0)]
    disk_mib: Annotated[int, Field(ge=0)]
    memory_mib: Annotated[int, Field(ge=0)]
    process_slots: Annotated[int, Field(ge=0)]


class ResourceHostUpdateDiskPolicySnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blocked: bool
    high_watermark_mib: Annotated[int, Field(ge=0)] | None = None
    low_watermark_mib: Annotated[int, Field(ge=0)] | None = None
    policy_key: str
    revision: Annotated[int, Field(ge=0)]


class ResourceHostUpdateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capacity: ResourceCapacity
    disk_capacity_mib: Annotated[int, Field(ge=0)]
    disk_used_mib: Annotated[int, Field(ge=0)]
    draining: bool
    heartbeat_at_ms: Annotated[int, Field(ge=0)]
    heartbeat_ttl_ms: Annotated[int, Field(ge=0)]
    host_ref: str
    labels: list[str]
    now_ms: Annotated[int, Field(ge=0)]
    observed: ResourceCapacity
    quarantined: bool
    revision: Annotated[int, Field(ge=0)]
    schema_version: ResourceHostUpdateRequestSchemaVersion
    target_alias: str | None = None
    target_kind: ResourceHostUpdateRequestTargetKind
    tenant_ref: str


class ResourceHostUpdateRequestSchemaVersion(str, Enum):
    V_1 = "1"


class ResourceHostUpdateRequestTargetKind(str, Enum):
    LOCAL = "local"
    INVENTORY_ALIAS = "inventory_alias"


class ResourceHostUpdateResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    accepted: bool
    draining: bool
    held_cpu_weight: Annotated[int, Field(ge=0)]
    held_disk_mib: Annotated[int, Field(ge=0)]
    held_memory_mib: Annotated[int, Field(ge=0)]
    held_process_slots: Annotated[int, Field(ge=0)]
    host_ref: str
    host_snapshot: ResourceHostUpdateSnapshot | None = None
    quarantined: bool
    reason: ResourceHostUpdateResultReason
    revision: Annotated[int, Field(ge=0)]
    schema_version: ResourceHostUpdateResultSchemaVersion


class ResourceHostUpdateResultReason(str, Enum):
    ACCEPTED = "accepted"
    STALE_HOST = "stale_host"
    CONFLICT = "conflict"
    NOT_FOUND = "not_found"


class ResourceHostUpdateResultSchemaVersion(str, Enum):
    V_1 = "1"


class ResourceHostUpdateSnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capacity: ResourceHostUpdateCapacitySnapshot
    disk_capacity_mib: Annotated[int, Field(ge=0)]
    disk_policies: list[ResourceHostUpdateDiskPolicySnapshot]
    disk_used_mib: Annotated[int, Field(ge=0)]
    draining: bool
    heartbeat_at_ms: Annotated[int, Field(ge=0)]
    heartbeat_ttl_ms: Annotated[int, Field(ge=0)]
    held_cpu_weight: Annotated[int, Field(ge=0)]
    held_disk_mib: Annotated[int, Field(ge=0)]
    held_memory_mib: Annotated[int, Field(ge=0)]
    held_process_slots: Annotated[int, Field(ge=0)]
    host_ref: str
    labels: list[str]
    observed: ResourceHostUpdateCapacitySnapshot
    quarantined: bool
    revision: Annotated[int, Field(ge=0)]
    target_alias: str | None = None
    target_kind: ResourceHostUpdateSnapshotTargetKind


class ResourceHostUpdateSnapshotTargetKind(str, Enum):
    LOCAL = "local"
    INVENTORY_ALIAS = "inventory_alias"


class ResourceReservationRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    anti_affinity: list[str]
    attempt: Annotated[int, Field(ge=0)]
    branch: str
    branch_exclusive: bool
    concurrency_key: str
    concurrency_limit: Annotated[int, Field(ge=0)] | None = None
    disk_high_watermark_mib: Annotated[int, Field(ge=0)] | None = None
    disk_low_watermark_mib: Annotated[int, Field(ge=0)] | None = None
    disk_policy_key: str
    expected_host_revision: Annotated[int, Field(ge=0)] | None = None
    expected_lifecycle_revision: Annotated[int, Field(ge=0)] | None = None
    expires_at_ms: Annotated[int, Field(ge=0)]
    fairness_cost: Annotated[int, Field(ge=0)]
    fairness_group: str
    fence: str
    fencing_token: Annotated[int, Field(ge=0)]
    host_ref: str
    idempotency_key: str
    input_fingerprint: str
    lease_epoch: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]
    owner_id: str
    profile_name: str
    profile_version: str
    repository_exclusive: bool
    repository_id: str
    required_labels: list[str]
    requirement: ResourceRequirement
    reservation_id: str
    reserved_at_ms: Annotated[int, Field(ge=0)]
    schema_version: ResourceReservationRequestSchemaVersion
    target_alias: str | None = None
    target_kind: ResourceReservationRequestTargetKind
    tenant_ref: str
    work_item_id: str


class ResourceReservationRequestSchemaVersion(str, Enum):
    V_1 = "1"


class ResourceReservationRequestTargetKind(str, Enum):
    LOCAL = "local"
    INVENTORY_ALIAS = "inventory_alias"


class ResourceReservationStatusRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)] | None = None
    cursor: str | None = None
    fairness_group: str | None = None
    fence: str | None = None
    fencing_token: Annotated[int, Field(ge=0)] | None = None
    host_ref: str | None = None
    input_fingerprint: str | None = None
    lease_epoch: Annotated[int, Field(ge=0)] | None = None
    limit: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]
    owner_id: str | None = None
    reservation_id: str | None = None
    schema_version: ResourceReservationStatusRequestSchemaVersion
    tenant_ref: str
    work_item_id: str | None = None


class ResourceReservationStatusRequestSchemaVersion(str, Enum):
    V_1 = "1"


class ResourceSnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    budget_evictions_total: Annotated[int, Field(ge=0)]
    budget_hibernations_total: Annotated[int, Field(ge=0)]
    coalescer_operations_total: Annotated[int, Field(ge=0)]
    coalescer_queue_bytes: Annotated[int, Field(ge=0)]
    coalescer_queue_depth: Annotated[int, Field(ge=0)]
    cursor: str | None = None
    effective_cpu_cores: Annotated[int, Field(ge=0)]
    effective_memory_limit_bytes: Annotated[int, Field(ge=0)]
    global_ceiling_bytes: Annotated[int, Field(ge=0)]
    graph_count: Annotated[int, Field(ge=0)]
    graphs: list[GraphResourceStats]
    has_more: bool
    hibernated_graphs: Annotated[int, Field(ge=0)]
    in_flight: Annotated[int, Field(ge=0)]
    inflight_permits_available: Annotated[int, Field(ge=0)]
    limit: Annotated[int, Field(ge=0)]
    next_cursor: str | None = None
    process_rss_bytes: Annotated[int, Field(ge=0)]
    resident_graphs: Annotated[int, Field(ge=0)]
    summary: bool
    tenant_count: Annotated[int, Field(ge=0)]
    tenant_count_truncated: bool
    tenants: list[TenantResourceStats]
    total_edges: Annotated[int, Field(ge=0)]
    total_memory_bytes: Annotated[int, Field(ge=0)]
    total_nodes: Annotated[int, Field(ge=0)]


class RetireSealedRecordRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    idempotency_key: str
    node_id: str
    reason: str
    retired_at_ms: Annotated[int, Field(ge=0)]
    retired_by: str | None = None
    tenant: str


class RunCheckpointPublished(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    context_id: str
    payload_digest: str
    replayed: bool
    revision: Annotated[int, Field(ge=0)]
    run_id: str
    work_item_id: str


class RunCheckpointRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content: str
    context_id: str
    long_term: list[CheckpointMemoryRef]
    payload_digest: str
    revision: Annotated[int, Field(ge=0)]
    short_term: list[CheckpointMemoryRef]
    work_item: WorkItemView


class SealedRecordRetireOutcome(str, Enum):
    RETIRED = "retired"
    ALREADY_RETIRED = "already_retired"
    NOT_FOUND = "not_found"
    NOT_SEALED = "not_sealed"
    DIGEST_MISMATCH = "digest_mismatch"


class SealedRecordRetirement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    outcome: SealedRecordRetireOutcome
    tombstone: SealedRecordTombstone | None = None


class SealedRecordTombstone(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    node_id: str
    reason: str
    record_class: str
    retired_at_ms: Annotated[int, Field(ge=0)]
    retired_by: str


class SubmitWorkItemResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admitted_count: Annotated[int, Field(ge=0)]
    changed_work_item_ids: list[str]
    command_digest: str
    command_sequence: Annotated[int, Field(ge=0)]
    created: bool
    dependency_count: Annotated[int, Field(ge=0)]
    idempotency_key: str
    max_tenant_in_flight: Annotated[int, Field(ge=0)]
    outbox_id: str
    provenance_refs: list[str]
    replayed: bool
    schema_version: NativeControlSchemaVersion
    status: WorkItemStatus
    work_item_id: str


class SubmitWorkItemsRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context: RequestContext
    enrichment_budget: EnrichmentBudgetReservation | None = None
    idempotency_key: str
    requests: list[SubmitWorkItemRequest]
    schema_version: NativeControlSchemaVersion


class SubmitWorkItemsResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    outbox_id: str
    replayed: bool
    results: list[SubmitWorkItemResult]
    schema_version: NativeControlSchemaVersion


class TenantResourceStats(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    budget_bytes: Annotated[int, Field(ge=0)]
    edges: Annotated[int, Field(ge=0)]
    graphs: Annotated[int, Field(ge=0)]
    hibernated_graphs: Annotated[int, Field(ge=0)]
    memory_bytes: Annotated[int, Field(ge=0)]
    nodes: Annotated[int, Field(ge=0)]
    over_budget: bool
    resident_graphs: Annotated[int, Field(ge=0)]
    tenant: str


class TerminalEventReadUnavailable(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    availability: Literal["unavailable"]
    reason: TerminalEventUnavailable


class TerminalEventReadAvailable(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    availability: Literal["available"]
    batch_id: str
    commit_sequence: Annotated[int, Field(ge=0)]
    kind: str
    ordinal: Annotated[int, Field(ge=0)]
    outcome: str
    payload_digest: str
    result_ref: str | None = None
    run_id: str
    scope: MutationScopeIdentity
    tenant: str


TerminalEventRead = Annotated[
    TerminalEventReadUnavailable | TerminalEventReadAvailable,
    Field(discriminator="availability"),
]


class TerminalEventUnavailable(str, Enum):
    LEGACY_UNBOUND = "legacy_unbound"


class ThrottleAction(str, Enum):
    NARROWED = "narrowed"
    RECOVERED = "recovered"
    HELD = "held"


class ThrottleActionRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: ThrottleAction
    at_ms: Annotated[int, Field(ge=0)]
    error_ppm: Annotated[int, Field(ge=0)]
    errors: Annotated[int, Field(ge=0)]
    from_: Annotated[int, Field(ge=0)] = Field(..., alias="from")
    reason: ThrottleReason
    requests: Annotated[int, Field(ge=0)]
    to: Annotated[int, Field(ge=0)]
    window_end_ms: Annotated[int, Field(ge=0)]


class ThrottleReason(str, Enum):
    ERROR_BUDGET_EXCEEDED = "error_budget_exceeded"
    HEALTHY_WINDOW = "healthy_window"
    INSUFFICIENT_SAMPLES = "insufficient_samples"
    WITHIN_BUDGET = "within_budget"
    COOLING_DOWN = "cooling_down"
    AT_FLOOR = "at_floor"
    AT_DECLARED_CEILING = "at_declared_ceiling"


class WorkItemCancelOutcome(str, Enum):
    CANCELLED = "cancelled"
    MISSING = "missing"
    NOOP = "noop"
    IN_FLIGHT = "in_flight"
    NOT_CANCELLABLE = "not_cancellable"


class WorkItemClaimCapabilityDecision(str, Enum):
    MINTED = "minted"
    REPLAYED = "replayed"
    VERIFIED = "verified"
    INPUT_CONFLICT = "input_conflict"
    NOT_FOUND = "not_found"
    UNAUTHORIZED = "unauthorized"
    EXPIRED = "expired"
    STALE = "stale"
    MALFORMED = "malformed"
    RETENTION_EXHAUSTED = "retention_exhausted"


class WorkItemClaimCapabilityMintRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    schema_version: WorkItemClaimCapabilityRequestSchemaVersion
    work_item_id: str


class WorkItemClaimCapabilityRequestSchemaVersion(str, Enum):
    V_1 = "1"


class WorkItemClaimCapabilityResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capability: _EgOctets | None = None
    decision: WorkItemClaimCapabilityDecision
    schema_version: WorkItemClaimCapabilityResultSchemaVersion
    valid: bool


class WorkItemClaimCapabilityResultSchemaVersion(str, Enum):
    V_1 = "1"


class WorkItemClaimCapabilityVerifyRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capability: _EgOctets
    schema_version: WorkItemClaimCapabilityRequestSchemaVersion
    work_item_id: str


class WorkItemDeferStatus(str, Enum):
    MISSING = "missing"
    FENCED = "fenced"
    DEFERRED = "deferred"


class WorkItemDeferral(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)] | None = None
    changed_work_item_ids: list[str]
    defer_count: Annotated[int, Field(ge=0)] | None = None
    fencing_token: Annotated[int, Field(ge=0)] | None = None
    lease_epoch: Annotated[int, Field(ge=0)] | None = None
    next_retry_at_ms: Annotated[int, Field(ge=0)] | None = None
    status: WorkItemDeferStatus
    work_item_id: str | None = None


class WorkItemLeaseRenewal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    fencing_token: Annotated[int, Field(ge=0)] | None = None
    lease_epoch: Annotated[int, Field(ge=0)] | None = None
    lease_expires_at_ms: Annotated[int, Field(ge=0)] | None = None
    reason: LeaseRenewalRefusal | None = None
    renewed: bool
    work_item_id: str | None = None
    cancel_requested: bool = False


class WorkItemOutcomeView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: dict[str, Any] | None = None
    outcome_ref: str
    terminal_event: TerminalEventRead | None = None
    tool_call_refs: list[str]
    trace_ref: str
    work_item: WorkItemView


class WorkItemPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    items: list[WorkItemView]
    next_cursor: str | None = None


class WorkItemTransitionEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_ms: Annotated[int, Field(ge=0)]
    revision: Annotated[int, Field(ge=0)]
    state: WorkItemStatus


class WorkItemTransitionPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: list[WorkItemTransitionEntry]
    next_cursor: str | None = None


class WorkItemTransition_WorkItemCancelOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    fencing_token: Annotated[int, Field(ge=0)] | None = None
    lease_epoch: Annotated[int, Field(ge=0)] | None = None
    outcome: WorkItemCancelOutcome
    work_item_id: str | None = None


class WorkItemTransition_WorkItemCommitOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    fencing_token: Annotated[int, Field(ge=0)] | None = None
    lease_epoch: Annotated[int, Field(ge=0)] | None = None
    outcome: WorkItemCommitOutcome
    work_item_id: str | None = None


class WorkOffer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blast_radius: BlastRadius
    cooldown_until_ms: Annotated[int, Field(ge=0)] | None = None
    cost_uncertainty_ppm: Annotated[int, Field(ge=0)]
    depends_on_gap_ids: list[str] = Field(default_factory=list)
    evidence_digests: list[str]
    expected_cost_microunits: Annotated[int, Field(ge=0)]
    expected_utility_micros: Annotated[int, Field(ge=0)]
    probability_of_closure_ppm: Annotated[int, Field(ge=0)]
    repository_scope: list[str] = Field(default_factory=list)
    required_capabilities: list[str] = Field(default_factory=list)
    reversible: bool


class WorkOfferPutOutcome(str, Enum):
    APPLIED = "applied"
    CONFLICT = "conflict"
    NOT_FOUND = "not_found"


class WorkOfferPutRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_offer_version: Annotated[int, Field(ge=0)]
    gap_id: str
    idempotency_key: str
    offer: WorkOffer
    tenant: str


class WorkOfferRecorded(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    changed_work_item_ids: list[str]
    gap: GapView | None = None
    outcome: WorkOfferPutOutcome


class WorkOfferView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    generation: Annotated[int, Field(ge=0)]
    offer: WorkOffer
    offered_at_ms: Annotated[int, Field(ge=0)]
    stage: str
    utility_rate: Annotated[int, Field(ge=0)]
    version: Annotated[int, Field(ge=0)]
    work_item_id: str


ClaimNextResultValue = Annotated[tuple[str, Any], Field(min_length=2, max_length=2)]


ClaimNextResult = ClaimNextResultValue | None


DecisionFitStatusResult = DecisionJobRecord | None


DecisionFitSubmitResult = DecisionJobRecord


DecisionFitResult = DecisionFitStatusResult | DecisionFitSubmitResult


GapGetResult = GapView | None


GetControlLeaseResult = ControlLeaseView | None


GetCurrentPlanResult = CurrentPlanSnapshot | None


GetRunCheckpointResult = RunCheckpointRead | None


GetWorkItemOutcomeResult = WorkItemOutcomeView | None


GetWorkItemResult = WorkItemView | None


ListWorkItemTransitionsResult = WorkItemTransitionPage | None


WorkItemCommitOutcome = (
    str
    | Literal["missing"]
    | Literal["noop"]
    | Literal["fenced"]
    | Literal["dead_letter"]
    | Literal["retry_scheduled"]
    | Literal["succeeded"]
    | Literal["failed"]
    | Literal["cancelled"]
)


class AdmittedRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bytes: _EgOctets
    payload_digest: str
    request_ref: str
    session_ref: str
    tenant: str


class AdmittedRequestRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    payload_ref: str
    request_ref: str
    session_ref: str
    tenant: str


class EffectOutcome(str, Enum):
    APPLIED = "applied"
    NOT_APPLIED = "not_applied"
    COMPENSATED = "compensated"


class EffectReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    committed_at: Annotated[int, Field(ge=0)]
    job_id: str
    outcome: EffectOutcome
    principal_ref: str
    # The wire type is the ReceiptId newtype, which serializes as a plain
    # string and whose schema carries no pattern; the engine re-validates the
    # sha256 form on receipt, so the model mirrors the wire, not the check.
    receipt_ref: str
    request_ref: str


class EffectRecordKey(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)]
    session_ref: str | None = None
    tenant: str
    work_item_id: str


class EffectWriteResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)]
    changed_work_item_ids: list[str]
    receipt: EffectReceipt | None = None
    replayed: bool
    revision: Annotated[int, Field(ge=0)]
    work_item_id: str


class MarkWorkItemEffectStartedRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_revision: Annotated[int, Field(ge=0)]
    fencing_token: Annotated[int, Field(ge=0)]
    lease_epoch: Annotated[int, Field(ge=0)]
    tenant: str
    work_item_id: str
    worker_id: str


class MethodActionSubmitParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: str
    params: dict[str, ParamValue]


class MethodActionListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)


class MethodGetAdmittedRequestParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: EffectRecordKey


class MethodGetEffectReceiptParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: EffectRecordKey


class MethodGetShardWriterWidthParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    tenant: str


class MethodMarkWorkItemEffectStartedParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: MarkWorkItemEffectStartedRequest


class MethodRecordEffectReceiptParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: RecordEffectReceiptRequest


class MethodSubmitAdmittedRequestParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: SubmitAdmittedRequestRequest


class RecordEffectReceiptRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)]
    expected_revision: Annotated[int, Field(ge=0)]
    receipt: EffectReceipt
    tenant: str
    work_item_id: str


class ShardWriterWidth(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    shard_writers: Annotated[int, Field(ge=0)]
    tenant: str


class SubmitAdmittedRequestRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)]
    expected_revision: Annotated[int, Field(ge=0)]
    request: AdmittedRequest
    work_item_id: str


class Membership(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    session_id: str
    participant_id: str
    added_at_ms: int


ActionRegisterResult = str


GetAdmittedRequestResult = AdmittedRequestRecord | None


GetEffectReceiptResult = EffectReceipt | None


class ActionListEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    params_schema: Any


class ActionList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actions: list[ActionListEntry]


class MethodProcessCompileParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    process_iri: str
    expected_version: Annotated[int, Field(ge=0)] | None = None
    preconditions: list[dict[str, Any]] | None = None


class MethodProcessDocumentImportParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    document: dict[str, Any]
    model_iri: str
    expected_version: Annotated[int, Field(ge=0)] | None = None


class MethodProcessModelImportParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    workflow: dict[str, Any]
    workflow_id: str
    expected_version: Annotated[int, Field(ge=0)] | None = None
    preconditions: list[dict[str, Any]] | None = None


class MethodProcessDocumentExportParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source: dict[str, Any]
    format: Literal["bpmn20", "dmn13"]


class MethodRunMetricsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: dict[str, Any]


class MethodNodeBodyParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: dict[str, Any]


class MethodRunTraceExportParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: dict[str, Any]


class MethodIndexHarnessSessionBatchParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch: dict[str, Any]


class MethodProcessModelDeployParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model_iri: str
    connection_iri: str


class MethodProcessModelExportParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    workflow_id: str
    version: Annotated[int, Field(ge=0)]
    target: Literal["bpmn20", "aris_epc"] | None = None
    strict: bool = False


class PublishSkillPackageRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    package: RenderedSkillPackage
    package_id: Annotated[str, Field(min_length=1)]


class MethodPublishSkillPackageParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: PublishSkillPackageRequest


class FeatureLedgerStatus(str, Enum):
    OPEN = "open"
    PLANNED = "planned"
    CLOSED = "closed"


class FeatureLedgerEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    closed_by: str | None = None
    feature_id: str
    match_ids: list[str]
    plan_id: str | None = None
    revision: Annotated[int, Field(ge=0)]
    status: FeatureLedgerStatus


class FeatureLedgerView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: list[FeatureLedgerEntry]


class FailureOpIngest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    op: Literal["ingest"]
    since_ms: Annotated[int, Field(ge=0)] | None = None


class FailureOpMarkAddressed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    by: str
    graph: str
    op: Literal["mark_addressed"]
    topic_id: str


class FailureOpGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    op: Literal["get"]
    topic_id: str


FailureOp = Annotated[
    FailureOpIngest | FailureOpMarkAddressed | FailureOpGet,
    Field(discriminator="op"),
]


class MethodFailureIngestParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: FailureOp


class MethodObservationStateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: ObservationStateOp


class MethodHarnessEditParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: HarnessEditOp


class MethodTaskQueueEnqueueParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    idempotency_key: str
    kind: str
    not_before_ms: Annotated[int, Field(ge=0)] = 0
    payload_ref: str
    priority: Annotated[int, Field(ge=0, le=255)] = 5
    queue: str


class IngestJobKind(str, Enum):
    DOCUMENT = "document"
    CODEBASE = "codebase"
    SKILL_WORKFLOWS = "skill_workflows"
    CAPABILITY_HYDRATION = "capability_hydration"
    EXTRACTION = "extraction"


class PageCheckpoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: Annotated[str, Field(max_length=4096)]
    drain_id: Annotated[str, Field(pattern=r"^[0-9a-f]{64}$")]
    page_index: Annotated[int, Field(ge=0)]


class IngestJobEnvelope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0, le=4294967295)]
    corpus_key: str
    job_id: str
    kind: IngestJobKind
    page: PageCheckpoint | None = Field(default=None)
    target: str
    tenant: str


class IngestEnqueueReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    deduplicated: bool
    partition: str
    queue: str
    task_id: str


class MethodIngestEnqueueParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    envelope: IngestJobEnvelope


class MethodIngestQueueDepthParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    queue: str | None = Field(default=None)


class IngestQueueDepthRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dead_letters: Annotated[int, Field(ge=0)]
    depth: Annotated[int, Field(ge=0)]
    oldest_age_ms: Annotated[int, Field(ge=0)]
    queue: str


class IngestQueueDepthReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    queues: list[IngestQueueDepthRow]


class MethodTaskQueueClaimParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    grant_id: str
    lease_ms: Annotated[int, Field(ge=0)]
    worker_id: str


class MethodTaskQueueRenewParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    lease_ms: Annotated[int, Field(ge=0)]
    task_id: str
    worker_id: str


class WorkerRegistration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cores: Annotated[int, Field(ge=0)]
    host_iri: str
    lanes_supported: list[str]
    memory_bytes: Annotated[int, Field(ge=0)]
    worker_id: str


class WorkerRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cores: Annotated[int, Field(ge=0)]
    expires_at_ms: Annotated[int, Field(ge=0)]
    host_iri: str
    lanes_supported: list[str]
    last_heartbeat_ms: Annotated[int, Field(ge=0)]
    memory_bytes: Annotated[int, Field(ge=0)]
    worker_id: str


class WorkerGrant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    grant_id: str
    lease_seconds: Annotated[int, Field(ge=0)]
    reserved_lane: str
    retry_after_seconds: Annotated[int, Field(ge=0)]
    slots: Annotated[int, Field(ge=0)]


class WorkerAdmissionGranted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Granted: WorkerGrant


class WorkerAdmissionRefused(BaseModel):
    """A typed refusal: ``ADMIT_HELD_FOR_RESERVE``, ``WORKER_UNKNOWN`` or
    ``WORKER_CAPACITY_ZERO``, as the engine serialized the closed enum."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Refused: Any


WorkerAdmission = WorkerAdmissionGranted | WorkerAdmissionRefused


class MethodWorkerRegisterParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    registration: WorkerRegistration


class MethodAdmitWorkerTaskParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    requested_max: Annotated[int, Field(ge=0)]
    worker_id: str


class MethodDeadLetterListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    limit: Annotated[int, Field(ge=0)]
    queue: str


class MethodDeadLetterRedriveParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    item_ids: list[str]


class DeadLetterItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempts: Annotated[int, Field(ge=0)]
    item_id: str
    last_error: str
    parked_at_ms: Annotated[int, Field(ge=0)]
    payload_digest: Digest256
    queue: str
    reason: str
    schema_version: Annotated[int, Field(ge=0)] = 1


class DeadLetterListed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    items: list[DeadLetterItem]


class DeadLetterRedriven(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    redriven: Annotated[int, Field(ge=0)]


class DrainHandle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    # As EffectReceipt.receipt_ref: the wire is a plain string (the Rust
    # DrainHandle validates the id on construction, its schema states no
    # pattern), so the model mirrors the wire.
    drain_id: str


class MethodStartSourceDrainParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    mode: str
    stream: str


class MethodSourceDrainStatusParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    drain_id: str


class TaskEnqueued(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    task_id: str


class ClaimedTask(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0, le=4294967295)]
    kind: str
    lease_expires_at_ms: int
    payload_ref: str
    queue: str
    task_id: str


TaskQueueClaimResult = ClaimedTask | None


class TaskRenewed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    lease_expires_at_ms: int
    task_id: str


class MethodTraceCritiqueParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query: TraceCritiqueQuery


class ObservationInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expires_at_ms: Annotated[int, Field(ge=0)]
    frame: Annotated[int, Field(ge=0)]
    payload_digest: str
    revision: Annotated[int, Field(ge=0)]
    run_id: str
    source: str


class ObservationKey(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    frame: Annotated[int, Field(ge=0)]
    revision: Annotated[int, Field(ge=0)]
    run_id: str
    source: str


class ObservationStateOpGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    key: ObservationKey
    op: Literal["get"]


class ObservationStateOpPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["put"]
    record: ObservationInput


class EditEvent(str, Enum):
    SHIP = "ship"
    REVERT = "revert"


class HarnessEditOpCreate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dimension_iri: str
    edit_id: str
    op: Literal["create"]
    policy_revision: Annotated[int, Field(ge=0)] | None = Field(default=None)
    round: Annotated[int, Field(ge=0, le=4294967295)]


class HarnessEditOpGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edit_id: str
    op: Literal["get"]


class HarnessEditOpTransition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edit_id: str
    event: EditEvent
    op: Literal["transition"]


class TraceCritiqueQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = Field(default=None)
    kinds: list[str] = Field(default_factory=list)
    limit: Annotated[int, Field(ge=0)]
    projection: list[str] = Field(default_factory=list)
    root_node_id: str
    snapshot_id: str
    snapshot_revision: Annotated[int, Field(ge=0)]
    tenant: str


ObservationStateOp = Annotated[
    ObservationStateOpPut | ObservationStateOpGet,
    Field(discriminator="op"),
]


HarnessEditOp = Annotated[
    HarnessEditOpCreate | HarnessEditOpTransition | HarnessEditOpGet,
    Field(discriminator="op"),
]
