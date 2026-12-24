# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: statechart.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import AfterValidator, BaseModel, ConfigDict, Field

from .shared_base_1 import _eg_unique_items


class StatechartActionAssign(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    do: Literal["assign"]
    key: str
    value: StatechartActionValue


class StatechartActionRemove(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    do: Literal["remove"]
    key: str


class StatechartActionEmit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    do: Literal["emit"]
    signal: str


class StatechartActionLog(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    do: Literal["log"]
    message: str


class StatechartActionCustom(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    args: Any
    do: Literal["custom"]
    name: str


StatechartAction = Annotated[
    StatechartActionAssign
    | StatechartActionRemove
    | StatechartActionEmit
    | StatechartActionLog
    | StatechartActionCustom,
    Field(discriminator="do"),
]


class StatechartActionValueConst(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_: Literal["const"] = Field(..., alias="from")
    value: Any


class StatechartActionValueEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_: Literal["event"] = Field(..., alias="from")
    key: str


class StatechartActionValueContext(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_: Literal["context"] = Field(..., alias="from")
    key: str


StatechartActionValue = Annotated[
    StatechartActionValueConst
    | StatechartActionValueEvent
    | StatechartActionValueContext,
    Field(discriminator="from_"),
]


class StatechartConfiguration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    active: Annotated[list[str], AfterValidator(_eg_unique_items)]
    history: dict[str, Annotated[list[str], AfterValidator(_eg_unique_items)]]


class StatechartEventOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actions: list[StatechartAction]
    effects: list[StatechartAction]
    fired: bool
    fired_label: str | None = None
    instance: StatechartInstance
    no_op_reason: str | None = None


class StatechartInstance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str
    configuration: StatechartConfiguration
    context: dict[str, Any]
    created_at_ms: int
    def_id: str
    events_seen: Annotated[int, Field(ge=0)]
    instance_id: str
    status: StatechartInstanceStatus
    tenant: str
    transitions_fired: Annotated[int, Field(ge=0)]
    updated_at_ms: int
    version: Annotated[int, Field(ge=0)]


class StatechartInstanceStatus(str, Enum):
    ACTIVE = "active"
    FINAL = "final"
