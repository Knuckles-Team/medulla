# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: entry.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import RecommendationApproval
from .shared_bounded import StatisticalDecisionRecord


class DecisionLogEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approval: RecommendationApproval | None = None
    committed_at_ms: Annotated[int, Field(ge=0)]
    committed_by: str
    inputs: EntryInputs | None = None
    record: StatisticalDecisionRecord
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    visibility: RecordVisibility


class EntryInputsInline(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    inputs: Literal["inline"]


class EntryInputsCompacted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blob: InputsBlob
    compacted_at_ms: Annotated[int, Field(ge=0)]
    inputs: Literal["compacted"]


class EntryInputsRetired(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blob: InputsBlob
    compacted_at_ms: Annotated[int, Field(ge=0)]
    inputs: Literal["retired"]
    retired_at_ms: Annotated[int, Field(ge=0)]


EntryInputs = Annotated[
    EntryInputsInline | EntryInputsCompacted | EntryInputsRetired,
    Field(discriminator="inputs"),
]


class InputsBlob(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    holder_id: str
    length: Annotated[int, Field(ge=0)]
    manifest_digest: str
    sha256: str


class RecordVisibilityTenant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    visibility: Literal["tenant"]


class RecordVisibilityPrincipal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    principal: str
    visibility: Literal["principal"]


RecordVisibility = Annotated[
    RecordVisibilityTenant | RecordVisibilityPrincipal,
    Field(discriminator="visibility"),
]
