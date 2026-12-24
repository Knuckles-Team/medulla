# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: stewardship.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodStewardship(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Stewardship"]
    params: MethodStewardshipParams


class MethodCatalogRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CatalogRead"]
    params: MethodCatalogReadParams


class StewardRole(str, Enum):
    OWNER = "owner"
    STEWARD = "steward"
    CUSTODIAN = "custodian"


class StewardshipScopeDomain(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["domain"]
    id: str


class StewardshipScopeConceptScheme(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["concept_scheme"]
    id: str


class StewardshipScopeAsset(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["asset"]
    id: str


StewardshipScope = Annotated[
    StewardshipScopeDomain | StewardshipScopeConceptScheme | StewardshipScopeAsset,
    Field(discriminator="kind"),
]


class StewardshipAssignment(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope: StewardshipScope
    role: StewardRole
    principal: str


class StewardshipTarget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    asset: str | None = None
    concept_scheme: str | None = None
    domain: str | None = None


class StewardshipOpAssign(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["assign"]
    assignment: StewardshipAssignment


class StewardshipOpRevoke(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["revoke"]
    assignment: StewardshipAssignment


class StewardshipOpOpenChangeRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["open_change_request"]
    target: str
    proposed_digest: str
    scopes: StewardshipTarget


class StewardshipOpReview(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["review"]
    request_id: str
    approve: bool


class StewardshipOpApply(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["apply"]
    request_id: str


class StewardshipOpCertify(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["certify"]
    asset: str
    level: str


class StewardshipOpMarkCritical(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["mark_critical"]
    element: str


class StewardshipOpSetTrustFlag(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["set_trust_flag"]
    asset: str
    flag: str
    reason: str


StewardshipOp = Annotated[
    StewardshipOpAssign
    | StewardshipOpRevoke
    | StewardshipOpOpenChangeRequest
    | StewardshipOpReview
    | StewardshipOpApply
    | StewardshipOpCertify
    | StewardshipOpMarkCritical
    | StewardshipOpSetTrustFlag,
    Field(discriminator="op"),
]


class CatalogReadOpBrowse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["browse"]
    kind: str | None = None
    owner: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    cursor: str | None = None


class CatalogReadOpSearch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["search"]
    text: str
    kinds: list[str] = Field(default_factory=list)
    limit: Annotated[int, Field(ge=0)] | None = None
    cursor: str | None = None


class CatalogReadOpDetail(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["detail"]
    asset_id: str


class CatalogReadOpGovernance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["governance"]
    target: StewardshipTarget


class CatalogReadOpProposals(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["proposals"]
    state: str | None = None
    target: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    cursor: str | None = None


CatalogReadOp = Annotated[
    CatalogReadOpBrowse
    | CatalogReadOpSearch
    | CatalogReadOpDetail
    | CatalogReadOpGovernance
    | CatalogReadOpProposals,
    Field(discriminator="op"),
]


class MethodStewardshipParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: StewardshipOp


class MethodCatalogReadParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: CatalogReadOp
