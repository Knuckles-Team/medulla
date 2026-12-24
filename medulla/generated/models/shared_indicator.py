# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: shared indicator.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_2 import Direction


class CandleBasis(str, Enum):
    RAW = "raw"
    HEIKIN_ASHI = "heikin_ashi"


class DataStatus(str, Enum):
    VALID = "valid"
    WARMING = "warming"
    STALE = "stale"
    UNAVAILABLE = "unavailable"


class IndicatorKindAtr(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["atr"]
    period: Annotated[int, Field(ge=0)]


class IndicatorKindSuperTrend(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    atr_period: Annotated[int, Field(ge=0)]
    basis: CandleBasis
    kind: Literal["super_trend"]
    multiplier_milli: Annotated[int, Field(ge=0)]


class IndicatorKindSma(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["sma"]
    period: Annotated[int, Field(ge=0)]


class IndicatorKindEma(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["ema"]
    period: Annotated[int, Field(ge=0)]


class IndicatorKindBand(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ema_period: Annotated[int, Field(ge=0)]
    kind: Literal["band"]
    sma_period: Annotated[int, Field(ge=0)]


class IndicatorKindHeikinAshi(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["heikin_ashi"]


IndicatorKind = Annotated[
    IndicatorKindAtr
    | IndicatorKindSuperTrend
    | IndicatorKindSma
    | IndicatorKindEma
    | IndicatorKindBand
    | IndicatorKindHeikinAshi,
    Field(discriminator="kind"),
]


class IndicatorSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: IndicatorKind
    version: Annotated[int, Field(ge=0)]


class SeriesIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calendar_id: str
    listing_id: str
    price_basis: str
    timeframe: Timeframe


class SignalKey(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    indicator_version: str
    param_hash: str
    series: SeriesIdentity


class SignalCheckpoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    atr: int | None = None
    data_status: DataStatus
    direction: Direction | None = None
    flip_reference_price: int | None = None
    kernel: SuperTrendCheckpoint
    key: SignalKey
    last_bar_close: int | None = None
    last_bar_open: int | None = None
    last_close: int | None = None
    last_flip_at: int | None = None
    line: int | None = None
    source_revision: str
    spec: IndicatorSpec


class SuperTrendCheckpoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    atr: int | None = None
    bars: Annotated[int, Field(ge=0)]
    direction: Direction | None = None
    ha_close: int | None = None
    ha_open: int | None = None
    lower: int | None = None
    prev_close: int | None = None
    true_range_sum: int
    upper: int | None = None


class TimeframeMinutes(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n: Annotated[int, Field(ge=0)]
    unit: Literal["minutes"]


class TimeframeHours(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n: Annotated[int, Field(ge=0)]
    unit: Literal["hours"]


class TimeframeDay(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    unit: Literal["day"]


class TimeframeWeek(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    unit: Literal["week"]


class TimeframeMonth(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    unit: Literal["month"]


Timeframe = Annotated[
    TimeframeMinutes | TimeframeHours | TimeframeDay | TimeframeWeek | TimeframeMonth,
    Field(discriminator="unit"),
]
