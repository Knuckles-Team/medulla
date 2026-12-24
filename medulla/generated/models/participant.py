# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: participant.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodParticipantParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: ParticipantOp


class MethodParticipant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Participant"]
    params: MethodParticipantParams


class ParticipantKind(str, Enum):
    PERSON = "person"
    AGENT = "agent"
    OBJECT = "object"


class Participant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    participant_id: str
    tenant: str
    workspace: str
    kind: ParticipantKind
    display_name: str
    represents: str | None
    acts_as: list[str]
    schema_version: int


class MemoryScope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope_id: str
    tenant: str
    name: str
    owner_principal: str
    session_ids: list[str]
    shared_with: list[str] = Field(default_factory=list)
    schema_version: int


class ObservationConfig(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    session_id: str
    participant_id: str
    observe_self: bool
    observe_others: bool


class ParticipantOpPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["put"]
    participant: Participant


class ParticipantOpAddMember(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["add_member"]
    session_id: str
    participant_id: str


class ParticipantOpPutScope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["put_scope"]
    scope: MemoryScope


class ParticipantOpSetObservation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["set_observation"]
    config: ObservationConfig


class ParticipantOpCompleteDerivation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["complete_derivation"]
    claims_written: Annotated[int, Field(ge=0, le=4294967295)]
    payload_ref: str


ParticipantOp = Annotated[
    ParticipantOpPut
    | ParticipantOpAddMember
    | ParticipantOpPutScope
    | ParticipantOpSetObservation
    | ParticipantOpCompleteDerivation,
    Field(discriminator="op"),
]
