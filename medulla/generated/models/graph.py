# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: graph.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class GraphListing(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    completeness_cursor: MaterializationCursor | None = None
    index_manifests: list[IndexManifestListing]
    materialization: MaterializationPhase | None = None
    name: str
    source_snapshot_version: Annotated[int, Field(ge=0)] | None = None
    type: GraphType
    valid: bool


class GraphType(str, Enum):
    AGENT = "Agent"
    TEAM = "Team"
    TENANT = "Tenant"
    GLOBAL = "Global"
    COMMONS = "Commons"


class IndexCompleteness(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    complete: bool
    edges: Annotated[int, Field(ge=0)]
    nodes: Annotated[int, Field(ge=0)]


class IndexManifestListing(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    build_version: Annotated[int, Field(ge=0)]
    completeness_cursor: IndexCompleteness
    kind: str
    source_snapshot_version: Annotated[int, Field(ge=0)]
    validity: str


class MaterializationCursor(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edge_offset: Annotated[int, Field(ge=0)]
    node_offset: Annotated[int, Field(ge=0)]


class MaterializationPhase(str, Enum):
    CATALOG_ONLY = "catalog_only"
    PARTIAL = "partial"
    COMPLETE = "complete"
    FAILED = "failed"


class MethodCreateGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CreateGraph"]
    params: MethodCreateGraphParams


class MethodCreateGraphParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph_name: str
    graph_type: GraphType


ListGraphsResult = list[GraphListing]
