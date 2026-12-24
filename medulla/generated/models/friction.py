# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: friction.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import FrictionState


class MethodFrictionReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FrictionReport"]
    params: MethodFrictionReportParams


class FrictionReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_ms: Annotated[int, Field(ge=0)]
    expected: str
    happened: str
    proposed_fix: str | None = None
    report_id: str
    reported_by: str
    run_id: str
    skill_ref: str
    skill_version: str
    tenant_id: str
    tried: str


class FrictionTransition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_ref: str | None = None
    group_ref: str
    to: FrictionState


class FrictionOpReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    op: Literal["report"]
    report: FrictionReport


class FrictionOpTransition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_ms: Annotated[int, Field(ge=0)]
    graph: str
    op: Literal["transition"]
    transition: FrictionTransition


class FrictionOpGroup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    limit: Annotated[int, Field(ge=0)] | None = None
    op: Literal["group"]
    skill_ref: str | None = None


class FrictionOpGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    group_ref: str
    op: Literal["get"]


FrictionOp = Annotated[
    FrictionOpReport | FrictionOpTransition | FrictionOpGroup | FrictionOpGet,
    Field(discriminator="op"),
]


class MethodFrictionReportParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: FrictionOp
