# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: profile.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import GrantEffect, RbacAction


class MethodAssistantProfileParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: ProfileOp


class MethodAssistantProfile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AssistantProfile"]
    params: MethodAssistantProfileParams


class ModelHints(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    preferred_model_profile_refs: list[str]
    max_context_tokens: int | None


class ProfileShare(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    role: str
    action: RbacAction
    effect: GrantEffect


class AssistantProfile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    profile_id: str
    tenant: str
    name: str
    instructions: str
    document_set_ids: list[str]
    tool_allowlist: list[str]
    model_hints: ModelHints
    owner_principal: str
    shares: list[ProfileShare]
    revision: int
    schema_version: int


class DocumentSetKindMembers(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    members: list[str]


class DocumentSetKindSavedQuery(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    saved_query: str


DocumentSetKind = DocumentSetKindMembers | DocumentSetKindSavedQuery


class DocumentSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    set_id: str
    tenant: str
    name: str
    kind: DocumentSetKind
    owner_principal: str
    shares: list[ProfileShare]
    schema_version: int


class ProfileOpPutProfile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["put_profile"]
    profile: AssistantProfile


class ProfileOpPutDocumentSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["put_document_set"]
    set: DocumentSet


class ProfileOpGetProfile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["get_profile"]
    profile_id: str


class ProfileOpGetDocumentSet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["get_document_set"]
    set_id: str


class ProfileOpListProfiles(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["list_profiles"]


class ProfileOpListDocumentSets(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["list_document_sets"]


ProfileOp = Annotated[
    ProfileOpPutProfile
    | ProfileOpPutDocumentSet
    | ProfileOpGetProfile
    | ProfileOpGetDocumentSet
    | ProfileOpListProfiles
    | ProfileOpListDocumentSets,
    Field(discriminator="op"),
]


AssistantProfileList = list[AssistantProfile]


DocumentSetList = list[DocumentSet]
