# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: governed.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import AfterValidator, BaseModel, ConfigDict, Field

from .shared_base_1 import _eg_unique_items


class GovernedActor(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    delegated: bool
    parties: list[str]
    scopes: Annotated[list[str], AfterValidator(_eg_unique_items)]
    tenant: str


class GovernedApproval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    change_id: str
    digest: str


class GovernedChangeOpPropose(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["propose"]
    request: GovernedProposal


class GovernedChangeOpApprove(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["approve"]
    request: GovernedApproval


class GovernedChangeOpRevoke(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    change_id: str
    op: Literal["revoke"]


class GovernedChangeOpGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    change_id: str
    op: Literal["get"]


class GovernedChangeOpList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["list"]


GovernedChangeOp = Annotated[
    GovernedChangeOpPropose
    | GovernedChangeOpApprove
    | GovernedChangeOpRevoke
    | GovernedChangeOpGet
    | GovernedChangeOpList,
    Field(discriminator="op"),
]


class GovernedProposal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    change_id: str
    digest: str
    justification: str
    kind: str
    proposal_ttl_ms: Annotated[int, Field(ge=0)]
    target: str
    window_ms: Annotated[int, Field(ge=0)]


class MethodGovernedChange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GovernedChange"]
    params: MethodGovernedChangeParams


class MethodGovernedChangeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: GovernedActor | None = None
    op: GovernedChangeOp
