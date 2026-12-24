# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: meeting.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodMeetingSummaryCommit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MeetingSummaryCommit"]
    params: MethodMeetingSummaryCommitParams


class MeetingSummaryCommitRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claims: list[SummaryClaim]
    meeting_id: str
    receipt: SummaryReceipt
    summary_id: str


class MeetingSummaryRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claims: list[SummaryClaim]
    context_digest: str
    model: str
    output_digest: str
    policy_revision: str
    provider: str
    receipt_digest: str
    receipt_id: str
    stale: bool
    summary_id: str
    transcript_digest: str


class MeetingSummaryGetAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    summary: MeetingSummaryRecord | None


class MethodMeetingSummaryCommitParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: MeetingSummaryCommitRequest


class SummaryCitation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end: Annotated[int, Field(ge=0)]
    span_id: str
    start: Annotated[int, Field(ge=0)]


class SummaryClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    citations: list[SummaryCitation]
    claim_id: str
    text: str


class SummaryReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    input_context_digest: str
    model: str
    output_digest: str
    owner_requirement_id: str
    policy_revision: str
    provider: str
    receipt_digest: str
    receipt_id: str
