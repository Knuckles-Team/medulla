# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: dist.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class DistAlgoBfs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Bfs: DistAlgoBfsBody


class DistAlgoBfsBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source: str


class DistAlgoPageRank(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    PageRank: DistAlgoPageRankBody


class DistAlgoPageRankBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    damping: float
    iterations: Annotated[int, Field(ge=0)]


class MethodDistributedCompute(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DistributedCompute"]
    params: MethodDistributedComputeParams


class MethodCreateMatView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CreateMatView"]
    params: MethodCreateMatViewParams


class MethodCreateMatViewParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algo: DistAlgo
    graphs: list[str]
    name: str


class MethodDistributedComputeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algo: DistAlgo
    graphs: list[str]


DistAlgo = DistAlgoPageRank | Literal["ConnectedComponents"] | DistAlgoBfs
