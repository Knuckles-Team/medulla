# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: numeric.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodNumericEvaluate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["NumericEvaluate"]
    params: MethodNumericEvaluateParams


class EwmaSmoothingHalfLife(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    half_life: float


class EwmaSmoothingSpan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    span: float


class MethodNumericEvaluateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: NumericEvaluateOp


class NumericEvaluateOpAdf(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_lag: Annotated[int, Field(ge=0)]
    op: Literal["adf"]
    series: list[float]


class NumericEvaluateOpBrier(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    forecasts: list[float]
    op: Literal["brier"]
    outcomes: list[float]


class NumericEvaluateOpDeflatedSharpe(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n_trials: Annotated[int, Field(ge=0)]
    observed_sr: float
    op: Literal["deflated_sharpe"]
    sr_returns: list[float]


class NumericEvaluateOpDieboldMariano(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    h: Annotated[int, Field(ge=0)]
    losses_a: list[float]
    losses_b: list[float]
    op: Literal["diebold_mariano"]


class NumericEvaluateOpEffectiveIndependentN(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["effective_independent_n"]
    returns_matrix: list[list[float]]


class NumericEvaluateOpEwma(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["ewma"]
    smoothing: EwmaSmoothing
    values: list[float]


class NumericEvaluateOpInformationCoefficient(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    forward_returns: list[float]
    op: Literal["information_coefficient"]
    signal: list[float]


class NumericEvaluateOpInformationRatio(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ic: float
    n_independent: float
    op: Literal["information_ratio"]


class NumericEvaluateOpKalmanBeta(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    asset_returns: list[float]
    beta0: float
    market_returns: list[float]
    op: Literal["kalman_beta"]
    p0: float
    q: float
    r: float


class NumericEvaluateOpKalmanLevel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    f: float
    h: float
    observations: list[float]
    op: Literal["kalman_level"]
    p0: float
    q: float
    r: float
    x0: float


class NumericEvaluateOpKalmanVolatility(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    annualization: float
    log_var0: float | None = None
    op: Literal["kalman_volatility"]
    p0: float
    q: float
    r: float
    returns: list[float]


class NumericEvaluateOpOuCalibrate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dt: float
    op: Literal["ou_calibrate"]
    spread: list[float]


class NumericEvaluateOpOuThresholds(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cost: float
    mu: float
    op: Literal["ou_thresholds"]
    sigma: float
    sigma_eq: float
    theta: float


class NumericEvaluateOpProbabilityOfBacktestOverfit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    insample: list[list[float]]
    oos: list[list[float]]
    op: Literal["probability_of_backtest_overfit"]


class NumericEvaluateOpPurgedCpcv(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    embargo: Annotated[int, Field(ge=0)]
    n_groups: Annotated[int, Field(ge=0)]
    n_samples: Annotated[int, Field(ge=0)]
    n_test_groups: Annotated[int, Field(ge=0)]
    op: Literal["purged_cpcv"]
    purge_window: Annotated[int, Field(ge=0)]


class NumericEvaluateOpRegimeHmm(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_iter: Annotated[int, Field(ge=0)]
    n_states: Annotated[int, Field(ge=0)]
    observations: list[float]
    op: Literal["regime_hmm"]
    tol: float


class NumericEvaluateOpRollingZScore(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["rolling_z_score"]
    values: list[float]
    window: Annotated[int, Field(ge=0)]


EwmaSmoothing = EwmaSmoothingSpan | EwmaSmoothingHalfLife


NumericEvaluateOp = Annotated[
    NumericEvaluateOpRollingZScore
    | NumericEvaluateOpEwma
    | NumericEvaluateOpInformationCoefficient
    | NumericEvaluateOpInformationRatio
    | NumericEvaluateOpEffectiveIndependentN
    | NumericEvaluateOpDieboldMariano
    | NumericEvaluateOpDeflatedSharpe
    | NumericEvaluateOpPurgedCpcv
    | NumericEvaluateOpProbabilityOfBacktestOverfit
    | NumericEvaluateOpBrier
    | NumericEvaluateOpKalmanLevel
    | NumericEvaluateOpKalmanBeta
    | NumericEvaluateOpKalmanVolatility
    | NumericEvaluateOpOuCalibrate
    | NumericEvaluateOpOuThresholds
    | NumericEvaluateOpAdf
    | NumericEvaluateOpRegimeHmm,
    Field(discriminator="op"),
]
