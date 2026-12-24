# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: writeback.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import ProposalInput, RiskTier


class GovernedChangeSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approvals: list[WritebackApproval]
    change_set_id: str
    proposals: list[ProposalInput]


class PreflightVerdictProceed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    verdict: Literal["proceed"]


class PreflightVerdictQueue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    verdict: Literal["queue"]


class PreflightVerdictRefuse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: str
    detail: str
    verdict: Literal["refuse"]


PreflightVerdict = Annotated[
    PreflightVerdictProceed | PreflightVerdictQueue | PreflightVerdictRefuse,
    Field(discriminator="verdict"),
]


class ProposalKind(str, Enum):
    INVENTORY_CREATION = "inventory_creation"
    FINDING_TICKET = "finding_ticket"


class ProposalRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of_ms: int
    external_id: str
    id: str
    kind: ProposalKind
    risk_tier: RiskTier | None = None
    system_of_record: str


class WritebackApproval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approved_at_ms: int
    approver: str
    proposal_id: str


class WritebackOutcomePreflight(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    result: Literal["preflight"]
    verdict: PreflightVerdict


class WritebackOutcomeProposals(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    proposals: list[ProposalRow]
    result: Literal["proposals"]


class WritebackOutcomeQueued(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    proposal_ids: list[str]
    queue_id: str
    result: Literal["queued"]


class WritebackOutcomeApproved(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approval: WritebackApproval
    result: Literal["approved"]


class WritebackOutcomeReleased(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    change_set: GovernedChangeSet
    result: Literal["released"]


class QueueStatus(str, Enum):
    PENDING = "pending"
    RELEASED = "released"


class QueueView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approvals: list[WritebackApproval]
    fully_approved: bool
    proposals: list[ProposalInput]
    queue_id: str
    queued_by: str
    status: QueueStatus


class WritebackOutcomeListed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    queue: QueueView
    result: Literal["listed"]


WritebackOutcome = Annotated[
    WritebackOutcomePreflight
    | WritebackOutcomeProposals
    | WritebackOutcomeQueued
    | WritebackOutcomeApproved
    | WritebackOutcomeReleased
    | WritebackOutcomeListed,
    Field(discriminator="result"),
]
