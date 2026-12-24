# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: dashboard.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodDashboardAsset(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DashboardAsset"]
    params: MethodDashboardAssetParams


class DashboardRole(str, Enum):
    VIEW = "view"
    EDIT = "edit"


class DashboardGrant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    principal_or_group: str
    role: DashboardRole


class DashboardPanel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    source: str
    query: str
    terms: list[str] = Field(default_factory=list)
    concepts: list[str] = Field(default_factory=list)


class DashboardBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    panels: list[DashboardPanel]
    layout: Any = None
    parameters: Any = None


class DashboardReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    revision: Annotated[int, Field(ge=0)]
    owner: str
    grants: list[DashboardGrant]
    body: DashboardBody | None = None
    removed_at_ms: Annotated[int, Field(ge=0)] | None = None
    usage_count: Annotated[int, Field(ge=0)]
    last_viewed_ms: Annotated[int, Field(ge=0)] | None = None


class DashboardAssetOpSave(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["save"]
    id: str
    body: DashboardBody
    revision: Annotated[int, Field(ge=0)]


class DashboardAssetOpShare(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["share"]
    id: str
    grants: list[DashboardGrant]


class DashboardAssetOpGrant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["grant"]
    id: str
    grant: DashboardGrant


class DashboardAssetOpRevoke(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["revoke"]
    id: str
    principal_or_group: str


class DashboardAssetOpDelete(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["delete"]
    id: str
    expected_revision: Annotated[int, Field(ge=0)] | None = None


class DashboardAssetOpRestore(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["restore"]
    id: str


class DashboardAssetOpGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["get"]
    id: str


DashboardAssetOp = Annotated[
    DashboardAssetOpSave
    | DashboardAssetOpShare
    | DashboardAssetOpGrant
    | DashboardAssetOpRevoke
    | DashboardAssetOpDelete
    | DashboardAssetOpRestore
    | DashboardAssetOpGet,
    Field(discriminator="op"),
]


class MethodDashboardAssetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: DashboardAssetOp
