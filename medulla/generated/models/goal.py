# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: goal.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodGoalControl(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GoalControl"]
    params: MethodGoalControlParams


class GoalFinish(str, Enum):
    SUCCEEDED = "succeeded"
    FAILED = "failed"


class GoalControlOpCreate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    goal_id: str
    operation: Literal["create"]
    title: str


class GoalControlOpRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    goal_id: str
    operation: Literal["run"]


class GoalControlOpCancel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    goal_id: str
    operation: Literal["cancel"]


class GoalControlOpFinish(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    goal_id: str
    operation: Literal["finish"]
    outcome: GoalFinish


GoalControlOp = Annotated[
    GoalControlOpCreate | GoalControlOpRun | GoalControlOpCancel | GoalControlOpFinish,
    Field(discriminator="operation"),
]


class MethodGoalControlParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: GoalControlOp
