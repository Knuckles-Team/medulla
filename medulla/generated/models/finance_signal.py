# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: finance signal.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class BayesFuseRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    default_accuracy: float | None = None
    default_weight: float | None = None
    directions: dict[str, Annotated[int, Field(ge=-128, le=127)]]
    max_pbo: float | None = None
    min_sharpe: float | None = None
    prior: float | None = None
    priors: list[FusionPrior] = Field(default_factory=list)


class FinanceSignalModelsOpBayesFuse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["bayes_fuse"]
    request: BayesFuseRequest


class FinanceSignalModelsOpInsiderEquilibrium(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["insider_equilibrium"]
    request: InsiderEquilibriumRequest


FinanceSignalModelsOp = Annotated[
    FinanceSignalModelsOpBayesFuse | FinanceSignalModelsOpInsiderEquilibrium,
    Field(discriminator="op"),
]


class FusionPrior(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    directional_accuracy: float
    name: str
    pbo: float
    standalone_sharpe: float


class InsiderEquilibriumRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    inputs: InsiderInputs
    steps: Annotated[int, Field(ge=0)]


class InsiderInputs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    civil_penalty_rate: float
    criminal_penalty: float
    enforcement: float
    gap_var: float | None = None
    horizon: float
    sigma_u: float
    sigma_v: float
    surveillance_kappa: float


class MethodFinanceSignalModels(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceSignalModels"]
    params: MethodFinanceSignalModelsParams


class MethodFinanceSignalModelsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: FinanceSignalModelsOp
