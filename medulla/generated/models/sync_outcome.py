# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: sync outcome.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import Digest256
from .shared_base_1 import MemorySnapshotHead


class SyncOutcomeAccepted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    head: MemorySnapshotHead
    outcome: Literal["accepted"]
    warnings: list[str] = Field(default_factory=list)


class SyncOutcomeAcknowledged(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: Literal["acknowledged"]
    standing: SyncStanding
    warnings: list[str] = Field(default_factory=list)


class SyncOutcomeConflictRetained(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_revision: Annotated[int, Field(ge=0)]
    head: MemorySnapshotHead
    outcome: Literal["conflict_retained"]
    warnings: list[str] = Field(default_factory=list)


class SyncOutcomeObserved(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    head_digest: Digest256
    head_revision: Annotated[int, Field(ge=0)]
    outcome: Literal["observed"]
    standing: SyncStanding
    warnings: list[str] = Field(default_factory=list)


class SyncOutcomeRefused(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: MemorySyncRefusal
    outcome: Literal["refused"]


class SyncOutcomeResolved(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    head: MemorySnapshotHead
    outcome: Literal["resolved"]
    warnings: list[str] = Field(default_factory=list)


class SyncStanding(str, Enum):
    IN_SYNC = "in_sync"
    PENDING = "pending"
    CONFLICT = "conflict"
    UNAVAILABLE = "unavailable"


MemorySyncRefusal = str


SyncOutcome = Annotated[
    SyncOutcomeAccepted
    | SyncOutcomeConflictRetained
    | SyncOutcomeResolved
    | SyncOutcomeObserved
    | SyncOutcomeAcknowledged
    | SyncOutcomeRefused,
    Field(discriminator="outcome"),
]


SyncReceipt = SyncOutcome
