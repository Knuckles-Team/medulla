# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: curation.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import KnowledgeKind


class MethodKnowledgeCuration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["KnowledgeCuration"]
    params: MethodKnowledgeCurationParams


class CurationEditOp(str, Enum):
    UPDATE = "update"
    CREATE = "create"
    RETIRE = "retire"


class CurationEdit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after_digest: str | None = None
    before_digest: str | None = None
    body_digest: str
    op: CurationEditOp
    references: list[str] = Field(default_factory=list)
    supersedes: bool = False


class CurationProposal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edit: CurationEdit
    evidence_digest: str
    flag_ids: list[str]
    knowledge_kind: KnowledgeKind
    proposal_id: str
    rationale_trace_ids: list[str] = Field(default_factory=list)
    target_ref: str


class CurationOpInputs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    epoch: Annotated[int, Field(ge=0)]
    force: bool = False
    graph: str
    limit: Annotated[int, Field(ge=0)] | None = None
    loop_id: str
    op: Literal["inputs"]


class CurationOpPropose(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    body: str
    epoch: Annotated[int, Field(ge=0)]
    graph: str
    loop_id: str
    op: Literal["propose"]
    proposal: CurationProposal


class CurationOpStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    op: Literal["status"]
    proposal_id: str


class CurationOpMetrics(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_ms: Annotated[int, Field(ge=0)]
    graph: str
    op: Literal["metrics"]
    to_ms: Annotated[int, Field(ge=0)]


CurationOp = Annotated[
    CurationOpInputs | CurationOpPropose | CurationOpStatus | CurationOpMetrics,
    Field(discriminator="op"),
]


class MethodKnowledgeCurationParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: CurationOp
