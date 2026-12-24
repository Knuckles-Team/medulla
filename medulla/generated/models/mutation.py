# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: mutation.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import OutboxPositionView
from .shared_mutation import MutationOutboxLease


class MethodMutationOutbox(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MutationOutbox"]
    params: MethodMutationOutboxParams


class MethodMutationOutboxParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: MutationOutboxOp


class MutationOutboxOpStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    consumer: str
    op: Literal["status"]
    target: OutboxTarget


class MutationOutboxOpDeadLetters(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after: OutboxPositionView | None = None
    consumer: str
    limit: Annotated[int, Field(ge=0)]
    op: Literal["dead_letters"]
    target: OutboxTarget


class MutationOutboxOpRewind(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    consumer: str
    op: Literal["rewind"]
    target: OutboxTarget
    to: RewindTarget


class MutationOutboxOpPull(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    consumer: str
    limit: Annotated[int, Field(ge=0)]
    op: Literal["pull"]
    target: OutboxTarget
    topics: list[str]


class MutationOutboxOpAck(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    consumer: str
    lease: MutationOutboxLease
    op: Literal["ack"]
    target: OutboxTarget


MutationOutboxOp = Annotated[
    MutationOutboxOpStatus
    | MutationOutboxOpDeadLetters
    | MutationOutboxOpRewind
    | MutationOutboxOpPull
    | MutationOutboxOpAck,
    Field(discriminator="op"),
]


class NativeOutboxScopeTenant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope: Literal["tenant"]


class NativeOutboxScopeSemanticBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_id: str
    scope: Literal["semantic_binding"]


class NativeOutboxScopeSqlResource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    resource: str
    scope: Literal["sql_resource"]


NativeOutboxScope = Annotated[
    NativeOutboxScopeTenant
    | NativeOutboxScopeSemanticBinding
    | NativeOutboxScopeSqlResource,
    Field(discriminator="scope"),
]


class NativeOutboxStore(str, Enum):
    AGENT_LIBRARY = "agent_library"
    SEMANTIC_INDEX = "semantic_index"
    JOBS = "jobs"
    SQL_CATALOG = "sql_catalog"


class OutboxRewindReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    completed: bool
    consumer: str
    deleted_deliveries: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    to: RewindTarget


class OutboxTargetGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    target: Literal["graph"]


class OutboxTargetNativeStore(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope: NativeOutboxScope | None = None
    store: NativeOutboxStore
    target: Literal["native_store"]
    tenant_id: str


OutboxTarget = Annotated[
    OutboxTargetGraph | OutboxTargetNativeStore,
    Field(discriminator="target"),
]


class RewindTargetStart(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    to: Literal["start"]


class RewindTargetAt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    position: OutboxPositionView
    to: Literal["at"]


RewindTarget = Annotated[
    RewindTargetStart | RewindTargetAt,
    Field(discriminator="to"),
]
