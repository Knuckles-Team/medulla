# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: shared work.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_2 import NativeControlSchemaVersion


class ChildInputState(str, Enum):
    QUEUED = "queued"
    APPLIED = "applied"


class ChildInputAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    child_run_id: str
    content_digest: str
    expected_revision: Annotated[int, Field(ge=0)]
    idempotency_key: str
    state: ChildInputState


class ConversationTurnAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_id: str
    expected_revision: Annotated[int, Field(ge=0)]
    predecessor_run_id: str | None = None
    schema_version: NativeControlSchemaVersion


class EffectPhase(str, Enum):
    UNSTARTED = "unstarted"
    STARTED = "started"
    RESOLVED = "resolved"


class RequestContext(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    audience: str
    authentication_method: RequestContextAuthenticationMethod
    expires_at_ms: Annotated[int, Field(ge=0)]
    graph: str
    issued_at_ms: Annotated[int, Field(ge=0)]
    placement_epoch: Annotated[int, Field(ge=0)] | None = None
    policy_version: str
    request_id: str
    schema_version: RequestContextSchemaVersion
    scopes: list[str]
    subject_id: str
    tenant_id: str
    trace_id: str


class RequestContextAuthenticationMethod(str, Enum):
    WORKLOAD_IDENTITY = "workload_identity"
    OIDC = "oidc"
    MUTUAL_TLS = "mutual_tls"
    LOCAL_PROCESS = "local_process"
    NONE = "none"


class RequestContextSchemaVersion(str, Enum):
    V_2 = "2"


class SubmitWorkItemRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    catalog_digest: str
    child_input: ChildInputAdmission | None = None
    command_digest: str
    context: RequestContext
    conversation: ConversationTurnAdmission | None = None
    deadline_unix: float | None = None
    depends_on: list[str]
    idempotency_key: str
    input_ref: str
    kind: str
    max_attempts: Annotated[int, Field(ge=0)]
    max_tenant_in_flight: Annotated[int, Field(ge=0)]
    metadata: dict[str, Any]
    model_digest: str
    policy_digest: str
    priority: int
    provenance_refs: list[str]
    run_id: str | None = None
    schema_version: NativeControlSchemaVersion
    submitter: WorkItemActor | None = None
    work_item_id: str | None = None
    workflow: WorkflowIdentity | None = None


class WorkItemActor(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    any_item: bool = False
    principal: str
    tenant: str


class WorkItemSubmitter(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    principal: str
    tenant: str


class WorkItemView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    effect_phase: EffectPhase = EffectPhase.UNSTARTED
    effect_receipt: Annotated[str, Field(pattern=r"^sha256:[0-9a-f]{64}$")] | None = (
        None
    )
    input_ref: str
    kind: str
    lease_expires_at_ms: Annotated[int, Field(ge=0)] | None = None
    metadata: dict[str, Any]
    status: WorkItemStatus
    submitter: WorkItemSubmitter | None = None
    updated_at_ms: Annotated[int, Field(ge=0)]
    version: Annotated[int, Field(ge=0)]
    work_item_id: str
    workflow: WorkflowIdentity | None = None


WorkItemStatus = (
    str
    | Literal["submitted"]
    | Literal["ready"]
    | Literal["leased"]
    | Literal["running"]
    | Literal["dead_letter"]
    | Literal["succeeded"]
    | Literal["failed"]
    | Literal["cancelled"]
)


class WorkflowIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content_digest: str
    version: str
    workflow_id: str
