# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: catalog.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated

from pydantic import BaseModel, ConfigDict, Field


class CatalogKindCount(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: str
    count: Annotated[int, Field(ge=0)]


class CatalogAssetRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    asset: str
    kind: str
    name: str | None = None
    owner: str | None = None
    score: float | None = None


class CatalogComment(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    text: str
    author: str | None = None
    at_ms: Annotated[int, Field(ge=0)] | None = None


class CatalogAssetDetail(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    asset: str
    kind: str
    name: str | None = None
    owners: list[str]
    terms: list[str]
    upstream: list[str]
    downstream: list[str]
    rating_count: Annotated[int, Field(ge=0)]
    rating_mean: float | None = None
    comments: list[CatalogComment]


class CatalogGovernance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    owners: list[str]
    stewards: list[str]


class CatalogProposalKind(str, Enum):
    DESCRIPTION = "description"
    CHANGE_REQUEST = "change_request"


class CatalogProposalState(str, Enum):
    # MEDULLA-CONTRACT-R063: the closed five the `Proposals` read serves.
    PROPOSED = "proposed"
    OPEN = "open"
    APPROVED = "approved"
    REJECTED = "rejected"
    APPLIED = "applied"


class CatalogProposalRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    kind: CatalogProposalKind
    target: str
    state: CatalogProposalState
    opened_by: str | None = None
    reviewers: list[str] = Field(default_factory=list)
    text: str | None = None
    change_request: str | None = None


class CatalogReadAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind_counts: list[CatalogKindCount]
    rows: list[CatalogAssetRow]
    next_cursor: str | None = None
    detail: CatalogAssetDetail | None = None
    governance: CatalogGovernance | None = None
    proposals: list[CatalogProposalRow] = Field(default_factory=list)
