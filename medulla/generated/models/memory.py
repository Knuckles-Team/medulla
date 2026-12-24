# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: memory.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_1 import MemoryRecord, MemoryTier, ScopeRef


class NoteView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    applied: bool
    archived: bool
    conflict: bool
    note_id: str
    relevance_q4: Annotated[int, Field(ge=0, le=10000)]
    revision: Annotated[int, Field(ge=0)]
    stale: bool


class MethodMemoryRecallParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: MemoryRecallRequest


class MethodMemoryRecall(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MemoryRecall"]
    params: MethodMemoryRecallParams


EpisodeScope = Literal["episodes", "live", "both"]


class EpisodeView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    end_ms: int
    episode_id: str
    record_count: Annotated[int, Field(ge=0)]
    session_id: str
    start_ms: int


class MemoryRememberResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    episode: EpisodeView | None = None
    memory_id: str
    stored: bool


class MemoryRecallRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of_ms: int | None = None
    budget: Annotated[int, Field(ge=0)]
    document_set_ids: list[str] = Field(default_factory=list)
    episode_scope: EpisodeScope | None = None
    include_archived: bool = False
    include_media: bool = False
    include_plan: bool = False
    keywords: list[str] = Field(default_factory=list)
    memory_scope: ScopeRef | None = None
    min_relevance: float | None = None
    current_revision: Annotated[int, Field(ge=0)] | None = None
    previous_manifest_digest: str | None = None
    prime_session: str | None = None
    query_embedding: list[float] = Field(default_factory=list)
    scope: str | None = None
    tiers: list[MemoryTier] = Field(default_factory=list)


class MemoryHit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record: MemoryRecord
    score_q16: Annotated[int, Field(ge=0)]


class Memento(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    source_ids: list[str]
    token_count: Annotated[int, Field(ge=0)]


class MergeGroup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    keep: str
    merged: list[str]


class PromotionGroup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    pattern_key: str
    record_ids: list[str]
    support_count: Annotated[int, Field(ge=0)]


class ConsolidationPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    held: list[str]
    merges: list[MergeGroup]
    promotions: list[PromotionGroup]
    prune_candidates: list[str]


class MemoryDriftReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cka_q16: int | None = None
    drifted: bool
    manifest_digest: str = ""
    previous_manifest_digest: str = ""
    psi_q16: int | None = None


class MemoryRecallResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of_ms: int = 0
    drift: MemoryDriftReport | None = None
    episode_scope: EpisodeScope | None = None
    episodes: list[EpisodeView] = Field(default_factory=list)
    hits: list[MemoryHit]
    memory_scope: str | None = None
    mementos: list[Memento] = Field(default_factory=list)
    note_premises: list[str] = Field(default_factory=list)
    notes: list[NoteView] = Field(default_factory=list)
    plan: ConsolidationPlan | None = None
    plan_digest: str
    scope_session_count: Annotated[int, Field(ge=0)] | None = None
    tokens_used: Annotated[int, Field(ge=0)]
