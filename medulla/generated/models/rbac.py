# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: rbac.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import Grant, Role


class MethodCheckResourceAccess(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CheckResourceAccess"]
    params: MethodCheckResourceAccessParams


class MethodRbacAdmin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RbacAdmin"]
    params: MethodRbacAdminParams


class MethodStoredQueryPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["StoredQueryPut"]
    params: MethodStoredQueryPutParams


class MethodCheckResourceAccessParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    operation: str
    protocol: ResourceProtocol
    resource_ref: str


class MethodRbacAdminParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: RbacAdminOp


class RbacAdminOpGrantResource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    GrantResource: ResourceGrant


class RbacAdminOpRevokeResourceBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    grant_id: str


class RbacAdminOpRevokeResource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    RevokeResource: RbacAdminOpRevokeResourceBody


class RbacAdminOpShareGrant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ShareGrant: ShareGrant


class RbacAdminOpShareRevoke(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ShareRevoke: ShareRevoke


class RbacAdminOpApplyOwnership(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ApplyOwnership: ApplyOwnership


class RbacAdminOpRollbackOwnership(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    RollbackOwnership: RollbackOwnership


class RbacAdminOpAddGrant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    AddGrant: Grant


class RbacAdminOpAddRole(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    AddRole: Role


class RbacAdminOpRemoveGrant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    RemoveGrant: Grant


class RbacAdminOpRemoveRole(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    RemoveRole: str


class ResourceGrantSubjectPrincipal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Principal: str


class ResourceGrantSubjectRole(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Role: str


class ResourceProtocol(str, Enum):
    MCP = "mcp"
    A2A = "a2a"
    KNOWLEDGE = "knowledge"
    SSH = "ssh"
    DATABASE = "database"
    WEB = "web"
    RDP = "rdp"


class ResourceGrant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expires_at_ms: Annotated[int, Field(ge=0)]
    grant_id: str
    granted_at_ms: Annotated[int, Field(ge=0)]
    operation: str
    protocol: ResourceProtocol
    resource_ref: str
    scope_ceiling: list[str]
    subject: ResourceGrantSubject


RbacAdminOp = (
    RbacAdminOpAddRole
    | RbacAdminOpRemoveRole
    | RbacAdminOpAddGrant
    | RbacAdminOpRemoveGrant
    | RbacAdminOpGrantResource
    | RbacAdminOpRevokeResource
    | RbacAdminOpShareGrant
    | RbacAdminOpShareRevoke
    | RbacAdminOpApplyOwnership
    | RbacAdminOpRollbackOwnership
    | Literal["List"]
)


ResourceGrantSubject = ResourceGrantSubjectPrincipal | ResourceGrantSubjectRole


class MethodStoredQueryPutParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    query: StoredQuery


class RefreshPolicyOnChange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["on_change"]


class RefreshPolicyPeriod(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["period"]
    seconds: Annotated[int, Field(ge=0)]


class StoredParamType(str, Enum):
    STRING = "string"
    INT = "int"
    FLOAT = "float"
    BOOL = "bool"


class ShareScope(str, Enum):
    PRIVATE = "private"
    PLACEMENT = "placement"
    TENANT = "tenant"


class ShareGrant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    commons: bool = False
    grantees: Annotated[list[str], Field(max_length=64)]
    node_id: str
    scope: ShareScope


class ShareRevoke(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str


class OwnershipDisposition(str, Enum):
    OWNER = "owner"
    WRITER = "writer"
    READER = "reader"


class GrantPlanEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    disposition: OwnershipDisposition
    full_role_set: list[str]
    principal: str
    schema_version: int


class GraphOwnershipSignals(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    creator: str | None = None
    graph: str
    name_hint: str | None = None
    schema_version: int
    writers: list[GraphOwnershipSignalsWritersItem] = Field(default_factory=list)


class AppliedSummary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str
    applied_at_ms: int
    plan_digest: str
    rolled_back: bool


class GraphOwnershipPlanReply(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    applied: AppliedSummary | None = None
    graph: str
    plan: list[GrantPlanEntry]
    plan_digest: str
    schema_version: int
    signals: GraphOwnershipSignals
    signals_digest: str


class ApplyOwnership(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    plan: list[GrantPlanEntry]
    plan_digest: str
    signals_digest: str


class RollbackOwnership(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    plan_digest: str


GraphOwnershipSignalsWritersItem = Annotated[
    tuple[str, int],
    Field(
        min_length=2,
        max_length=2,
    ),
]


class StoredQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    author: str = Field(default="")
    language: StoredQueryLanguage
    materialize: bool
    name: str
    params: dict[str, StoredParamType]
    refresh: RefreshPolicy
    share: ShareScope = Field(default=ShareScope.PRIVATE)
    text: str
    version: Annotated[int, Field(ge=0)]


class StoredQueryLanguage(str, Enum):
    UQL = "uql"
    SQL = "sql"
    SPARQL = "sparql"


RefreshPolicy = Annotated[
    RefreshPolicyOnChange | RefreshPolicyPeriod,
    Field(discriminator="kind"),
]
