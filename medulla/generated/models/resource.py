# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: resource.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import ResourceRequirement


class ResourceCapacitySnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cpu_weight: Annotated[int, Field(ge=0)]
    disk_mib: Annotated[int, Field(ge=0)]
    host_revision: Annotated[int, Field(ge=0)]
    memory_mib: Annotated[int, Field(ge=0)]
    process_slots: Annotated[int, Field(ge=0)]


class ResourceReservationRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    anti_affinity: list[str]
    attempt: Annotated[int, Field(ge=0)]
    branch: str
    branch_exclusive: bool
    capacity_snapshot: ResourceCapacitySnapshot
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
    input_fingerprint: str
    lease_epoch: Annotated[int, Field(ge=0)]
    lifecycle_revision: Annotated[int, Field(ge=0)]
    owner_id: str
    profile_name: str
    profile_version: str
    repository_exclusive: bool
    repository_id: str
    required_labels: list[str]
    requirement: ResourceRequirement
    reservation_id: str
    reserved_at_ms: Annotated[int, Field(ge=0)]
    revision: Annotated[int, Field(ge=0)]
    selected_target: ResourceTargetSnapshot
    state: ResourceReservationRecordState
    target_alias: str | None = None
    target_kind: ResourceReservationRecordTargetKind
    tenant_ref: str
    work_item_id: str


class ResourceReservationRecordState(str, Enum):
    RESERVED = "reserved"
    RELEASED = "released"
    RECLAIMED = "reclaimed"
    EXPIRED = "expired"
    SUPERSEDED = "superseded"
    ABSENT = "absent"


class ResourceReservationRecordTargetKind(str, Enum):
    LOCAL = "local"
    INVENTORY_ALIAS = "inventory_alias"


class ResourceReservationResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)]
    changed_work_item_ids: list[str]
    decision: ResourceReservationResultDecision
    fairness_debt: Annotated[int, Field(ge=0)]
    fencing_token: Annotated[int, Field(ge=0)]
    held_cpu_weight: Annotated[int, Field(ge=0)]
    held_disk_mib: Annotated[int, Field(ge=0)]
    held_memory_mib: Annotated[int, Field(ge=0)]
    held_process_slots: Annotated[int, Field(ge=0)]
    host_ref: str | None = None
    host_revision: Annotated[int, Field(ge=0)]
    lease_epoch: Annotated[int, Field(ge=0)]
    lifecycle_revision: Annotated[int, Field(ge=0)]
    record: ResourceReservationRecord | None = None
    reservation_id: str | None = None
    schema_version: ResourceReservationResultSchemaVersion
    state: ResourceReservationResultState
    work_item_id: str


class ResourceReservationResultDecision(str, Enum):
    ACCEPTED = "accepted"
    IDEMPOTENT = "idempotent"
    STALE = "stale"
    CONFLICT = "conflict"
    INPUT_CONFLICT = "input_conflict"
    CAPACITY = "capacity"
    POLICY = "policy"
    DRAINED = "drained"
    QUARANTINED = "quarantined"
    STALE_HOST = "stale_host"
    LABELS = "labels"
    ANTI_AFFINITY = "anti_affinity"
    DISK = "disk"
    CONCURRENCY = "concurrency"
    EXCLUSIVITY = "exclusivity"
    NOT_FOUND = "not_found"


class ResourceReservationResultSchemaVersion(str, Enum):
    V_1 = "1"


class ResourceReservationResultState(str, Enum):
    RESERVED = "reserved"
    RELEASED = "released"
    RECLAIMED = "reclaimed"
    EXPIRED = "expired"
    SUPERSEDED = "superseded"
    ABSENT = "absent"


class ResourceTargetSnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alias: str | None = None
    capability_labels: list[str]
    kind: ResourceTargetSnapshotKind


class ResourceTargetSnapshotKind(str, Enum):
    LOCAL = "local"
    INVENTORY_ALIAS = "inventory_alias"
