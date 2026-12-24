# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: semantic enrich.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field


class MethodSemanticEnrich(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SemanticEnrich"]
    params: MethodSemanticEnrichParams


class ConceptInputWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    concept: str
    confidence_bp: Annotated[int, Field(ge=0)]
    cost_units: Annotated[int, Field(ge=0)]
    impact_bp: Annotated[int, Field(ge=0)]


class MethodSemanticEnrichParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: SemanticEnrichOp


class ProjectionRuleWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    property: str
    relation: str
    taxonomy: str


class SemanticEnrichOpCard(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model: str
    op: Literal["card"]
    prompt_digest: str
    schedule_record_id: str
    source_fact_ids: list[str]
    subject: str
    summary: str


class SemanticEnrichOpClassify(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["classify"]
    schedule_record_id: str
    subject: str
    taxonomy: str


class LabelledVectorWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    example: str
    topic: str
    vector: list[float]


class SemanticEnrichOpFitTopics(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    examples: list[LabelledVectorWire]
    holdout_bp: Annotated[int, Field(ge=0, le=65535)] | None = None
    op: Literal["fit_topics"]
    schedule_record_id: str
    subject: str


class SemanticEnrichOpProject(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["project"]
    rules: list[ProjectionRuleWire]
    schedule_record_id: str
    subject: str


class SemanticEnrichOpRankProposals(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    concepts: list[ConceptInputWire]
    op: Literal["rank_proposals"]
    schedule_record_id: str
    subject: str


SemanticEnrichOp = Annotated[
    SemanticEnrichOpCard
    | SemanticEnrichOpRankProposals
    | SemanticEnrichOpClassify
    | SemanticEnrichOpProject
    | SemanticEnrichOpFitTopics,
    Field(discriminator="op"),
]
