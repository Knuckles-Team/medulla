# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: competency.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodCompetencyCheck(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CompetencyCheck"]
    params: MethodCompetencyCheckParams


class CqExpectNonEmpty(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expect: Literal["non_empty"]


class CqExpectAtLeast(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expect: Literal["at_least"]
    rows: Annotated[int, Field(ge=0)]


class CqExpectContains(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bindings: list[dict[str, str]]
    expect: Literal["contains"]


CqExpect = Annotated[
    CqExpectNonEmpty | CqExpectAtLeast | CqExpectContains,
    Field(discriminator="expect"),
]


class CompetencyQuestion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expect: CqExpect
    id: str
    sparql: str
    text: str


class CompetencyCheckRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    proposal_id: str
    questions: list[CompetencyQuestion]
    sample_id: str


class MethodCompetencyCheckParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CompetencyCheckRequest
