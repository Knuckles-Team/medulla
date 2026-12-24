# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: loop.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodLoops(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Loops"]
    params: MethodLoopsParams


class ImprovementSample(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_ms: Annotated[int, Field(ge=0)]
    metric: str
    value_micro: int


class LoopOpBeacon(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    epoch: Annotated[int, Field(ge=0)]
    loop_id: str
    op: Literal["beacon"]
    stage: str


class LoopOpClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    loop_id: str
    objective_digest: str = Field(default="")
    op: Literal["claim"]
    priority: Annotated[int, Field(ge=0)] = Field(default=0)


class LoopOpFileGap(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    epoch: Annotated[int, Field(ge=0)]
    evidence: list[str]
    gap_id: str
    loop_id: str
    op: Literal["file_gap"]
    severity_ppm: Annotated[int, Field(ge=0)]


class LoopOpGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    loop_id: str
    op: Literal["get"]


class LoopOpMine(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    epoch: Annotated[int, Field(ge=0)]
    failure_sequences: list[list[str]]
    loop_id: str
    op: Literal["mine"]


class LoopOpOffer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    epoch: Annotated[int, Field(ge=0)]
    gap_id: str
    loop_id: str
    op: Literal["offer"]


class LoopOpRatchet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    change_at_ms: Annotated[int, Field(ge=0)]
    epoch: Annotated[int, Field(ge=0)]
    loop_id: str
    metric: str
    op: Literal["ratchet"]


class LoopOpRecordSample(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    epoch: Annotated[int, Field(ge=0)]
    loop_id: str
    op: Literal["record_sample"]
    sample: ImprovementSample


class LoopOpRelease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    epoch: Annotated[int, Field(ge=0)]
    loop_id: str
    op: Literal["release"]


class LoopOpSettle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    epoch: Annotated[int, Field(ge=0)]
    gap_id: str
    loop_id: str
    op: Literal["settle"]


class MethodLoopsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: LoopOp


LoopOp = Annotated[
    LoopOpClaim
    | LoopOpRelease
    | LoopOpBeacon
    | LoopOpFileGap
    | LoopOpOffer
    | LoopOpSettle
    | LoopOpRecordSample
    | LoopOpRatchet
    | LoopOpMine
    | LoopOpGet,
    Field(discriminator="op"),
]


class GapState(str, Enum):
    OPEN = "open"
    OFFERED = "offered"
    SETTLED = "settled"


class Gap(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence: list[str]
    gap_id: str
    loop_id: str
    severity_ppm: Annotated[int, Field(ge=0)]
    state: GapState


class ImprovementLedger(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    loop_id: str
    samples: list[ImprovementSample]


class LoopInstance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    created_at_ms: Annotated[int, Field(ge=0)]
    lease: LoopLease | None = None
    loop_id: str
    objective_digest: str
    priority: Annotated[int, Field(ge=0)]
    state: LoopState
    tenant_id: str


class LoopLease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    epoch: Annotated[int, Field(ge=0)]
    expires_at_ms: Annotated[int, Field(ge=0)]
    holder: str


class LoopState(str, Enum):
    SUBMITTED = "submitted"
    RUNNING = "running"
    PENDING = "pending"
    VALIDATING = "validating"
    PAUSED = "paused"
    ORPHANED = "orphaned"
    COMPLETED = "completed"
    FAILED = "failed"
    CANCELLED = "cancelled"
    REJECTED = "rejected"
    MAX_ITERATIONS_EXCEEDED = "max_iterations_exceeded"
    BUDGET_EXCEEDED = "budget_exceeded"
    WALL_CLOCK_EXCEEDED = "wall_clock_exceeded"
    STALLED = "stalled"
    ERROR_THRESHOLD_EXCEEDED = "error_threshold_exceeded"
    EXTERNAL_EVENT_SATISFIED = "external_event_satisfied"


class LoopTransition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str
    at_ms: Annotated[int, Field(ge=0)]
    epoch: Annotated[int, Field(ge=0)]
    event: str
    from_: str = Field(..., alias="from")
    to: str


class LoopView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    beacons: list[StageBeacon]
    gaps: list[Gap]
    instance: LoopInstance
    ledger: ImprovementLedger
    offers: list[OfferEvidence]
    patterns: list[MinedPattern]
    ratchets: list[RatchetEvidence]
    transitions: list[LoopTransition]


class MinedPattern(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    sequence: list[str]
    support: Annotated[int, Field(ge=0)]


class OfferEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capacity: Annotated[int, Field(ge=0)]
    gap_id: str
    open_offers: Annotated[int, Field(ge=0)]
    rate_ppm: Annotated[int, Field(ge=0)]
    saturation_ppm: Annotated[int, Field(ge=0)]
    severity_ppm: Annotated[int, Field(ge=0)]


class RatchetEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after_mean_micro: int
    after_samples: Annotated[int, Field(ge=0)]
    before_mean_micro: int
    before_samples: Annotated[int, Field(ge=0)]
    change_at_ms: Annotated[int, Field(ge=0)]
    metric: str
    verdict: RatchetVerdict


class RatchetVerdict(str, Enum):
    KEEP = "keep"
    REVERT = "revert"


class StageBeacon(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_ms: Annotated[int, Field(ge=0)]
    loop_id: str
    stage: str
