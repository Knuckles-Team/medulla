# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: cluster.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Any

from pydantic import BaseModel, ConfigDict, Field


class ClusterExpansion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    child_clusters: list[ClusterSummary]
    edges: list[ClusterMemberEdge]
    nodes: list[ClusterMemberNode]


class ClusterLevelView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    clusters: list[ClusterSummary]
    inter_cluster_edges: list[InterClusterEdge]
    level: Annotated[int, Field(ge=0)]


class ClusterMemberEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dst_id: str
    src_id: str
    type: str


class ClusterMemberNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    properties: Any


class ClusterSummary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edge_count: float
    id: str
    label: str
    node_count: Annotated[int, Field(ge=0)]
    top_node_types: list[ClusterSummaryTopNodeTypesItem]


class InterClusterEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dst_idx: Annotated[int, Field(ge=0)]
    src_idx: Annotated[int, Field(ge=0)]
    weight: float


ClusterSummaryTopNodeTypesItemItem1 = Annotated[int, Field(ge=0)]


ClusterSummaryTopNodeTypesItem = Annotated[
    tuple[str, ClusterSummaryTopNodeTypesItemItem1],
    Field(
        min_length=2,
        max_length=2,
    ),
]
