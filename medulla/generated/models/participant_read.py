# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: participant read.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import ObserverRef, ScopeRef


class MethodParticipantReadParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: ParticipantReadOp


class MethodParticipantRead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ParticipantRead"]
    params: MethodParticipantReadParams


class ParticipantReadOpGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["get"]
    participant_id: str


class ParticipantReadOpList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["list"]


class ParticipantReadOpAsk(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["ask"]
    question: ParticipantQuestion


class ParticipantReadOpCard(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["card"]
    observer: ObserverRef
    subject: str


class ParticipantReadOpDeriveInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["derive_input"]
    payload_ref: str


class ParticipantReadOpStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["status"]
    memory_scope: ScopeRef | None = None


ParticipantReadOp = Annotated[
    ParticipantReadOpGet
    | ParticipantReadOpList
    | ParticipantReadOpAsk
    | ParticipantReadOpCard
    | ParticipantReadOpDeriveInput
    | ParticipantReadOpStatus,
    Field(discriminator="op"),
]


class ParticipantQuestion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of_ms: int | None = None
    memory_scope: ScopeRef | None = None
    observer: ObserverRef
    question: str
    subject: str
