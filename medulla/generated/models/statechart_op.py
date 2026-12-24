# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: statechart op.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import _EgOctets


class MethodStatechart(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Statechart"]
    params: MethodStatechartParams


class MethodStatechartParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: StatechartOp


class StatechartOpDefine(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Define: StatechartOpDefineBody


class StatechartOpDefineBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    def_msgpack: _EgOctets


class StatechartOpGetState(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    GetState: StatechartOpGetStateBody


class StatechartOpGetStateBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    instance_id: str


class StatechartOpInstantiate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Instantiate: StatechartOpInstantiateBody


class StatechartOpInstantiateBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context: Any | None = None
    def_id: str


class StatechartOpList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    List: StatechartOpListBody


class StatechartOpListBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    def_id: str | None = None


class StatechartOpSendEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    SendEvent: StatechartOpSendEventBody


class StatechartOpSendEventBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    event: str
    expected_version: Annotated[int, Field(ge=0)] | None = None
    instance_id: str
    payload: Any | None = None


StatechartOp = (
    StatechartOpDefine
    | StatechartOpInstantiate
    | StatechartOpSendEvent
    | StatechartOpGetState
    | StatechartOpList
)
