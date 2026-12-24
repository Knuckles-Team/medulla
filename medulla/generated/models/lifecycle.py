# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: lifecycle.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import DecisionPolicyRef


class MethodLifecycleTrace(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["LifecycleTrace"]
    params: MethodLifecycleTraceParams


class LifecycleKind(str, Enum):
    REQUIREMENT = "requirement"
    CODE_SYMBOL = "code_symbol"
    TEST_CASE = "test_case"
    CHANGESET = "changeset"
    GATE_VERDICT = "gate_verdict"
    RUN_TRACE = "run_trace"
    RELEASE = "release"
    DEPLOYMENT = "deployment"
    DEFECT = "defect"
    INCIDENT = "incident"


class LifecycleEdgeKind(str, Enum):
    CHANGES = "changes"
    CITES_REQUIREMENT = "citesRequirement"
    IMPLEMENTS = "implements"
    VERIFIED_BY = "verifiedBy"
    EXERCISES = "exercises"
    JUDGES = "judges"
    PRODUCED_BY = "producedBy"
    AFFECTS = "affects"
    INTRODUCED_BY = "introducedBy"
    FIXED_BY = "fixedBy"
    CONTAINS = "contains"
    DEPLOYS = "deploys"
    OBSERVED_IN = "observedIn"
    RAISES = "raises"


class LifecycleTraceRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    anchor: str
    depth: Annotated[int, Field(ge=0, le=255)]
    kinds: list[LifecycleKind] = []
    policy: DecisionPolicyRef | None = None


class TraceRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    kind: LifecycleKind


class TraceEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_: str = Field(..., alias="from")
    kind: LifecycleEdgeKind
    rule: str
    rule_version: Annotated[int, Field(ge=0)]
    to: str


class LifecycleTraceAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges: list[TraceEdge]
    policy_digest: str = ""
    records: list[TraceRecord]
    truncated: bool


class MethodLifecycleTraceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: LifecycleTraceRequest
