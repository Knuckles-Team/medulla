# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: development.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import AfterValidator, BaseModel, ConfigDict, Field


def _eg_utf8_text(max_bytes):
    def validate(value):
        if value is not None:
            if not value or len(value.encode("utf-8")) > max_bytes:
                raise ValueError("engine text violates UTF-8 byte bounds")
            if any(ord(char) < 0x20 for char in value):
                raise ValueError("engine text contains a control byte")
        return value

    return validate


class DevelopmentLaneIntent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base_ref: DevelopmentLaneIntentBaseRef
    base_sha: str
    branch: DevelopmentLaneIntentBranch
    fairness_group: DevelopmentLaneIntentFairnessGroup
    host_ref: DevelopmentLaneIntentHostRef
    host_target_alias: DevelopmentLaneIntentHostTargetAlias
    host_target_kind: DevelopmentLaneIntentHostTargetKind
    input_fingerprint: DevelopmentLaneIntentInputFingerprint
    lane_id: DevelopmentLaneIntentLaneId
    owner_id: DevelopmentLaneIntentOwnerId
    predicted_disk_bytes: Annotated[int, Field(strict=True, ge=0)]
    quota_policy_name: DevelopmentLaneIntentQuotaPolicyName
    quota_policy_version: DevelopmentLaneIntentQuotaPolicyVersion
    repository_id: DevelopmentLaneIntentRepositoryId
    request_id: DevelopmentLaneIntentRequestId
    resource_reservation_id: DevelopmentLaneIntentResourceReservationId
    schema_version: DevelopmentLaneIntentSchemaVersion
    session_id: DevelopmentLaneIntentSessionId
    tenant_ref: DevelopmentLaneIntentTenantRef
    ttl_ms: Annotated[int, Field(strict=True, ge=0)]
    workspace_ref: DevelopmentLaneIntentWorkspaceRef
    worktree_locator: str


class DevelopmentLaneIntentHostTargetKind(str, Enum):
    LOCAL = "local"
    INVENTORY_ALIAS = "inventory_alias"


class DevelopmentLaneIntentSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneReserveRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)]
    fencing_token: Annotated[int, Field(ge=0)]
    idempotency_key: str
    intent: DevelopmentLaneIntent
    lease_epoch: Annotated[int, Field(ge=0)]
    now_ms: Annotated[int, Field(ge=0)]
    owner_id: str
    schema_version: DevelopmentLaneReserveRequestSchemaVersion
    tenant_ref: str
    work_item_fence: str
    work_item_id: str


class DevelopmentLaneReserveRequestSchemaVersion(str, Enum):
    V_1 = "1"


class MethodReserveDevelopmentLane(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ReserveDevelopmentLane"]
    params: MethodReserveDevelopmentLaneParams


class MethodReserveDevelopmentLaneParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DevelopmentLaneReserveRequest


DevelopmentLaneIntentBaseRefValue = Annotated[str, Field(min_length=1)]


DevelopmentLaneIntentBaseRef = Annotated[
    DevelopmentLaneIntentBaseRefValue,
    AfterValidator(_eg_utf8_text(512)),
]


DevelopmentLaneIntentBranchValue = Annotated[str, Field(min_length=1)]


DevelopmentLaneIntentBranch = Annotated[
    DevelopmentLaneIntentBranchValue,
    AfterValidator(_eg_utf8_text(512)),
]


DevelopmentLaneIntentFairnessGroupValue = Annotated[str, Field(min_length=1)]


DevelopmentLaneIntentFairnessGroup = Annotated[
    DevelopmentLaneIntentFairnessGroupValue,
    AfterValidator(_eg_utf8_text(512)),
]


DevelopmentLaneIntentHostRefValue = Annotated[str, Field(min_length=1)]


DevelopmentLaneIntentHostRef = Annotated[
    DevelopmentLaneIntentHostRefValue,
    AfterValidator(_eg_utf8_text(512)),
]


DevelopmentLaneIntentHostTargetAliasValue = Annotated[str, Field(min_length=1)] | None


DevelopmentLaneIntentHostTargetAlias = Annotated[
    DevelopmentLaneIntentHostTargetAliasValue,
    AfterValidator(_eg_utf8_text(512)),
]


DevelopmentLaneIntentInputFingerprint = Annotated[
    str,
    Field(
        pattern="^v1:[0-9a-f]{64}$",
        min_length=67,
        max_length=67,
    ),
]


DevelopmentLaneIntentLaneIdValue = Annotated[str, Field(min_length=1)]


DevelopmentLaneIntentLaneId = Annotated[
    DevelopmentLaneIntentLaneIdValue,
    AfterValidator(_eg_utf8_text(512)),
]


DevelopmentLaneIntentOwnerIdValue = Annotated[str, Field(min_length=1)]


DevelopmentLaneIntentOwnerId = Annotated[
    DevelopmentLaneIntentOwnerIdValue,
    AfterValidator(_eg_utf8_text(512)),
]


DevelopmentLaneIntentQuotaPolicyNameValue = Annotated[str, Field(min_length=1)]


DevelopmentLaneIntentQuotaPolicyName = Annotated[
    DevelopmentLaneIntentQuotaPolicyNameValue,
    AfterValidator(_eg_utf8_text(512)),
]


DevelopmentLaneIntentQuotaPolicyVersionValue = Annotated[str, Field(min_length=1)]


DevelopmentLaneIntentQuotaPolicyVersion = Annotated[
    DevelopmentLaneIntentQuotaPolicyVersionValue,
    AfterValidator(_eg_utf8_text(512)),
]


DevelopmentLaneIntentRepositoryIdValue = Annotated[str, Field(min_length=1)]


DevelopmentLaneIntentRepositoryId = Annotated[
    DevelopmentLaneIntentRepositoryIdValue,
    AfterValidator(_eg_utf8_text(512)),
]


DevelopmentLaneIntentRequestIdValue = Annotated[str, Field(min_length=1)]


DevelopmentLaneIntentRequestId = Annotated[
    DevelopmentLaneIntentRequestIdValue,
    AfterValidator(_eg_utf8_text(512)),
]


DevelopmentLaneIntentResourceReservationIdValue = Annotated[str, Field(min_length=1)]


DevelopmentLaneIntentResourceReservationId = Annotated[
    DevelopmentLaneIntentResourceReservationIdValue,
    AfterValidator(_eg_utf8_text(512)),
]


DevelopmentLaneIntentSessionIdValue = Annotated[str, Field(min_length=1)]


DevelopmentLaneIntentSessionId = Annotated[
    DevelopmentLaneIntentSessionIdValue,
    AfterValidator(_eg_utf8_text(512)),
]


DevelopmentLaneIntentTenantRefValue = Annotated[str, Field(min_length=1)]


DevelopmentLaneIntentTenantRef = Annotated[
    DevelopmentLaneIntentTenantRefValue,
    AfterValidator(_eg_utf8_text(512)),
]


DevelopmentLaneIntentWorkspaceRefValue = Annotated[str, Field(min_length=1)]


DevelopmentLaneIntentWorkspaceRef = Annotated[
    DevelopmentLaneIntentWorkspaceRefValue,
    AfterValidator(_eg_utf8_text(512)),
]
