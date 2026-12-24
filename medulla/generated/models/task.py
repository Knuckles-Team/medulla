# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: task.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodTaskQueueAck(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TaskQueueAck"]
    params: MethodTaskQueueAckParams


class IngestStage(str, Enum):
    FETCH = "fetch"
    EXTRACT = "extract"
    EMBED = "embed"
    INDEX = "index"


class StageProfile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    embeddings: Annotated[int, Field(ge=0)]
    stage: IngestStage
    tokens: Annotated[int, Field(ge=0)]
    wall_ms: Annotated[int, Field(ge=0)]


class DrainAck(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    items: Annotated[int, Field(ge=0)] = 0
    next_cursor: str | None = Field(default=None)
    profile: list[StageProfile] = Field(default_factory=list)


class DrainState(str, Enum):
    RUNNING = "running"
    COMPLETE = "complete"
    FAILED = "failed"


class DrainStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str
    drain_id: str
    items: Annotated[int, Field(ge=0)]
    pages: Annotated[int, Field(ge=0)]
    profile: list[StageProfile]
    state: DrainState


class MethodTaskQueueAckParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    detail: str = ""
    drain: DrainAck | None = Field(default=None)
    outcome: TaskOutcome
    task_id: str
    worker_id: str


class TaskOutcome(str, Enum):
    SUCCEEDED = "Succeeded"
    FAILED = "Failed"
    RETRY = "Retry"


class TaskAcked(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: TaskOutcome
    task_id: str
