# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: claim.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import EvidenceChannel, ObserverRef, ProofReceipt


class MethodClaims(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Claims"]
    params: MethodClaimsParams


class ArtifactSeal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str


class ClaimGetResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact: ResearchArtifact | None = None
    claim: ClaimRecord | None = None


class ClaimPerspective(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    observer: ObserverRef
    statement: str | None = None
    subject: str


class ClaimOpAdvance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str
    op: Literal["advance"]
    to: ClaimState


class ClaimOpCompileArtifact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_id: str
    claim_ids: list[str]
    code_specs: list[str]
    cohort_id: str
    exploration_edges: list[tuple[str, str]]
    op: Literal["compile_artifact"]


class ClaimOpGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_id: str | None = None
    as_observer: ObserverRef | None = None
    claim_id: str | None = None
    op: Literal["get"]


class ClaimOpPropose(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str
    op: Literal["propose"]
    perspective: ClaimPerspective | None = None


class ProofStanding(str, Enum):
    PROVEN = "proven"
    UNPROVEN = "unproven"


class ClaimOpRecordEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    channel: EvidenceChannel | None = None
    claim_id: str
    evidence_id: str
    feed: FeedItem | None = None
    op: Literal["record_evidence"]
    proof: ProofReceipt | None = None
    session_id: str | None = None
    source_digest: str
    stances: dict[str, Stance] | None = None
    supports: bool
    weight_ppm: Annotated[int, Field(ge=0)]


class ClaimOpProvenClaims(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    axiom: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    op: Literal["proven_claims"]


class ProvenClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_digest: str
    axioms: list[str]
    checker_id: str
    claim_id: str
    declaration: str
    standing: ProofStanding
    toolchain_version: str


class ProvenClaimsResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claims: list[ProvenClaim]


class ClaimRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str
    contradiction_pairs: list[tuple[str, str]]
    evidence: list[Evidence]
    feeds: list[FeedGrade]
    log_odds_micro: int
    perspective: ClaimPerspective | None = None
    proof_standing: ProofStanding = ProofStanding.UNPROVEN
    stances: dict[str, Stance]
    state: ClaimState
    tenant_id: str
    transitions: list[LifecycleTransition]


class ClaimState(str, Enum):
    PROPOSED = "proposed"
    SUPPORTED = "supported"
    CONTESTED = "contested"
    ACCEPTED = "accepted"
    RETIRED = "retired"


class Evidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    channel: EvidenceChannel
    claim_id: str
    evidence_id: str
    proof: ProofReceipt | None = None
    session_id: str | None = None
    source_digest: str
    supports: bool
    tenant_id: str
    weight_ppm: Annotated[int, Field(ge=0)]


class FeedGrade(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_id: str
    grade_ppm: Annotated[int, Field(ge=0)]
    relevant: bool


class FeedItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fleet_topics: list[str]
    text: str


class LifecycleTransition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str
    at_ms: Annotated[int, Field(ge=0)]
    claim_id: str
    from_: ClaimState = Field(..., alias="from")
    tenant_id: str
    to: ClaimState


class MethodClaimsParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: ClaimOp


class ResearchArtifact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_id: str
    claim_ids: list[str]
    code_specs: list[str]
    cohort_id: str
    exploration_edges: list[tuple[str, str]]
    seal: ArtifactSeal | None = None
    tenant_id: str


class Stance(str, Enum):
    SUPPORTS = "supports"
    OPPOSES = "opposes"


ClaimOp = Annotated[
    ClaimOpPropose
    | ClaimOpAdvance
    | ClaimOpRecordEvidence
    | ClaimOpCompileArtifact
    | ClaimOpProvenClaims
    | ClaimOpGet,
    Field(discriminator="op"),
]
