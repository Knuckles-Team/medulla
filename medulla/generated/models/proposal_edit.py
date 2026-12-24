# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: proposal edit.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodProposalRevise(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProposalRevise"]
    params: MethodProposalReviseParams


class ProposalEditAddClass(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    comment: str
    edit: Literal["add_class"]
    label: str
    name: str
    parent: str | None = None


class ProposalEditAddProperty(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    comment: str
    datatype: str | None = None
    domain: str
    edit: Literal["add_property"]
    functional: bool = False
    label: str
    name: str
    range: str


class ProposalEditRename(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edit: Literal["rename"]
    from_: str = Field(alias="from")
    to: str


class ProposalEditRemove(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edit: Literal["remove"]
    name: str


class ProposalEditSetComment(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    comment: str
    edit: Literal["set_comment"]
    name: str


ProposalEdit = Annotated[
    ProposalEditAddClass
    | ProposalEditAddProperty
    | ProposalEditRename
    | ProposalEditRemove
    | ProposalEditSetComment,
    Field(discriminator="edit"),
]


class ProposalRevision(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base_proposal_id: str
    edits: list[ProposalEdit]
    rationale: str = ""


class MethodProposalReviseParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ProposalRevision
