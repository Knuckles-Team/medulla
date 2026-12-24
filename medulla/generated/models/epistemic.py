# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: epistemic.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class AuthorityPolicyWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attack_multiplier: float
    prior_strength: float
    source_reliability: float


class DisclosureLevelWire(str, Enum):
    FULL = "Full"
    SKELETON = "Skeleton"
    EXISTENCEONLY = "ExistenceOnly"


class EpistemicStatusResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    status: EpistemicStatusWire


class EpistemicStatusWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attacking: list[str]
    authority: AuthorityPolicyWire
    believed: bool
    claim: str
    confidence: float
    contradicting: list[str]
    evidence: list[str]
    proof: JustificationNodeWire
    tx_time: EpistemicStatusWireTxTime | None = None
    uncertainty: float
    valid_time: EpistemicStatusWireValidTime | None = None
    what_would_invalidate: MinimalFlipSetWire | None = None
    why_not: WhyNotWire | None = None


class ExistenceSignalWire(str, Enum):
    SUPPORTED = "Supported"
    CONTRADICTED = "Contradicted"
    UNCERTAIN = "Uncertain"


class ExplainBeliefRedactedResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    existence: ExistenceSignalWire
    level: DisclosureLevelWire
    root: RedactedJustificationNodeWire | None = None


class ExplainBeliefResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    root: JustificationNodeWire


class JustificationNodeWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim: str
    confidence: float
    premises: list[JustificationNodeWire]
    rule: str


class MethodExplainBelief(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ExplainBelief"]
    params: MethodExplainBeliefParams


class MethodExplainBeliefParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    disclosure_level: DisclosureLevelWire | None = None
    node_id: str


class MinimalFlipSetWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    believed_after: bool
    believed_now: bool
    claim: str
    evidence_ids: list[str]


class RedactedJustificationNodeWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim: str | None = None
    confidence: float
    premises: list[RedactedJustificationNodeWire]
    redaction_label: str | None = None
    rule: str


class WhyNotWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blockers: list[str]
    claim: str
    competing: list[str]
    confidence: float
    reason: str


EpistemicStatusWireTxTimeItem0 = Annotated[int, Field(ge=0)] | None


EpistemicStatusWireTxTimeItem1 = Annotated[int, Field(ge=0)] | None


EpistemicStatusWireTxTime = Annotated[
    tuple[EpistemicStatusWireTxTimeItem0, EpistemicStatusWireTxTimeItem1],
    Field(
        min_length=2,
        max_length=2,
    ),
]


EpistemicStatusWireValidTimeItem0 = Annotated[int, Field(ge=0)] | None


EpistemicStatusWireValidTimeItem1 = Annotated[int, Field(ge=0)] | None


EpistemicStatusWireValidTime = Annotated[
    tuple[EpistemicStatusWireValidTimeItem0, EpistemicStatusWireValidTimeItem1],
    Field(
        min_length=2,
        max_length=2,
    ),
]


ExplainBeliefResponse = ExplainBeliefRedactedResult | ExplainBeliefResult
