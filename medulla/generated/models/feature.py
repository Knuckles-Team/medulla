# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: feature.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import QuantisedValue


class FeatureKindCoverageFraction(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature: Literal["coverage_fraction"]
    param: str


class FeatureKindDeclaredCostMicros(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature: Literal["declared_cost_micros"]


class FeatureKindDeclaredP95LatencyMs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature: Literal["declared_p95_latency_ms"]


class FeatureKindCostQuality(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature: Literal["cost_quality"]


class FeatureKindAgeSeconds(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature: Literal["age_seconds"]


class FeatureKindNumber(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature: Literal["number"]
    key: str


class FeatureKindOutcomeRate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature: Literal["outcome_rate"]
    question_id: str


class FeatureKindTextBm25(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature: Literal["text_bm25"]
    key: str
    param: str


class FeatureKindNearestNeighbourSimilarity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feature: Literal["nearest_neighbour_similarity"]
    graph_param: str


FeatureKind = Annotated[
    FeatureKindCoverageFraction
    | FeatureKindDeclaredCostMicros
    | FeatureKindDeclaredP95LatencyMs
    | FeatureKindCostQuality
    | FeatureKindAgeSeconds
    | FeatureKindNumber
    | FeatureKindOutcomeRate
    | FeatureKindTextBm25
    | FeatureKindNearestNeighbourSimilarity,
    Field(discriminator="feature"),
]


class FeatureSchemaBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    features: Annotated[list[FeatureSpec], Field(max_length=32)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class FeatureSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: FeatureKind
    missing: MissingValue
    name: str


class MissingValueAbstain(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    missing: Literal["abstain"]


class MissingValueImpute(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    missing: Literal["impute"]
    value: QuantisedValue


MissingValue = Annotated[
    MissingValueAbstain | MissingValueImpute,
    Field(discriminator="missing"),
]
