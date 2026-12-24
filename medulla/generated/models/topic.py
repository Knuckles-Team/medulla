# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: topic.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated

from pydantic import BaseModel, ConfigDict, Field


class UnifiedRowFields(BaseModel):
    """The named values a source attached to a unified plan row."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    texts: dict[str, str] | None = None
    values: dict[str, float] | None = None


TxnUnifiedQueryResultValueItemItem1 = float | None


TxnUnifiedQueryResultValueItem = (
    tuple[str, TxnUnifiedQueryResultValueItemItem1]
    | tuple[str, TxnUnifiedQueryResultValueItemItem1, UnifiedRowFields]
)


TxnUnifiedQueryResult = list[TxnUnifiedQueryResultValueItem]


UnifiedQueryResultValueItemItem1 = float | None


UnifiedQueryResultValueItem = (
    tuple[str, UnifiedQueryResultValueItemItem1]
    | tuple[str, UnifiedQueryResultValueItemItem1, UnifiedRowFields]
)


UnifiedQueryResult = list[UnifiedQueryResultValueItem]


class ShortfallReason(str, Enum):
    ELIGIBLE_EXHAUSTED = "eligible_exhausted"
    MISSING_EMBEDDING = "missing_embedding"
    BUDGET_EXHAUSTED = "budget_exhausted"


class Shortfall(BaseModel):
    """Why a ranked answer holds fewer than the ``k`` rows asked for."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    found: Annotated[int, Field(ge=0)]
    missing: Annotated[int, Field(ge=0)]
    reason: ShortfallReason
    requested: Annotated[int, Field(ge=0)]


class PredicateOutcome(BaseModel):
    """The outcome of one declared retrieval constraint predicate."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: Annotated[int, Field(ge=0)]
    predicate_id: str


class TraceConstraint(BaseModel):
    """What one request's hard constraints did."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    authorized_exclusion_count: Annotated[int, Field(ge=0)]
    constraint_digest: str
    graph_revision: Annotated[int, Field(ge=0)]
    per_predicate: list[PredicateOutcome]


class EncodingCall(BaseModel):
    """One encoder call that served a request."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    input_digest: str
    modality: str
    model: str


class TraceModality(BaseModel):
    """The multimodal evidence of one ranked answer."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    authorized_shortfall_counts: Shortfall | None = None
    encoding_calls: list[EncodingCall]
    index_generation: Annotated[int, Field(ge=0)]
    modality_direction: str
    model_revisions: list[str]
    space_id: str


class TopicResponsibility(BaseModel):
    """One topic's responsibility, in millionths."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    topic_id: str
    weight_micros: Annotated[int, Field(ge=0)]


class TopicComponentScore(BaseModel):
    """The parts of one row's fused score, in millionths."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_id: str
    dense_micros: int
    final_micros: int
    topic_micros: int


class TopicFusionPolicy(BaseModel):
    """The fusion policy of a topic receipt."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    weight_micros: Annotated[int, Field(ge=0)]


class TopicAssignmentTrace(BaseModel):
    """One document's responsibility for one kept topic."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_id: str
    content_revision: Annotated[int, Field(ge=0)]
    responsibility_micros: Annotated[int, Field(ge=0)]
    topic_id: str


class TopicReceipt(BaseModel):
    """The topic evidence of one ranked answer."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    assignments: list[TopicAssignmentTrace]
    backend_id: str
    backend_revision: Annotated[int, Field(ge=0)]
    centroid_generation: Annotated[int, Field(ge=0)]
    component_scores: list[TopicComponentScore]
    fusion_policy: TopicFusionPolicy
    responsibilities: list[TopicResponsibility]
    source_vector_generation: Annotated[int, Field(ge=0)]
    space_tuple: str


class TraceAnn(BaseModel):
    """The visit evidence of one top-``k`` vector rank: rows visited, whether the
    index holds no tombstones, and whether ``4 * result_rows + 64`` was crossed."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    compacted: bool
    examined: Annotated[int, Field(ge=0)]
    visit_bound_hit: bool


class RetrievalReceipt(BaseModel):
    """The evidence a ranked ``UnifiedQuery`` answer carries."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ann: TraceAnn | None = None
    constraint: TraceConstraint | None = None
    modality: TraceModality | None = None
    topic: TopicReceipt | None = None


class RankedRows(BaseModel):
    """The rows of a plan that sets ``report_shortfall``, with the typed shortfall."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    receipt: RetrievalReceipt | None = None
    rows: list[UnifiedQueryResultValueItem]
    shortfall: Shortfall | None = None
