# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: finance.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import TrendFlip
from .shared_base_2 import Direction
from .shared_indicator import (
    DataStatus,
    IndicatorSpec,
    SeriesIdentity,
    SignalCheckpoint,
    SignalKey,
    Timeframe,
)


class AnalysisSnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    draft: AnalysisSnapshotDraft
    excludes_positions: bool
    informational_only: bool
    notices: SnapshotNotices


class AnalysisSnapshotDraft(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of: int | None = None
    claims: list[SnapshotClaim] = Field(default_factory=list)
    confidence: FlipConfidence | None = None
    created_at: int
    data_status: DataStatus
    decision_refs: list[str] = Field(default_factory=list)
    direction: Direction | None = None
    flips: list[TrendFlip]
    key: SignalKey
    last_close: int | None = None
    layers: list[str] = Field(default_factory=list)
    line: int | None = None
    source_revision: str
    spec: IndicatorSpec
    window: BarWindow


class BacktestRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    draft: BacktestRunDraft
    informational_only: bool
    validation: BacktestValidation


class BacktestRunDraft(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    costs: CostModel
    data_revisions: list[DataRevisionRef]
    fill_rule: FillRule
    fills: list[TradeFill]
    returns: list[float]
    signal_keys: list[str]
    strategy: str
    supersedes: str | None = None
    universe: list[UniverseMember]
    validation: ValidationInputs


class BacktestValidation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cpcv_min_train: Annotated[int, Field(ge=0)]
    cpcv_splits: Annotated[int, Field(ge=0)]
    deflated_sharpe: float
    observed_sharpe: float
    probability_backtest_overfit: float


class BarRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    close: int
    close_time: int
    high: int
    known_at: int
    low: int
    open: int
    open_time: int
    revision: Annotated[int, Field(ge=0)]
    status: BarStatus
    volume: int


class BarStatus(str, Enum):
    PROVISIONAL = "provisional"
    FINAL = "final"


class BarWindow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bars: Annotated[int, Field(ge=0)]
    from_open: int
    to_close: int


class ClaimAuthor(str, Enum):
    AGENT = "agent"
    PERSON = "person"


class ClaimSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record_ref: str | None = None
    title: str
    url: str | None = None


class CostModel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fee_bps: Annotated[int, Field(ge=0)]
    slippage_bps: Annotated[int, Field(ge=0)]


class DataRevisionRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    known_as_of: int
    series_id: str
    source_revision: str


class DecimateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bars: list[BarRecord]
    indicators: list[list[IndicatorPoint]] = Field(default_factory=list)
    width: Annotated[int, Field(ge=0)]


class DecimatedChart(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bars: list[BarRecord]
    decimated: bool
    indicators: list[list[IndicatorPoint]]
    source_bars: Annotated[int, Field(ge=0)]


class EarlyClose(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    close_minute: Annotated[int, Field(ge=0, le=65535)]
    day: int


class ExchangeCalendar(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    early_closes: list[EarlyClose]
    holidays: list[int]
    id: str
    offsets: list[UtcOffsetSpan]
    post_market_close_minute: Annotated[int, Field(ge=0, le=65535)] | None = None
    pre_market_open_minute: Annotated[int, Field(ge=0, le=65535)] | None = None
    session_close_minute: Annotated[int, Field(ge=0, le=65535)]
    session_open_minute: Annotated[int, Field(ge=0, le=65535)]
    trading_weekdays: Annotated[int, Field(ge=0, le=255)]


class FillRule(str, Enum):
    NEXT_BAR_OPEN = "next_bar_open"
    FIRST_PRICE_AFTER_KNOWN = "first_price_after_known"


class FinalityFilter(str, Enum):
    FINAL_ONLY = "final_only"
    INCLUDE_PROVISIONAL = "include_provisional"


class FinanceMarketOpEncodePoints(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["encode_points"]
    records: list[BarRecord]


class FinanceMarketOpResolve(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of: int | None = None
    finality: FinalityFilter
    op: Literal["resolve"]
    points: list[SeriesPoint] = Field(default_factory=list)
    records: list[BarRecord] = Field(default_factory=list)


class FinanceMarketOpRollup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bars: list[BarRecord]
    calendar: TradingCalendar
    op: Literal["rollup"]
    timeframe: Timeframe
    watermark: int


class FinanceMarketOpIndicators(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bars: list[BarRecord]
    op: Literal["indicators"]
    spec: IndicatorSpec


class FinanceMarketOpSignalReplay(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["signal_replay"]
    request: SignalReplayRequest


class FinanceMarketOpSignalAdvance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bars: list[BarRecord]
    checkpoint: SignalCheckpoint
    op: Literal["signal_advance"]


class FinanceMarketOpSignalScan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["signal_scan"]
    request: ScanRequest


class FinanceMarketOpFlipConfidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["flip_confidence"]
    request: FlipConfidenceRequest


class FinanceMarketOpBacktestRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    draft: BacktestRunDraft
    op: Literal["backtest_run"]


class FinanceMarketOpDecimate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["decimate"]
    request: DecimateRequest


class FinanceMarketOpLiquidityPanel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["liquidity_panel"]
    request: LiquidityPanelRequest


class FinanceMarketOpAnalysisSnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    draft: AnalysisSnapshotDraft
    op: Literal["analysis_snapshot"]


class CorporateActionKindSplit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["split"]
    from_: int = Field(..., ge=0, alias="from")
    to: Annotated[int, Field(ge=0)]


class CorporateActionKindDividend(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["dividend"]
    amount_ticks: int


class CorporateActionKindSymbolChange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["symbol_change"]
    new_ticker: str


class CorporateActionKindDelisting(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["delisting"]


CorporateActionKind = Annotated[
    CorporateActionKindSplit
    | CorporateActionKindDividend
    | CorporateActionKindSymbolChange
    | CorporateActionKindDelisting,
    Field(discriminator="kind"),
]


class CorporateAction(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: CorporateActionKind
    effective_time: int
    known_at: int
    listing_id: str
    revision: Annotated[int, Field(ge=0)]
    source: str


class DollarCostAverageFixedAmountBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    amount_minor_units: int


class StrategyKind(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    DollarCostAverageFixedAmount: DollarCostAverageFixedAmountBody


class StrategySpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: StrategyKind
    version: Annotated[int, Field(ge=0)]


class FinanceMarketOpCorporateActions(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of: int | None = None
    op: Literal["corporate_actions"]
    records: list[CorporateAction]


class FinanceMarketOpStrategyEvaluate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["strategy_evaluate"]
    spec: StrategySpec


FinanceMarketOp = Annotated[
    FinanceMarketOpEncodePoints
    | FinanceMarketOpResolve
    | FinanceMarketOpRollup
    | FinanceMarketOpIndicators
    | FinanceMarketOpSignalReplay
    | FinanceMarketOpSignalAdvance
    | FinanceMarketOpSignalScan
    | FinanceMarketOpFlipConfidence
    | FinanceMarketOpBacktestRun
    | FinanceMarketOpDecimate
    | FinanceMarketOpLiquidityPanel
    | FinanceMarketOpAnalysisSnapshot
    | FinanceMarketOpCorporateActions
    | FinanceMarketOpStrategyEvaluate,
    Field(discriminator="op"),
]


class FlipAbstainReasonDataNotValid(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    data_status: DataStatus
    reason: Literal["data_not_valid"]


class FlipAbstainReasonInsufficientHistory(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n: Annotated[int, Field(ge=0)]
    n_min: Annotated[int, Field(ge=0)]
    reason: Literal["insufficient_history"]


class FlipAbstainReasonRegimeUnsupported(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n: Annotated[int, Field(ge=0)]
    n_min: Annotated[int, Field(ge=0)]
    reason: Literal["regime_unsupported"]
    regime: Annotated[int, Field(ge=0)]


class FlipAbstainReasonDrift(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    earlier_lower: float
    earlier_upper: float
    reason: Literal["drift"]
    recent_rate: float


class FlipAbstainReasonAmbiguousSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    reason: Literal["ambiguous_set"]


FlipAbstainReason = Annotated[
    FlipAbstainReasonDataNotValid
    | FlipAbstainReasonInsufficientHistory
    | FlipAbstainReasonRegimeUnsupported
    | FlipAbstainReasonDrift
    | FlipAbstainReasonAmbiguousSet,
    Field(discriminator="reason"),
]


class FlipConfidenceCalibrated(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alpha_permille: Annotated[int, Field(ge=0)]
    follows_through: bool
    horizon_bars: Annotated[int, Field(ge=0)]
    n_calibration: Annotated[int, Field(ge=0)]
    outcome: Literal["calibrated"]
    probability: float


class FlipConfidenceAbstained(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    horizon_bars: Annotated[int, Field(ge=0)]
    outcome: Literal["abstained"]
    reason: FlipAbstainReason


FlipConfidence = Annotated[
    FlipConfidenceCalibrated | FlipConfidenceAbstained,
    Field(discriminator="outcome"),
]


class FlipConfidenceRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alpha_permille: Annotated[int, Field(ge=0)]
    asset_class: str
    data_status: DataStatus
    direction: Direction
    features: FlipFeatures
    history: list[FlipOutcomeSample]
    horizon_bars: Annotated[int, Field(ge=0)]
    indicator_version: str
    n_min: Annotated[int, Field(ge=0)]
    timeframe: Timeframe


class FlipFeatures(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    above_200w_sma: bool
    regime: Annotated[int, Field(ge=0)]
    timeframe_agreement: bool


class FlipOutcomeSample(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    direction: Direction
    effective_at: int
    features: FlipFeatures
    followed_through: bool


class IndicatorPoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    close_time: int
    open_time: int
    value: IndicatorValue


class IndicatorValueWarming(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["warming"]


class IndicatorValueLine(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["line"]
    value: int


class IndicatorValueBand(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ema: int
    kind: Literal["band"]
    sma: int


class IndicatorValueTrail(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    atr: int
    direction: Direction
    kind: Literal["trail"]
    line: int


class IndicatorValueCandle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    close: int
    high: int
    kind: Literal["candle"]
    low: int
    open: int


IndicatorValue = Annotated[
    IndicatorValueWarming
    | IndicatorValueLine
    | IndicatorValueBand
    | IndicatorValueTrail
    | IndicatorValueCandle,
    Field(discriminator="kind"),
]


class LiquidityDirection(str, Enum):
    INCREASING = "increasing"
    DECREASING = "decreasing"
    UNCHANGED = "unchanged"
    UNAVAILABLE = "unavailable"


class LiquidityHeatCell(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    change_usd: int | None = None
    contribution_usd: int
    direction: LiquidityDirection
    observation_ms: int
    observed_ms: int
    previous_observation_ms: int | None = None
    previous_observed_ms: int | None = None
    previous_source_ref: str | None = None
    previous_vintage_ms: int | None = None
    series: LiquiditySeries
    source_ref: str
    vintage_ms: int


class LiquidityObservation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    observation_ms: int
    observed_ms: int
    series: LiquiditySeries
    source_ref: str
    value_milliunits: int
    vintage_ms: int


class LiquidityPanel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of_ms: int
    heat: list[LiquidityHeatCell]
    max_age_ms: int
    net_liquidity_usd: int
    version: Annotated[int, Field(ge=0)]


class LiquidityPanelRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of_ms: int
    max_age_ms: int
    observations: list[LiquidityObservation]
    version: Annotated[int, Field(ge=0)]


class LiquiditySeries(str, Enum):
    WALCL = "walcl"
    WDTGAL = "wdtgal"
    RRPONTSYD = "rrpontsyd"


class MethodFinanceMarket(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceMarket"]
    params: MethodFinanceMarketParams


class MethodFinanceMarketParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: FinanceMarketOp


class ScanFilter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    direction: Direction | None = None
    flipped_since: int | None = None
    statuses: list[DataStatus] = Field(default_factory=list)
    timeframe: Timeframe | None = None


class ScanRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    filter: ScanFilter | None = None
    limit: Annotated[int, Field(ge=0)]
    states: list[SignalCheckpoint]


class SeriesPoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ts: int
    values: list[float]


class SignalReplayRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of: int | None = None
    records: list[BarRecord]
    series: SeriesIdentity
    spec: IndicatorSpec
    stale_after: int | None = None


class SnapshotClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    author: ClaimAuthor
    sources: list[ClaimSource]
    text: str


class SnapshotNotices(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    hallucination: str
    informational_only: str
    mechanical_trigger: str
    version: Annotated[int, Field(ge=0)]


class TradeFill(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    direction: Direction
    fill_at: int
    fill_price: int
    known_at: int
    listing_id: str


class TradingCalendarUtc24x7(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["utc24x7"]


class TradingCalendarExchange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calendar: ExchangeCalendar
    kind: Literal["exchange"]


TradingCalendar = Annotated[
    TradingCalendarUtc24x7 | TradingCalendarExchange,
    Field(discriminator="kind"),
]


class UniverseMember(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_: int = Field(..., alias="from")
    listing_id: str
    until: int | None = None


class UtcOffsetSpan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_: int = Field(..., alias="from")
    offset_minutes: Annotated[int, Field(ge=-32768, le=32767)]


class ValidationInputs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    embargo: Annotated[int, Field(ge=0)]
    n_groups: Annotated[int, Field(ge=0)]
    n_test_groups: Annotated[int, Field(ge=0)]
    n_trials: Annotated[int, Field(ge=0)]
    performance: list[list[float]]
    purge_window: Annotated[int, Field(ge=0)]
