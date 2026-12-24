# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: kg.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import AgentGraphEntryRef
from .shared_work import RequestContext


class AgentLibraryEntryRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_scope: str
    agent_id: str
    definition_digest: str
    entry_revision: Annotated[int, Field(ge=0)]
    policy_digest: str
    purpose_id: str
    source_revision: str
    source_revision_digest: str
    tenant_id: str


class DelegationTargetAgent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entry: AgentLibraryEntryRef
    target: Literal["agent"]


class DelegationTargetGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: AgentGraphEntryRef
    target: Literal["graph"]


DelegationTarget = Annotated[
    DelegationTargetAgent | DelegationTargetGraph,
    Field(discriminator="target"),
]


class KgDelegateDecision(str, Enum):
    ACCEPTED = "accepted"
    REPLAYED = "replayed"


class KgDelegateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_scope: str
    capability_digest: str
    catalog_digest: str
    command_digest: str
    context: RequestContext
    deadline_unix: float | None = None
    delegation_id: str
    idempotency_key: str
    input_ref: str
    kind: str
    max_attempts: Annotated[int, Field(ge=0)]
    max_tenant_in_flight: Annotated[int, Field(ge=0)]
    model_digest: str | None = None
    policy_digest: str
    priority: int
    purpose: str
    run_id: str
    schema_version: KgDelegateSchemaVersion
    target: DelegationTarget
    trace_id: str
    work_item_id: str | None = None


class KgDelegateResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capability_digest: str
    catalog_digest: str
    command_digest: str
    decision: KgDelegateDecision
    delegation_id: str
    idempotency_key: str
    model_digest: str | None = None
    outbox_id: str
    policy_digest: str
    run_id: str
    schema_version: KgDelegateSchemaVersion
    target: DelegationTarget
    trace_id: str
    work_item_id: str


class KgDelegateSchemaVersion(str, Enum):
    V_2 = "2"


class MethodKgDelegate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["KgDelegate"]
    params: MethodKgDelegateParams


class MethodKgDelegateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: KgDelegateRequest
