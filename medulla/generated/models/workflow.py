# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: workflow.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_work import WorkflowIdentity


class MethodWorkflowRegistry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["WorkflowRegistry"]
    params: MethodWorkflowRegistryParams


class MethodWorkflowRegistryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: WorkflowRegistryOp


class WorkflowLifecycle(str, Enum):
    ACTIVE = "active"
    WITHDRAWN = "withdrawn"
    STALE = "stale"


class WorkflowStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    served_by: list[str] = Field(default_factory=list)
    step_id: str


class WorkflowSkill(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    component_id: str
    definition_digest: str
    kind: str


class WorkflowRegistrationEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    identity: WorkflowIdentity
    lifecycle: WorkflowLifecycle
    owner_scope: str
    skills: list[WorkflowSkill] = Field(default_factory=list)
    steps: list[WorkflowStep] = Field(default_factory=list)


class WorkflowRegistryOpRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    identity: WorkflowIdentity
    op: Literal["read"]


class WorkflowRegistryOpRegister(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["register"]
    registration: WorkflowRegistrationEntry


WorkflowRegistryOp = Annotated[
    WorkflowRegistryOpRegister | WorkflowRegistryOpRead,
    Field(discriminator="op"),
]
