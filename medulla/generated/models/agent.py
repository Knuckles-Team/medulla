# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: agent.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import (
    AgentComponentKind,
    AgentLibraryLifecycle,
    AgentLibraryMutationContext,
    ComponentDependency,
)
from ..decision import AgentLibraryEntryDraft


class AgentTemplateCommittedResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str
    committed_version: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    template: AgentTemplateEntry


class AgentTemplateDraft(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_scope: str
    base: AgentLibraryEntryDraft
    params: list[TemplateParam]
    policy_digest: str
    purpose_id: str
    template_id: str
    tenant_id: str
    version: str


class AgentTemplateEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_scope: str
    base: AgentLibraryEntryDraft
    created_at_ms: Annotated[int, Field(ge=0)]
    definition_digest: str
    entry_revision: Annotated[int, Field(ge=0)]
    lifecycle: AgentLibraryLifecycle
    params: list[TemplateParam]
    policy_digest: str
    purpose_id: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    template_id: str
    tenant_id: str
    updated_at_ms: Annotated[int, Field(ge=0)]
    version: str


class AgentTemplateInstantiateRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    bindings: dict[str, ComponentDependency] | None = None
    entry_revision: Annotated[int, Field(ge=0)] | None = None
    template_id: str
    tenant_id: str


class AgentTemplateListRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    tenant_id: str


class AgentTemplateListPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    next_cursor: str | None = None
    templates: list[AgentTemplateEntry]


class AgentTemplateMutationKind(str, Enum):
    PUBLISH = "publish"
    RETIRE = "retire"


class AgentTemplateOpPublish(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["publish"]
    request: AgentTemplatePublishRequest


class AgentTemplateOpRetire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["retire"]
    request: AgentTemplateRetireRequest


class AgentTemplateOpCurrent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["current"]
    template_id: str
    tenant_id: str


class AgentTemplateOpHistory(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["history"]
    template_id: str
    tenant_id: str


class AgentTemplateOpStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["status"]
    request: AgentTemplateStatusRequest


class AgentTemplateOpInstantiate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["instantiate"]
    request: AgentTemplateInstantiateRequest


class AgentTemplateOpList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["list"]
    request: AgentTemplateListRequest


AgentTemplateOp = Annotated[
    AgentTemplateOpPublish
    | AgentTemplateOpRetire
    | AgentTemplateOpCurrent
    | AgentTemplateOpHistory
    | AgentTemplateOpStatus
    | AgentTemplateOpInstantiate
    | AgentTemplateOpList,
    Field(discriminator="op"),
]


class AgentTemplatePublishRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context: AgentLibraryMutationContext
    template: AgentTemplateDraft


class AgentTemplateRetireRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context: AgentLibraryMutationContext
    template_id: str


class AgentTemplateStatusRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context: AgentLibraryMutationContext
    kind: AgentTemplateMutationKind
    template_id: str


class MethodAgentTemplate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AgentTemplate"]
    params: MethodAgentTemplateParams


class MethodAgentTemplateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: AgentTemplateOp


class TemplateParam(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: AgentComponentKind
    name: str
    replaces: str
    required: bool
    summary: str
