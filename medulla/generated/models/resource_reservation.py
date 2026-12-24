# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: resource reservation.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated

from pydantic import BaseModel, ConfigDict, Field


class ResourceReservationDiskPolicySnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blocked: bool
    high_watermark_mib: Annotated[int, Field(ge=0)] | None = None
    low_watermark_mib: Annotated[int, Field(ge=0)] | None = None
    policy_key: str
    revision: Annotated[int, Field(ge=0)]


class ResourceReservationHostCapacitySnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cpu_weight: Annotated[int, Field(ge=0)]
    disk_mib: Annotated[int, Field(ge=0)]
    memory_mib: Annotated[int, Field(ge=0)]
    process_slots: Annotated[int, Field(ge=0)]


class ResourceReservationHostSnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capacity: ResourceReservationHostCapacitySnapshot
    disk_capacity_mib: Annotated[int, Field(ge=0)]
    disk_policies: list[ResourceReservationDiskPolicySnapshot]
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
    observed: ResourceReservationHostCapacitySnapshot
    quarantined: bool
    revision: Annotated[int, Field(ge=0)]
    target_alias: str | None = None
    target_kind: ResourceReservationHostSnapshotTargetKind


class ResourceReservationHostSnapshotTargetKind(str, Enum):
    LOCAL = "local"
    INVENTORY_ALIAS = "inventory_alias"


class ResourceReservationStatusResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    complete: bool
    fairness_debt: Annotated[int, Field(ge=0)]
    held_cpu_weight: Annotated[int, Field(ge=0)]
    held_disk_mib: Annotated[int, Field(ge=0)]
    held_memory_mib: Annotated[int, Field(ge=0)]
    held_process_slots: Annotated[int, Field(ge=0)]
    host_ref: str | None = None
    host_revision: Annotated[int, Field(ge=0)]
    host_snapshot: ResourceReservationHostSnapshot | None = None
    next_cursor: str | None = None
    orphan_count: Annotated[int, Field(ge=0)]
    reservations: list[ResourceReservationSummary]
    schema_version: ResourceReservationStatusResultSchemaVersion
    superseded_count: Annotated[int, Field(ge=0)]


class ResourceReservationStatusResultSchemaVersion(str, Enum):
    V_1 = "1"


class ResourceReservationSummary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attempt: Annotated[int, Field(ge=0)]
    expires_at_ms: Annotated[int, Field(ge=0)]
    fairness_group: str
    held_cpu_weight: Annotated[int, Field(ge=0)]
    held_disk_mib: Annotated[int, Field(ge=0)]
    held_memory_mib: Annotated[int, Field(ge=0)]
    held_process_slots: Annotated[int, Field(ge=0)]
    host_ref: str
    profile_name: str
    reservation_id: str
    revision: Annotated[int, Field(ge=0)]
    state: ResourceReservationSummaryState
    tombstone: bool
    work_item_id: str


class ResourceReservationSummaryState(str, Enum):
    RESERVED = "reserved"
    RELEASED = "released"
    RECLAIMED = "reclaimed"
    EXPIRED = "expired"
    SUPERSEDED = "superseded"
    ABSENT = "absent"
