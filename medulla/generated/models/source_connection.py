# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: source connection.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodSourceConnectionControl(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SourceConnectionControl"]
    params: MethodSourceConnectionControlParams


class ConnectionState(str, Enum):
    ACTIVE = "active"
    PAUSED = "paused"


class SourceConnectionInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connection_id: str
    credential_ref: str
    label: str
    provider: str
    settings: dict[str, Any] = Field(default_factory=dict)
    state: ConnectionState | None = None


class SourceConnection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connection_id: str
    credential_ref: str
    label: str
    provider: str
    settings: dict[str, Any]
    state: ConnectionState
    tenant_id: str


class SourceConnectionPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connections: list[SourceConnection]
    next_cursor: str | None = None


class SourceConnectionOpPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connection: SourceConnectionInput
    operation: Literal["put"]


class SourceConnectionOpDelete(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connection_id: str
    operation: Literal["delete"]


SourceConnectionOp = Annotated[
    SourceConnectionOpPut | SourceConnectionOpDelete,
    Field(discriminator="operation"),
]


class MethodSourceConnectionControlParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: SourceConnectionOp
