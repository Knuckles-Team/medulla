# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: rule.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated

from pydantic import BaseModel, ConfigDict, Field


class RuleFact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    args: list[str]
    confidence: float
    derived: bool
    predicate: str
    proof: RuleProofNode | None = None


class RuleProofNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    args: list[str]
    confidence: float
    predicate: str
    premises: list[RuleProofNode]
    rule: str
    truncated: bool


class RuleReasonResponse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bound_code: str | None = None
    complete: bool
    conflicts: list[str]
    consistent: bool
    facts: list[RuleFact]
    registered_rules: list[str]
    rules_fired: Annotated[int, Field(ge=0)]
    same_as: list[RuleReasonResponseSameAsItem]
    steps: Annotated[int, Field(ge=0)]


RuleReasonResponseSameAsItem = Annotated[
    tuple[str, str],
    Field(
        min_length=2,
        max_length=2,
    ),
]


class FactStatus(str, Enum):
    ASSERTED = "asserted"
    ENTAILED = "entailed"
    SAME_AS_LINK = "same_as_link"


class FactSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_id: str
    derived: bool
    document_id: str
    excerpt: str
    model_id: str
    provenance_key: str
    slice_digest: str
    span: str


class LinkEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approval: str
    decision_ref: str
    features: list[str]
    generators: list[str]
    probability: float


class FactExplanation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    confidence: float
    link: LinkEvidence | None = None
    proof: RuleProofNode | None = None
    sources: list[FactSource]
    status: FactStatus
