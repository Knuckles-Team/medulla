# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: correction.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodCorrectionRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CorrectionRecord"]
    params: MethodCorrectionRecordParams


class CorrectionSource(str, Enum):
    HUMAN = "human"
    REVIEW_COMMENT = "review_comment"
    REVIEW_REJECTION = "review_rejection"


class Correction(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str
    after: str
    at_ms: Annotated[int, Field(ge=0)]
    before: str
    correction_id: str
    produced_by: str
    source: CorrectionSource = CorrectionSource.HUMAN
    target: str
    task_class: str


class CorrectionInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after: str
    at_ms: Annotated[int, Field(ge=0)]
    before: str
    correction_id: str
    source: CorrectionSource = CorrectionSource.HUMAN
    target: str


class CorrectionOpRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    correction: CorrectionInput
    op: Literal["record"]


class CorrectionOpNearest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["nearest"]
    target: str


class CorrectionOpGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["get"]
    receipt_id: str


class CorrectionOpOutcomes(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["outcomes"]
    rule_id: str | None = None


CorrectionOp = Annotated[
    CorrectionOpRecord | CorrectionOpNearest | CorrectionOpGet | CorrectionOpOutcomes,
    Field(discriminator="op"),
]


class MethodCorrectionRecordParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: CorrectionOp


class RuleCandidate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rule_id: str
    task_class: str
    text_digest: str


class OutcomeTag(str, Enum):
    INDEPENDENT = "independent"


class CorrectionOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome_id: str
    tag: OutcomeTag
    value: float


class EvalCase(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    case_id: str
    expected_digest: str
    input_digest: str


class CorrectionEffect(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    eval_case: EvalCase
    outcome: CorrectionOutcome
    receipt_id: str
    rule_candidate: RuleCandidate


class CorrectionRecorded(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    effect: CorrectionEffect
    receipt_id: str


class CorrectionRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    correction: Correction
    effect: CorrectionEffect
    receipt_id: str
