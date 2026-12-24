# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: skill.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodSkillTelemetry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SkillTelemetry"]
    params: MethodSkillTelemetryParams


class TelemetryWindow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end_ms: Annotated[int, Field(ge=0)]
    start_ms: Annotated[int, Field(ge=0)]


class EvalOutcome(str, Enum):
    PASSED = "pass"
    FAILED = "fail"
    UNSCORED = "unscored"


class SkillTelemetryOpIngest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    events: list[dict[str, Any]]
    graph: str
    op: Literal["ingest"]


class SkillTelemetryOpMeasures(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    op: Literal["measures"]
    skill_ref: str
    window: TelemetryWindow


class SkillTelemetryOpRank(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    limit: Annotated[int, Field(ge=0)] | None = None
    op: Literal["rank"]
    skill_refs: list[str] = []
    window: TelemetryWindow


class SkillTelemetryOpPeers(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    op: Literal["peers"]
    window: TelemetryWindow


class SkillTelemetryOpTracesByEval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    graph: str
    limit: Annotated[int, Field(ge=0)] | None = None
    op: Literal["traces_by_eval"]
    outcome: EvalOutcome
    skill_ref: str


SkillTelemetryOp = Annotated[
    SkillTelemetryOpIngest
    | SkillTelemetryOpMeasures
    | SkillTelemetryOpRank
    | SkillTelemetryOpPeers
    | SkillTelemetryOpTracesByEval,
    Field(discriminator="op"),
]


class MethodSkillTelemetryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: SkillTelemetryOp
