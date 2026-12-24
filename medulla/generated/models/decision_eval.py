# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: decision eval.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated

from pydantic import BaseModel, ConfigDict, Field

from .._shared import UnitRationalWire
from .shared_bounded import DecisionEvalReceipt, DecisionJobRecord


class DecisionReceiptPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    next_after: str | None = None
    receipts: BoundedVec_DecisionEvalReceipt_50


class DecisionReceiptTimelineEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    receipt: DecisionEvalReceipt
    submitted_at_ms: Annotated[int, Field(ge=0)]
    threshold_alert: DecisionThresholdAssessment | None = None


class DecisionReceiptTimelinePage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: BoundedVec_DecisionReceiptTimelineEntry_50
    next_after: str | None = None


class DecisionThresholdAssessment(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    act_risk_above_policy: bool | None = None
    alpha: UnitRationalWire
    coverage_below_policy: bool | None = None
    delta: UnitRationalWire
    epsilon: UnitRationalWire
    insufficient_support: bool
    n_min: Annotated[int, Field(ge=0)]
    policy_digest: str


BoundedVec_DecisionEvalReceipt_50 = Annotated[
    list[DecisionEvalReceipt],
    Field(
        max_length=50,
    ),
]


BoundedVec_DecisionReceiptTimelineEntry_50 = Annotated[
    list[DecisionReceiptTimelineEntry],
    Field(
        max_length=50,
    ),
]


DecisionEvalReceiptResult = DecisionEvalReceipt | None


DecisionEvalReceiptsResult = DecisionReceiptPage


DecisionEvalStatusResult = DecisionJobRecord | None


DecisionEvalSubmitResult = DecisionJobRecord


DecisionEvalTimelineResult = DecisionReceiptTimelinePage


DecisionEvalResult = (
    DecisionEvalReceiptResult
    | DecisionEvalReceiptsResult
    | DecisionEvalStatusResult
    | DecisionEvalSubmitResult
    | DecisionEvalTimelineResult
)
