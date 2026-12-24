# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: security calls.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import ObserverKind


class AccessCheck(str, Enum):
    READ = "read"
    WRITE = "write"


class AccessDecision(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    access: AccessCheck
    agent_id: str
    allowed: bool
    graph: str


class AgentIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    role: AgentRole
    roles: list[str]
    teams: list[str]


class AgentRoleManager(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Manager: AgentRoleManagerBody


class AgentRoleManagerBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    subordinates: list[str]


class AuditAppendReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entry_sha256: str
    graph: str
    outcome_seq: Annotated[int, Field(ge=0)] | None = None
    replayed: bool
    reservation_seq: Annotated[int, Field(ge=0)]
    seq: Annotated[int, Field(ge=0)]


class AuditEventProof(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    chain_entries: Annotated[int, Field(ge=0)]
    chain_verified: bool
    entry_sha256: str
    event_line: str
    graph: str
    previous_sha256: str
    seq: Annotated[int, Field(ge=0)]


class AuditChain(str, Enum):
    graph = "graph"
    read = "read"


class ObserverEvent(BaseModel):
    model_config = ConfigDict(
        extra="forbid", frozen=True, defer_build=True, populate_by_name=True
    )

    at_ms: Annotated[int, Field(ge=0)]
    attrs: dict[str, str]
    kind: ObserverKind
    refusal: str | None
    seq: Annotated[int, Field(ge=0)]
    # MEDULLA-CONTRACT-R063: the Rust field is `outcome`; the wire key stays `state`.
    outcome: str | None = Field(alias="state")
    subject: str | None


class ObserverPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    events: list[ObserverEvent]
    next_after_seq: Annotated[int, Field(ge=0)] | None = None


class ObserverAppended(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    seq: Annotated[int, Field(ge=0)]


class AuditReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    detail: str
    entries: Annotated[int, Field(ge=0)]
    first_broken_seq: Annotated[int, Field(ge=0)] | None = None
    graph: str
    ok: bool
    read_entries: Annotated[int, Field(ge=0)] = 0


class GovernedChange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approved_until_ms: Annotated[int, Field(ge=0)] | None = None
    approver: str | None = None
    change_id: str
    digest: str
    ended_at_ms: Annotated[int, Field(ge=0)] | None = None
    justification: str
    kind: str
    proposal_expires_at_ms: Annotated[int, Field(ge=0)]
    proposed_at_ms: Annotated[int, Field(ge=0)]
    proposer: str
    proposer_parties: list[str]
    proposer_tenant: str
    status: GovernedStatus
    target: str
    window_ms: Annotated[int, Field(ge=0)]


class GovernedStatus(str, Enum):
    PROPOSED = "proposed"
    APPROVED = "approved"
    CONSUMED = "consumed"
    REVOKED = "revoked"
    EXPIRED = "expired"


class ProfileKind(str, Enum):
    STACKS = "stacks"
    TASK_DUMP = "task_dump"


class IntrospectSection(str, Enum):
    REQUESTS = "requests"
    TASKS = "tasks"
    RUNTIME = "runtime"
    LOCKS = "locks"
    READINESS = "readiness"
    STARTUP = "startup"
    BUILD = "build"
    EVENTS = "events"
    INDEXES = "indexes"
    KNOBS = "knobs"


class LedgerReadResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: list[str]
    populated: bool
    watermark: Annotated[int, Field(ge=0)]


class MerkleInclusionReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    anchor_seq: Annotated[int, Field(ge=0)]
    anchored_root_sha256: str
    computed_root_sha256: str
    detail: str
    graph: str
    included: bool
    node_id: str
    proof: list[MerkleProofStep]
    verified: bool
    window_size: Annotated[int, Field(ge=0)]


class MerkleProofStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    sibling_sha256: str
    side: MerkleSide


class MerkleSide(str, Enum):
    LEFT = "Left"
    RIGHT = "Right"


class MethodAuditAppend(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AuditAppend"]
    params: MethodAuditAppendParams


class MethodAuditList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AuditList"]
    params: MethodAuditListParams


class MethodObserverAppend(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ObserverAppend"]
    params: MethodObserverAppendParams


class MethodObserverList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ObserverList"]
    params: MethodObserverListParams


class MethodAuditReadEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AuditReadEvent"]
    params: MethodAuditReadEventParams


class MethodAuditProveInclusion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AuditProveInclusion"]
    params: MethodAuditProveInclusionParams


class MethodRegisterIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RegisterIdentity"]
    params: MethodRegisterIdentityParams


class MethodGetIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetIdentity"]
    params: MethodGetIdentityParams


class MethodCheckAccess(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CheckAccess"]
    params: MethodCheckAccessParams


class MethodGetDelegationRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GetDelegationRecord"]
    params: MethodGetDelegationRecordParams


class MethodGraphOwnershipPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GraphOwnershipPlan"]
    params: MethodGraphOwnershipPlanParams


class MethodDescribeContractParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    limit: int | None = Field(default=None, ge=0, le=65535)


class MethodDescribeContract(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DescribeContract"]
    params: MethodDescribeContractParams = Field(
        default_factory=MethodDescribeContractParams
    )


class MethodIntrospectParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    section: IntrospectSection
    limit: int | None = Field(default=None, ge=0, le=65535)
    cursor: str | None = None


class MethodIntrospect(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Introspect"]
    params: MethodIntrospectParams


class MethodProfileParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: ProfileKind
    seconds: int = Field(default=0, ge=0, le=65535)


class MethodProfile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Profile"]
    params: MethodProfileParams


class AuditStatus(str, Enum):
    RESERVED = "reserved"
    OK = "ok"
    ERROR = "error"
    DENIED = "denied"


class MethodAuditAppendParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    audit_class: str | None = None
    evidence: dict[str, str] = Field(default_factory=dict)
    op: str
    params_sha256: str
    policy_iri: str | None = None
    request_id: str
    status: AuditStatus
    subject_iri: str | None = None
    surface: str


class MethodAuditProveInclusionParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    anchor_seq: Annotated[int, Field(ge=0)] | None = None
    node_id: str


class MethodAuditListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after_seq: Annotated[int, Field(ge=0)] | None = None
    chain: AuditChain
    limit: Annotated[int, Field(ge=0)] | None = None
    op: str | None = None
    request_id: str | None = None


class AuditListRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entry_sha256: str
    event_line: str
    seq: Annotated[int, Field(ge=0)]


class AuditListPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    next_after_seq: Annotated[int, Field(ge=0)] | None = None
    records: list[AuditListRecord]


class MethodObserverAppendParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    attrs: dict[str, str] = Field(default_factory=dict)
    kind: ObserverKind
    refusal: str | None = None
    state: str | None = None
    subject: str | None = None


class MethodObserverListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after_seq: Annotated[int, Field(ge=0)] | None = None
    kinds: list[ObserverKind] | None = None
    limit: Annotated[int, Field(ge=0)] | None = None


class MethodAuditReadEventParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    chain: AuditChain
    seq: Annotated[int, Field(ge=0)]


class MethodCheckAccessParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    access: AccessCheck
    agent_id: str


class MethodGetIdentityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str


class MethodRegisterIdentityParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    role: AgentRole
    roles: list[str]
    signature: str
    teams: list[str]


class ResourceAccessDecision(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    allow: bool
    expires_at_ms: Annotated[int, Field(ge=0)] | None = None
    grant_id: str | None = None
    reason_code: str | None = None
    revocation_revision: Annotated[int, Field(ge=0)]
    scope_ceiling: list[str]


AgentRole = Literal["System"] | AgentRoleManager | Literal["Agent"]


GetIdentityResult = AgentIdentity | None


class MethodGetDelegationRecordParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    work_item_id: str


class MethodGraphOwnershipPlanParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
