# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: agent graph.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import AgentLibraryMutationContext
from ..decision_commit import AgentGraphPublishRequest


class AgentGraphMutationKind(str, Enum):
    PUBLISH = "publish"
    RETIRE = "retire"


class AgentGraphOpPublish(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["publish"]
    request: AgentGraphPublishRequest


class AgentGraphOpRetire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["retire"]
    request: AgentGraphRetireRequest


class AgentGraphOpCurrent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph_id: str
    op: Literal["current"]
    tenant_id: str


class AgentGraphOpHistory(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph_id: str
    op: Literal["history"]
    tenant_id: str


class AgentGraphOpStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["status"]
    request: AgentGraphStatusRequest


AgentGraphOp = Annotated[
    AgentGraphOpPublish
    | AgentGraphOpRetire
    | AgentGraphOpCurrent
    | AgentGraphOpHistory
    | AgentGraphOpStatus,
    Field(discriminator="op"),
]


class AgentGraphRetireRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context: AgentLibraryMutationContext
    graph_id: str


class AgentGraphStatusRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context: AgentLibraryMutationContext
    graph_id: str
    kind: AgentGraphMutationKind


class MethodAgentGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AgentGraph"]
    params: MethodAgentGraphParams


class MethodAgentGraphParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: AgentGraphOp
