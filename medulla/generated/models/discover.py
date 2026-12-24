# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: discover.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class DiscoverHit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    backend: str | None = None
    description: str
    id: str
    name: str
    query_digest: str | None = None
    retrieved_at: int | None = None
    score: float
    type: str
    url: str | None = None
    boost: float | None = None
    hop_path: list[str] = Field(default_factory=list)
    arm_ranks: list[ArmRank] = Field(default_factory=list)
    recency_boost: float = 1.0


class DiscoverResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    hits: list[DiscoverHit]
    verdict: RetrievalVerdict
    plan: DiscoverPlan = Field(
        default_factory=lambda: DiscoverPlan(
            expansions=[], degraded=None, analysis=None, unchecked_excluded=0
        )
    )
    scope_digest: str = Field(default="")


class ArmRank(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    arm: DiscoverArm
    rank: Annotated[int, Field(ge=0, le=4294967295)]


class DiscoverArm(str, Enum):
    SEMANTIC = "semantic"
    KEYWORD = "keyword"
    EXPANSION = "expansion"


class RetrievalVerdict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    gate_passed: bool
    failure_modes: list[RetrievalFailureMode]
    composite_quality_q16: Annotated[int, Field(ge=0, le=65535)]
    index_population_ratio_q16: Annotated[int, Field(ge=0, le=65535)]
    above_threshold: bool
    total_candidates: Annotated[int, Field(ge=0)]
    policy_revision: str
    index_generation: Annotated[int, Field(ge=0)] = 0
    thresholds: DiscoverThresholds = Field(
        default_factory=lambda: DiscoverThresholds(
            min_composite_quality_q16=0, min_population_ratio_q16=0
        )
    )
    adapter_digest: str | None = None
    shard_generations: list[ShardGeneration] = Field(default_factory=list)


class DiscoverPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expansions: list[ExpansionEvidence] = Field(default_factory=list)
    degraded: DiscoverDegraded | None = None
    analysis: DiscoverAnalysis | None = None
    unchecked_excluded: Annotated[int, Field(ge=0)] = 0


class RetrievalFailureMode(str, Enum):
    DRIFT = "drift"
    CONTEXT_TRUNCATION = "context_truncation"
    STALE_INDEX = "stale_index"
    LOW_RELEVANCE_TOPK = "low_relevance_topk"
    SPARSE_INDEX = "sparse_index"


class DiscoverThresholds(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    min_composite_quality_q16: Annotated[int, Field(ge=0, le=65535)]
    min_population_ratio_q16: Annotated[int, Field(ge=0, le=65535)]


class ShardGeneration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    shard_id: str
    generation: Annotated[int, Field(ge=0)]


class ExpansionEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    kind: str
    provider_id: str
    provider_revision: str
    adapter_digest: str | None = None


class DiscoverDegradedProviderFailed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    state: Literal["provider_failed"]
    message: str


DiscoverDegraded = Annotated[
    DiscoverDegradedProviderFailed,
    Field(discriminator="state"),
]


class DiscoverAnalysis(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    filters: QueryFilters
    intent: RelationalIntent | None = None


class QueryFilters(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    types: list[str]
    sources: list[str]
    tags: list[str]
    after: str | None = None
    before: str | None = None


class RelationalIntent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    subject: str
    relation: str
    object: str
