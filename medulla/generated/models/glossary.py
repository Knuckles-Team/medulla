# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: glossary.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodGlossary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Glossary"]
    params: MethodGlossaryParams


class GlossaryTermStatus(str, Enum):
    DRAFT = "draft"
    IN_REVIEW = "in_review"
    APPROVED = "approved"
    DEPRECATED = "deprecated"


class GlossaryTransition(str, Enum):
    SUBMIT = "submit"
    APPROVE = "approve"
    DEPRECATE = "deprecate"


class DescriptionState(str, Enum):
    PROPOSED = "proposed"
    APPROVED = "approved"
    REJECTED = "rejected"


class DescriptionInputs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    samples_digest: str | None = None
    lineage_refs: list[str] = Field(default_factory=list)
    usage_refs: list[str] = Field(default_factory=list)
    similar_refs: list[str] = Field(default_factory=list)


class DescriptionProposal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    target: str
    text: str
    inputs: DescriptionInputs
    state: DescriptionState


class GlossaryTerm(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scheme: str
    pref_label: str
    alt_labels: list[str] = Field(default_factory=list)
    definition: str
    broader: list[str] = Field(default_factory=list)
    related: list[str] = Field(default_factory=list)
    status: GlossaryTermStatus
    replaced_by: str | None = None


class GlossaryTermEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    iri: str
    term: GlossaryTerm


class GlossaryReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    iri: str
    status: GlossaryTermStatus | None = None
    written: Annotated[int, Field(ge=0)]


class GlossaryOpPutScheme(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["put_scheme"]
    scheme: str
    terms: list[GlossaryTermEntry]


class GlossaryOpPutTerm(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["put_term"]
    iri: str
    term: GlossaryTerm


class GlossaryOpTransition(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["transition"]
    iri: str
    event: GlossaryTransition
    change_request: str | None = None


class GlossaryOpBind(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["bind"]
    term: str
    asset: str


class GlossaryOpProposeDescription(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["propose_description"]
    proposal: DescriptionProposal


class GlossaryOpReviewDescription(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["review_description"]
    proposal: str
    approve: bool


GlossaryOp = Annotated[
    GlossaryOpPutScheme
    | GlossaryOpPutTerm
    | GlossaryOpTransition
    | GlossaryOpBind
    | GlossaryOpProposeDescription
    | GlossaryOpReviewDescription,
    Field(discriminator="op"),
]


class MethodGlossaryParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: GlossaryOp
