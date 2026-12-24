# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: classification.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodClassificationClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ClassificationClaim"]
    params: MethodClassificationClaimParams


Marking = str


class ClaimKind(str, Enum):
    DETECTOR = "detector"
    PROPAGATED = "propagated"
    MANUAL = "manual"


class ClassificationClaimState(str, Enum):
    PROPOSED = "proposed"
    PROMOTED = "promoted"
    REJECTED = "rejected"


class ClassificationClaimProvenance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: ClaimKind
    detector_id: str | None = None
    sample_size: Annotated[int, Field(ge=0)] | None = None
    hit_ratio: float | None = None
    scanned_at_ms: Annotated[int, Field(ge=0)] | None = None


class ClassificationClaim(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    asset: str
    categories: list[Marking]
    provenance: ClassificationClaimProvenance
    state: ClassificationClaimState
    evidence: list[str] = Field(default_factory=list)


class ClassificationClaimRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str
    claim: ClassificationClaim
    before_markings: list[Marking] = Field(default_factory=list)
    after_markings: list[Marking] = Field(default_factory=list)
    promoted_by: str | None = None


class ClassificationClaimResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record: ClassificationClaimRecord
    propagated: list[ClassificationClaimRecord] = Field(default_factory=list)


class ClassificationClaimOpPropose(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["propose"]
    claim: ClassificationClaim


class ClassificationClaimOpPromote(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["promote"]
    claim_id: str
    evidence: list[str] = Field(default_factory=list)


class ClassificationClaimOpReject(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["reject"]
    claim_id: str


ClassificationClaimOp = Annotated[
    ClassificationClaimOpPropose
    | ClassificationClaimOpPromote
    | ClassificationClaimOpReject,
    Field(discriminator="op"),
]


class MethodClassificationClaimParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: ClassificationClaimOp
