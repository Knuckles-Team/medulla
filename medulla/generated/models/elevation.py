# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: elevation.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class ElevationAction(str, Enum):
    READ = "read"
    WRITE = "write"


class ElevationActor(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    delegation: ElevationDelegation
    parties: list[str]
    standing: ElevationStanding


class ElevationApproval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    elevation_id: str
    request_digest: str


class ElevationDelegation(str, Enum):
    DIRECT = "direct"
    DELEGATED = "delegated"


class ElevationLease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approved_at_ms: Annotated[int, Field(ge=0)] | None = None
    approver_parties: list[str]
    elevation_id: str
    ended_at_ms: Annotated[int, Field(ge=0)] | None = None
    grantee: str
    hard_expires_at_ms: Annotated[int, Field(ge=0)] | None = None
    justification: str
    kind: str
    request_digest: str
    requested_at_ms: Annotated[int, Field(ge=0)]
    requester_parties: list[str]
    revision: Annotated[int, Field(ge=0)]
    scopes: list[ElevationScope]
    span_ms: Annotated[int, Field(ge=0)]
    status: ElevationStatus


class ElevationRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    elevation_id: str
    justification: str
    scopes: list[ElevationScope]
    span_ms: Annotated[int, Field(ge=0)]


class ElevationRevoke(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    elevation_id: str


class ElevationScope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: ElevationAction
    graph: str


class ElevationStanding(str, Enum):
    REQUESTER = "requester"
    APPROVER = "approver"


class MethodRbacElevation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RbacElevation"]
    params: MethodRbacElevationParams


class MethodRbacElevationParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: ElevationActor | None = None
    op: RbacElevationOp


class RbacElevationOpRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["request"]
    request: ElevationRequest


class RbacElevationOpApprove(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["approve"]
    request: ElevationApproval


class RbacElevationOpRevoke(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["revoke"]
    request: ElevationRevoke


class RbacElevationOpList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["list"]


RbacElevationOp = Annotated[
    RbacElevationOpRequest
    | RbacElevationOpApprove
    | RbacElevationOpRevoke
    | RbacElevationOpList,
    Field(discriminator="op"),
]


ElevationStatus = (
    str
    | Literal["requested"]
    | Literal["active"]
    | Literal["revoked"]
    | Literal["expired"]
)
