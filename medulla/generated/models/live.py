# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: live.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodLiveArtifactPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["LiveArtifactPut"]
    params: MethodLiveArtifactPutParams


class ArtifactProvenance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    derived_by: RefreshRecord | None = None
    last_attempt: RefreshRecord | None = None


class LiveArtifact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    data: Any
    id: str
    provenance: ArtifactProvenance
    source: QuerySource
    template: str
    version: Annotated[int, Field(ge=0)]


class LiveArtifactView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact: LiveArtifact
    refreshes: list[RefreshEntry]


class MethodLiveArtifactPutParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact: LiveArtifact


class QueryLanguage(str, Enum):
    UQL = "uql"
    SQL = "sql"
    SPARQL = "sparql"


class QuerySource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    language: QueryLanguage
    text: str


class RefreshEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    new_version: Annotated[int, Field(ge=0)]
    record: RefreshRecord


class RefreshRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ended_at_ms: Annotated[int, Field(ge=0)]
    error: str | None = None
    row_count: Annotated[int, Field(ge=0)]
    started_at_ms: Annotated[int, Field(ge=0)]
