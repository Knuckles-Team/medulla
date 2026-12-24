# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: knowledge flag.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import FlagKind, FlagState, KnowledgeKind


class MethodKnowledgeFlag(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["KnowledgeFlag"]
    params: MethodKnowledgeFlagParams


class FlagResolution(str, Enum):
    ADOPT = "adopt"
    DISMISS = "dismiss"


class KnowledgeFlagOpRaise(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_ms: Annotated[int, Field(ge=0)]
    flag_kind: FlagKind
    graph: str
    knowledge_kind: KnowledgeKind
    op: Literal["raise"]
    run_id: str
    suggested_correction: str | None = None
    target_ref: str
    trace_node_id: str | None = None
    what_observed: str


class KnowledgeFlagOpResolve(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    correction_id: str | None = None
    fixed_by: str | None = None
    flag_id: str
    graph: str
    op: Literal["resolve"]
    resolution: FlagResolution


class KnowledgeFlagOpGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    flag_id: str
    graph: str
    op: Literal["get"]


class KnowledgeFlagOpList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    limit: Annotated[int, Field(ge=0)] | None = None
    op: Literal["list"]
    state: FlagState | None = None


KnowledgeFlagOp = Annotated[
    KnowledgeFlagOpRaise
    | KnowledgeFlagOpResolve
    | KnowledgeFlagOpGet
    | KnowledgeFlagOpList,
    Field(discriminator="op"),
]


class MethodKnowledgeFlagParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: KnowledgeFlagOp
