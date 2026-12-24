# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: shared bounded vec.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated

from pydantic import BaseModel, ConfigDict, Field

from .._shared import BoundedVec_string_256


class PathEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_hops: Annotated[int, Field(ge=0, le=255)]
    min_hops: Annotated[int, Field(ge=0, le=255)]
    relationship: str


class PathRank(str, Enum):
    UNRANKED = "unranked"
    VECTOR = "vector"
    TEXT = "text"
    FUSE_RRF = "fuse_rrf"


class QueryVector(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    q16: BoundedVec_int32_4096
    space_digest: str


class RetrievalOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cited: BoundedVec_string_256 = Field(default_factory=list)
    path: RetrievalPathTemplate | None = None
    query: QueryVector | None = None
    record_id: str
    returned: BoundedVec_ReturnedEvidence_256 = Field(default_factory=list)
    scorer_version: str | None = None


class RetrievalPathTemplate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    anchor_class: str
    composed_digest: str
    edges: BoundedVec_PathEdge_8 = Field(default_factory=list)
    policy_version: str
    rank: PathRank
    skill_ref: str | None = None
    slots: BoundedVec_SlotType_8 = Field(default_factory=list)
    task_class: str


class ReturnedEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content_class: str | None = None
    evidence_id: str
    raw_score_ppm: Annotated[int, Field(ge=0, le=4294967295)] | None = None
    source: str | None = None


class SlotType(str, Enum):
    QUERY_TEXT = "query_text"
    QUERY_VECTOR = "query_vector"
    ANCHOR_ID = "anchor_id"
    CLASS_IRI = "class_iri"


BoundedVec_PathEdge_8 = Annotated[list[PathEdge], Field(max_length=8)]


BoundedVec_ReturnedEvidence_256 = Annotated[
    list[ReturnedEvidence],
    Field(
        max_length=256,
    ),
]


BoundedVec_SlotType_8 = Annotated[list[SlotType], Field(max_length=8)]


BoundedVec_int32_4096 = Annotated[list[int], Field(max_length=4096)]
