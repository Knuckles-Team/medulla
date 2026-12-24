# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: fitted classifier.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import VectorSource
from .shared_op import Plan


class ClassifierFitResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: str
    classes: list[int]
    model: FittedClassifier
    n_samples: Annotated[int, Field(ge=0)]


class FittedClassifierGaussianNb(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["GaussianNb"]
    model: FittedClassifierGaussianNbModel


class FittedClassifierMultinomialNb(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["MultinomialNb"]
    model: FittedClassifierMultinomialNbModel


class FittedClassifierKnn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["Knn"]
    model: FittedClassifierKnnModel


class FittedClassifierLinearOvr(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["LinearOvr"]
    model: FittedClassifierLinearOvrModel


FittedClassifier = Annotated[
    FittedClassifierGaussianNb
    | FittedClassifierMultinomialNb
    | FittedClassifierKnn
    | FittedClassifierLinearOvr,
    Field(discriminator="kind"),
]


class FittedClassifierGaussianNbModel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    classes: list[int]
    means: list[list[float]]
    priors: list[float]
    vars: list[list[float]]


class FittedClassifierKnnModel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    classes: list[int]
    k: Annotated[int, Field(ge=0)]
    x: list[list[float]]
    y: list[int]


class FittedClassifierLinearOvrModel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    biases: list[float]
    classes: list[int]
    kind: str
    weights: list[list[float]]


class FittedClassifierMultinomialNbModel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_log_prior: list[float]
    classes: list[int]
    feature_log_prob: list[list[float]]


class MethodMineClassifyPredict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MineClassifyPredict"]
    params: MethodMineClassifyPredictParams


class MethodMineClassifyPredictParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_claim: bool | None = None
    model: FittedClassifier
    plan: Plan | None = None
    source: VectorSource | None = None
    writeback: bool | None = None
    x: list[list[float]] = Field(default_factory=list)
