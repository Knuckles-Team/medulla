# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: development lane.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import DevelopmentLaneQuotaCharge


class DevelopmentLaneQuotaPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    drain_only: bool
    global_count_limit: Annotated[int, Field(ge=0)]
    global_observed_disk_bytes: Annotated[int, Field(ge=0)]
    global_predicted_disk_bytes: Annotated[int, Field(ge=0)]
    global_retained_disk_bytes: Annotated[int, Field(ge=0)]
    host_count_limit: Annotated[int, Field(ge=0)]
    host_observed_disk_bytes: Annotated[int, Field(ge=0)]
    host_predicted_disk_bytes: Annotated[int, Field(ge=0)]
    host_retained_disk_bytes: Annotated[int, Field(ge=0)]
    max_observation_staleness_ms: Annotated[int, Field(ge=0)]
    max_ttl_ms: Annotated[int, Field(ge=0)]
    min_ttl_ms: Annotated[int, Field(ge=0)]
    owner_count_limit: Annotated[int, Field(ge=0)]
    owner_observed_disk_bytes: Annotated[int, Field(ge=0)]
    owner_predicted_disk_bytes: Annotated[int, Field(ge=0)]
    owner_retained_disk_bytes: Annotated[int, Field(ge=0)]
    policy_name: str
    policy_version: str
    repository_count_limit: Annotated[int, Field(ge=0)]
    repository_observed_disk_bytes: Annotated[int, Field(ge=0)]
    repository_predicted_disk_bytes: Annotated[int, Field(ge=0)]
    repository_retained_disk_bytes: Annotated[int, Field(ge=0)]
    schema_version: DevelopmentLaneQuotaPolicySchemaVersion
    session_count_limit: Annotated[int, Field(ge=0)]
    session_observed_disk_bytes: Annotated[int, Field(ge=0)]
    session_predicted_disk_bytes: Annotated[int, Field(ge=0)]
    session_retained_disk_bytes: Annotated[int, Field(ge=0)]
    tenant_count_limit: Annotated[int, Field(ge=0)]
    tenant_observed_disk_bytes: Annotated[int, Field(ge=0)]
    tenant_predicted_disk_bytes: Annotated[int, Field(ge=0)]
    tenant_retained_disk_bytes: Annotated[int, Field(ge=0)]
    workspace_count_limit: Annotated[int, Field(ge=0)]
    workspace_observed_disk_bytes: Annotated[int, Field(ge=0)]
    workspace_predicted_disk_bytes: Annotated[int, Field(ge=0)]
    workspace_retained_disk_bytes: Annotated[int, Field(ge=0)]


class DevelopmentLaneQuotaPolicySchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneQuotaUpdateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_policy_revision: Annotated[int, Field(ge=0)]
    expected_policy_version: str | None = None
    idempotency_key: str
    now_ms: Annotated[int, Field(ge=0)]
    policy: DevelopmentLaneQuotaPolicy
    schema_version: DevelopmentLaneQuotaUpdateRequestSchemaVersion
    tenant_ref: str


class DevelopmentLaneQuotaUpdateRequestSchemaVersion(str, Enum):
    V_1 = "1"


class DevelopmentLaneQuotaUpdateResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    counters: DevelopmentLaneQuotaCharge
    decision: DevelopmentLaneQuotaUpdateResultDecision
    policy: DevelopmentLaneQuotaPolicy | None = None
    policy_revision: Annotated[int, Field(ge=0)]
    schema_version: DevelopmentLaneQuotaUpdateResultSchemaVersion


class DevelopmentLaneQuotaUpdateResultDecision(str, Enum):
    ACCEPTED = "accepted"
    IDEMPOTENT = "idempotent"
    STALE = "stale"
    CONFLICT = "conflict"
    QUOTA = "quota"
    POLICY = "policy"
    DRAINED = "drained"
    INVALID = "invalid"


class DevelopmentLaneQuotaUpdateResultSchemaVersion(str, Enum):
    V_1 = "1"


class MethodUpdateDevelopmentLaneQuota(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["UpdateDevelopmentLaneQuota"]
    params: MethodUpdateDevelopmentLaneQuotaParams


class MethodUpdateDevelopmentLaneQuotaParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DevelopmentLaneQuotaUpdateRequest
