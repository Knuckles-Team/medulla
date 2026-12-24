# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: fitted.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class DecisionTree(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    nodes: list[TreeNode]


class FittedModelLinear(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["Linear"]
    model: FittedModelLinearModel


class FittedModelTree(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["Tree"]
    model: DecisionTree


class FittedModelForest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["Forest"]
    model: FittedModelForestModel


class FittedModelGradientBoosting(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["GradientBoosting"]
    model: FittedModelGradientBoostingModel


class FittedModelAdaBoost(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["AdaBoost"]
    model: FittedModelAdaBoostModel


class FittedModelSvr(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["Svr"]
    model: FittedModelSvrModel


FittedModel = Annotated[
    FittedModelLinear
    | FittedModelTree
    | FittedModelForest
    | FittedModelGradientBoosting
    | FittedModelAdaBoost
    | FittedModelSvr,
    Field(discriminator="kind"),
]


class FittedModelAdaBoostModel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    trees: list[DecisionTree]
    weights: list[float]


class FittedModelForestModel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    trees: list[DecisionTree]


class FittedModelGradientBoostingModel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    init: float
    learning_rate: float
    trees: list[DecisionTree]


class FittedModelLinearModel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    coefficients: list[float]
    intercept: float


class FittedModelSvrModel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dual_coef: list[float]
    gamma: float
    intercept: float
    kernel: str
    support_vectors: list[list[float]]


class MethodDsPredictEstimator(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DsPredictEstimator"]
    params: MethodDsPredictEstimatorParams


class MethodDsPredictEstimatorParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model: FittedModel
    x: list[list[float]]


class TreeNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature: int
    left: int
    right: int
    threshold: float
    value: float
