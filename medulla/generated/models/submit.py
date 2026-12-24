# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: submit.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import GitObjectFormat, PathOp


class MethodSubmitChangeset(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SubmitChangeset"]
    params: MethodSubmitChangesetParams


class MethodSubmitSymbolEdit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SubmitSymbolEdit"]
    params: MethodSubmitSymbolEditParams


class MethodSubmitSymbolEditParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: SymbolEdit


class MethodSubmitChangesetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: SubmitChangesetRequest


class SymbolEditKind(str, Enum):
    REPLACE_SYMBOL = "replace_symbol"
    REPLACE_BODY = "replace_body"
    INSERT_BEFORE = "insert_before"
    INSERT_AFTER = "insert_after"
    DELETE = "delete"


class SymbolEditOpEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: SymbolEditKind
    new_span_digest: str
    old_span_digest: str
    symbol_id: str
    verdict: str


class SymbolEditEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edit_digest: str
    ops: list[SymbolEditOpEvidence]


class SymbolEditOp(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    anchor_span_digest: str
    kind: SymbolEditKind
    new_text: str
    symbol_id: str


class SymbolEdit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base_rev: str
    branch: str
    message: str
    ops: list[SymbolEditOp]
    repo: str
    run_trace_id: str


class SubmitChangesetRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    base_head: str | None = None
    branch: str
    message: str
    paths: list[SubmittedPath]
    repo: str
    run_trace_id: str | None = Field(default=None)
    trailers: Trailers | None = Field(default=None)


class SubmittedBlobRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    size: Annotated[int, Field(ge=0)]


class SubmittedPath(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blob: SubmittedBlobRef | None = None
    mode: Annotated[int, Field(ge=0)]
    op: PathOp
    path: str
    renamed_from: str | None = None


class ChangedPath(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    mode: Annotated[int, Field(ge=0)]
    new_blob: str | None = None
    old_blob: str | None = None
    op: PathOp
    path: str


class GitOrigin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    commit_id: str
    object_format: GitObjectFormat
    parent_commit_ids: list[str]
    raw_headers: str
    side_pack_digest: str | None = None
    tree_id: str


class Changeset(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_identity: str | None = None
    author_principal: str
    changed_paths: list[ChangedPath]
    created_at: Annotated[int, Field(ge=0)]
    git: GitOrigin | None = None
    id: str
    message: str
    parents: list[str]
    repo: str
    run_trace_id: str | None = None
    symbol_edit: SymbolEditEvidence | None = None
    trailers: Trailers


class ChangesetIndexIndexed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    communities: Annotated[int, Field(ge=0)]
    deleted: Annotated[int, Field(ge=0)]
    outcome: Literal["indexed"]
    reparsed: Annotated[int, Field(ge=0)]


class ChangesetIndexRefused(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: str
    outcome: Literal["refused"]


ChangesetIndex = Annotated[
    ChangesetIndexIndexed | ChangesetIndexRefused,
    Field(discriminator="outcome"),
]


class SubmitChangesetReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch_head: str
    changeset: Changeset
    index: ChangesetIndex | None = None
    replayed: bool


class Trailers(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fixes: list[str]
    spec_ids: list[str]
    withdraw: list[str]
    withdraw_reason: str | None = None
