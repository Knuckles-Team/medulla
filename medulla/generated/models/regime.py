# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: regime.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodRegimeForecast(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RegimeForecast"]
    params: MethodRegimeForecastParams


class MethodRegimeSizingInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RegimeSizingInput"]
    params: MethodRegimeSizingInputParams


class HeldoutSample(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    horizon: Annotated[int, Field(ge=0)]
    model_revision: str
    ordered_state_ids: list[str]
    origin_as_of: str
    predicted_probability_vector: list[float]
    realized_state_id: str
    sample_id: str
    scoring_revision: str
    source_series_id: str
    target_observation_at: str


class HorizonThresholds(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    horizon: Annotated[int, Field(ge=0)]
    max_brier: float
    min_top_state_probability: float
    minimum_heldout_examples: Annotated[int, Field(ge=0)]


class MethodRegimeForecastParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: RegimeForecastRequest


class MethodRegimeSizingInputParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    forecast_digest: str
    policy: RegimeSizingPolicy
    request: RegimeForecastRequest


class RegimeCalibrationInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    policy: RegimeCalibrationPolicy
    samples: list[HeldoutSample]


class RegimeCalibrationPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    horizons: list[HorizonThresholds]
    policy_id: str
    revision: str


class RegimeForecastRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of: str
    calibration: RegimeCalibrationInput | None = Field(default=None)
    horizon_unit: str
    horizons: list[Annotated[int, Field(ge=0)]]
    model_id: str
    model_revision: str
    source_revision: str
    source_series_id: str
    supplied_p0: list[float] | None = Field(default=None)
    supplied_transition_matrix: list[list[float]] | None = Field(default=None)


class RegimeSizingPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fixed_point_scale: int
    instrument_id: str
    policy_id: str
    revision: str
    risk_cap: int
    target_weight_by_state: dict[str, int]
    unit: str
