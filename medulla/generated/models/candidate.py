# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: candidate.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import (
    ComponentDependency,
    DecisionPolicyRef,
    EvidenceStreamRef,
    LibraryCandidateScope,
)
from .shared_bounded import (
    BoundedVec_DeclaredOption_64,
    BoundedVec_TypedParam_64,
    DeclaredOption,
    StatisticalQuestion,
)
from .shared_op import Plan


class CandidateSourceAgentLibrary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope: LibraryCandidateScope
    source: Literal["agent_library"]


class CandidateSourceGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    plan: Plan
    source: Literal["graph"]


class CandidateSourceDeclared(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    options: BoundedVec_DeclaredOption_64
    source: Literal["declared"]


class CandidateSourceRankCatalog(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    options: list[DeclaredOption]
    source: Literal["rank_catalog"]


CandidateSource = Annotated[
    CandidateSourceAgentLibrary
    | CandidateSourceGraph
    | CandidateSourceDeclared
    | CandidateSourceRankCatalog,
    Field(discriminator="source"),
]


class DecideRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    belief_as_of: BoundedVec_uint64_8 | None = None
    candidates: CandidateSource
    feature_schema: ComponentDependency
    head: ComponentDependency | None = None
    max_records: Annotated[int, Field(ge=0, le=65535)] | None = None
    params: BoundedVec_TypedParam_64 = Field(default_factory=list)
    policy: DecisionPolicyRef
    question: StatisticalQuestion
    tenant_id: str
    evidence_streams: Annotated[list[EvidenceStreamRef], Field(max_length=16)] = Field(
        default_factory=list
    )


class MethodDecide(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Decide"]
    params: MethodDecideParams


class MethodDecideParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: DecideRequest


BoundedVec_uint64_8 = Annotated[list[Annotated[int, Field(ge=0)]], Field(max_length=8)]
