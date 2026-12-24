# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: feature step.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import GraphSource


class FeatureStepEmbedding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dim: Annotated[int, Field(ge=0)] | None = None
    epochs: Annotated[int, Field(ge=0)] | None = None
    iterations: Annotated[int, Field(ge=0)] | None = None
    method: str | None = None
    seed: Annotated[int, Field(ge=0)] | None = None
    step: Literal["embedding"]
    walk_length: Annotated[int, Field(ge=0)] | None = None
    walks_per_node: Annotated[int, Field(ge=0)] | None = None
    window: Annotated[int, Field(ge=0)] | None = None


class FeatureStepNodeVector(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    step: Literal["node_vector"]


class FeatureStepNormalize(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    step: Literal["normalize"]


FeatureStep = Annotated[
    FeatureStepEmbedding | FeatureStepNodeVector | FeatureStepNormalize,
    Field(discriminator="step"),
]


class MethodMiningPipelineTrain(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MiningPipelineTrain"]
    params: MethodMiningPipelineTrainParams


class MethodMiningPipelineTrainParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    source: GraphSource | None = None
    spec: PipelineSpec
    writeback: bool | None = None
    x: list[list[float]] = Field(default_factory=list)
    y: list[int] = Field(default_factory=list)


class ModelSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: str | None = None
    family: str | None = None
    params: Any | None = None


class PipelineSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    features: list[FeatureStep] = Field(default_factory=list)
    label_property: str | None = None
    model: ModelSpec
    split: SplitSpec | None = None


class SplitSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    seed: Annotated[int, Field(ge=0)] | None = None
    shuffle: bool | None = None
    test_ratio: float | None = None
