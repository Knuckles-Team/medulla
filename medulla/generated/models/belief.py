# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: belief.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import EvidenceClass
from .shared_base_1 import EvidenceChannel


class MethodFinanceOrderStage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceOrderStage"]
    params: MethodFinanceOrderStageParams


class MethodFinanceOrderLimitCheck(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FinanceOrderLimitCheck"]
    params: MethodFinanceOrderLimitCheckParams


class MethodBeliefRevise(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BeliefRevise"]
    params: MethodBeliefReviseParams


class EvidenceRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    owner_requirement_id: str
    record_id: str
    revision: int = Field(ge=0)


class OrderProposalSnapshot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    canonical_payload_bytes: list[int]
    decision_digest: str
    decision_id: str
    decision_revision: int = Field(ge=0)
    evidence_refs: list[EvidenceRef]
    payload_schema_id: str
    payload_schema_revision: str
    payload_sha256: str
    policy_digest: str
    policy_id: str
    policy_revision: int = Field(ge=0)
    predecessor_digest: str | None = None
    proposal_id: str
    revision: int = Field(ge=0)
    tenant_id: str


class MethodFinanceOrderStageParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    snapshot: OrderProposalSnapshot
    expected_head_revision: int | None = Field(default=None, ge=0)
    expected_head_digest: str | None = None


class MethodFinanceOrderLimitCheckParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    proposal: OrderProposalSnapshot


class BeliefReviseRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    advance: list[ContradictionMove] = Field(default_factory=list)
    claim_ids: list[str]
    graph: str
    premises: list[PremiseRef2] = Field(default_factory=list)
    texts: dict[str, str] = Field(default_factory=dict)


class ContradictionMove(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    contradiction_id: str
    to: ContradictionStatus


class ContradictionStatus(str, Enum):
    OPEN = "open"
    PROPOSED = "proposed"
    RESOLVED = "resolved"


class MethodBeliefReviseParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: BeliefReviseRequest


class PremiseRef2(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    channel: EvidenceChannel
    claim_id: str
    class_: EvidenceClass = Field(..., alias="class")
    premise_id: str
    supports: bool
    weight_ppm: Annotated[int, Field(ge=0)]


class BeliefPassResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claims_visited: Annotated[int, Field(ge=0)]
    contradictions: list[ContradictionRecord]
    evidence_edges: Annotated[int, Field(ge=0)]
    friction: list[FrictionFinding]
    pass_id: str
    retractions: list[RetractionProposal]
    revisions: list[BeliefRevision]


class BeliefRevision(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str
    oppose: list[EvidenceRef]
    pass_id: str
    posterior_micro: int
    prior_micro: int
    reason: str
    support: list[EvidenceRef]
    weakest_class: EvidenceClass


class ContradictionRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    contradiction_id: str
    detected_at_ms: Annotated[int, Field(ge=0)]
    evidence: list[str]
    left: str
    right: str
    status: ContradictionStatus


class FrictionFinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    left: str
    opposes: bool
    right: str
    similarity_ppm: Annotated[int, Field(ge=0)]


class RetractionProposal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str
    evidence_class: EvidenceClass
    posterior_micro: int
