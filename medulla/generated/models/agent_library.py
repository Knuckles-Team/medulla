# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: agent library.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import AgentLibraryLifecycle, AgentLibraryMutationContext
from ..decision import AgentLibraryEntryDraft
from .shared_base_1 import AgentLibraryKind


class AgentLibraryMutationKind(str, Enum):
    PUBLISH = "publish"
    RETIRE = "retire"


class AgentLibraryOpPublish(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operation: Literal["publish"]
    request: AgentLibraryPublishRequest


class AgentLibraryOpRetire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operation: Literal["retire"]
    request: AgentLibraryRetireRequest


class AgentLibraryOpCurrent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    operation: Literal["current"]
    tenant_id: str


class AgentLibraryOpHistory(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    operation: Literal["history"]
    tenant_id: str


class AgentLibraryOpStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operation: Literal["status"]
    request: AgentLibraryStatusRequest


class AgentLibraryOpGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    kind: AgentLibraryKind
    operation: Literal["get"]
    tenant_id: str


class AgentLibraryOpList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    kind: AgentLibraryKind | None = None
    lifecycle: AgentLibraryLifecycle | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    operation: Literal["list"]
    tenant_id: str


AgentLibraryOp = Annotated[
    AgentLibraryOpPublish
    | AgentLibraryOpRetire
    | AgentLibraryOpCurrent
    | AgentLibraryOpHistory
    | AgentLibraryOpStatus
    | AgentLibraryOpList
    | AgentLibraryOpGet,
    Field(discriminator="operation"),
]


class AgentLibraryPublishRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context: AgentLibraryMutationContext
    entry: AgentLibraryEntryDraft


class AgentLibraryRetireRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    context: AgentLibraryMutationContext


class AgentLibraryStatusRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    context: AgentLibraryMutationContext
    kind: AgentLibraryMutationKind


class MethodAgentLibrary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AgentLibrary"]
    params: MethodAgentLibraryParams


class MethodAgentLibraryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: AgentLibraryOp
