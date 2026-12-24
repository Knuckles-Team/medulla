# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: content.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import CursorPosition


class ChangeCursor(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_previous: CursorPosition | None = None
    partition: str | None = None
    position: CursorPosition
    source: str


class ChangeEnvelopeApplied(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str
    content_version: ContentVersion
    cursor: ChangeCursor | None = None
    envelope_id: str
    epoch: Annotated[int, Field(ge=0)] | None = None
    fencing_token: Annotated[int, Field(ge=0)] | None = None
    group: Annotated[int, Field(ge=0)] | None = None
    outbox_count: Annotated[int, Field(ge=0)]
    projection_pending: bool
    replayed: bool
    replicated: bool | None = None
    write_conflict: WriteConflictEvidence | None = None


class ContentVersion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    digest_algorithm: str
    object_id: str
    previous_digest: str | None = None
    source_version: ContentVersionPosition


class ContentVersionPositionSequence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["sequence"]
    value: Annotated[int, Field(ge=0)]


class ContentVersionPositionTimestampMillis(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["timestamp_millis"]
    value: int


class ContentVersionPositionOpaque(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["opaque"]
    value: ContentVersionPositionOpaqueValue


ContentVersionPosition = Annotated[
    ContentVersionPositionSequence
    | ContentVersionPositionTimestampMillis
    | ContentVersionPositionOpaque,
    Field(discriminator="kind"),
]


class ContentVersionPositionOpaqueValue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    value: str
    version_type: str


GetChangeCursorResult = ChangeCursor | None


GetContentVersionResult = ContentVersion | None


class WriteConflictEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    conflict_scope: str
    strategy: MergeStrategy
    winner: ConflictWinner


class MergeStrategy(str, Enum):
    REFUSE = "refuse"
    PREFER_NEWER = "prefer_newer"
    FIELD_UNION = "field_union"


class ConflictWinner(str, Enum):
    EXISTING = "existing"
    INCOMING = "incoming"
    MERGED = "merged"
