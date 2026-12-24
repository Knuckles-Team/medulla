# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: cas.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import _EgOctets


class CasWorkItemMetadataLeaseFence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fencing_token: Annotated[int, Field(ge=0)]
    lease_epoch: Annotated[int, Field(ge=0)]
    worker_ref: str


class CasWorkItemMetadataRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_checkpoint_id: str | None = None
    expected_lease: CasWorkItemMetadataLeaseFence | None = None
    expected_metadata_msgpack: _EgOctets | None = None
    expected_prio_bucket: int | None = None
    expected_status: list[str]
    now_ms: Annotated[int, Field(ge=0)]
    schema_version: CasWorkItemMetadataRequestSchemaVersion
    set_checkpoint_id: str | None = None
    set_metadata_msgpack: _EgOctets | None = None
    set_prio_bucket: int | None = None
    tenant_ref: str
    work_item_id: str


class CasWorkItemMetadataRequestSchemaVersion(str, Enum):
    V_1 = "1"


class ControlLeaseTarget(str, Enum):
    CONSUMED = "consumed"
    REVOKED = "revoked"
    EXPIRED = "expired"


class IssueControlLeaseRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expires_at_ms: Annotated[int, Field(ge=0)]
    grant: dict[str, Any]
    hard_expires_at_ms: Annotated[int, Field(ge=0)]
    idempotency_key: str
    issued_at_ms: Annotated[int, Field(ge=0)]
    kind: str
    lease_id: str
    pending_call_registration: PendingCallRegistration | None = None
    tenant: str


class MethodCasWorkItemMetadata(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CasWorkItemMetadata"]
    params: MethodCasWorkItemMetadataParams


class MethodIssueControlLease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["IssueControlLease"]
    params: MethodIssueControlLeaseParams


class MethodTransitionControlLease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TransitionControlLease"]
    params: MethodTransitionControlLeaseParams


class MethodCasWorkItemMetadataParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CasWorkItemMetadataRequest


class MethodIssueControlLeaseParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: IssueControlLeaseRequest


class MethodTransitionControlLeaseParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: TransitionControlLeaseRequest


class PendingCallConsumption(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_grant: dict[str, Any]
    plan: PendingPlanPreimage | None = None
    work_item: PendingCallFence


class PendingCallFence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_metadata: dict[str, Any]
    expected_revision: Annotated[int, Field(ge=0)]
    work_item_id: str


class PendingCallRegistration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_lease: CasWorkItemMetadataLeaseFence
    plan: PendingPlanPreimage | None = None
    work_item: PendingCallFence


class PendingPlanPreimage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_grant: dict[str, Any]
    expected_kind: str
    expected_revision: Annotated[int, Field(ge=0)]
    lease_id: str


class TransitionControlLeaseRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decided_by: str = ""
    expected_revision: Annotated[int, Field(ge=0)]
    idempotency_key: str
    lease_id: str
    pending_call_consumption: PendingCallConsumption | None = None
    tenant: str
    to: ControlLeaseTarget
