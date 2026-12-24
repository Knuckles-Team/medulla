# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: shared semantic stage.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .shared_base_2 import SemanticDigest, SemanticStage


class SemanticGenerationAggregate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    aggregate_artifact_digest: SemanticDigest
    aggregate_receipt_digest: SemanticDigest
    completed_entity_count: Annotated[int, Field(ge=0)]
    entity_set_digest: SemanticDigest
    expected_entity_count: Annotated[int, Field(ge=0)]


class SemanticGenerationCheckpoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    aggregate: SemanticGenerationAggregate
    artifact_digest: SemanticDigest
    binding_digest: SemanticDigest
    binding_id: str
    checkpoint_digest: SemanticDigest
    completed_at: str
    dependency: SemanticGenerationDependency
    generation: Annotated[int, Field(ge=0)]
    source_revision: str
    stage: SemanticStage


class SemanticGenerationDependencyNone(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dependency: Literal["none"]


class SemanticGenerationDependencyCheckpoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checkpoint_digest: SemanticDigest
    dependency: Literal["checkpoint"]
    stage: SemanticStage


class SemanticGenerationDependencyActivation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ann_checkpoint_digest: SemanticDigest
    dependency: Literal["activation"]
    lexical_checkpoint_digest: SemanticDigest


SemanticGenerationDependency = Annotated[
    SemanticGenerationDependencyNone
    | SemanticGenerationDependencyCheckpoint
    | SemanticGenerationDependencyActivation,
    Field(discriminator="dependency"),
]


class SemanticStageIntent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_digest: SemanticDigest
    binding_id: str
    generation: Annotated[int, Field(ge=0)]
    input_digest: SemanticDigest
    intent_digest: SemanticDigest
    predecessor: SemanticStagePredecessor
    scope: SemanticStageScope
    source_revision: str
    stage: SemanticStage


class SemanticStagePredecessorNone(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    proof: Literal["none"]


class SemanticStagePredecessorEntityReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    proof: Literal["entity_receipt"]
    receipt_digest: SemanticDigest
    stage: SemanticStage


class SemanticStagePredecessorGenerationCheckpoint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checkpoint_digest: SemanticDigest
    proof: Literal["generation_checkpoint"]
    stage: SemanticStage


class SemanticStagePredecessorGenerationCoverage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checkpoint: SemanticGenerationCheckpoint
    proof: Literal["generation_coverage"]


class SemanticStagePredecessorActivation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ann_checkpoint_digest: SemanticDigest
    lexical_checkpoint_digest: SemanticDigest
    proof: Literal["activation"]


SemanticStagePredecessor = Annotated[
    SemanticStagePredecessorNone
    | SemanticStagePredecessorEntityReceipt
    | SemanticStagePredecessorGenerationCheckpoint
    | SemanticStagePredecessorGenerationCoverage
    | SemanticStagePredecessorActivation,
    Field(discriminator="proof"),
]


class SemanticStageScopeEntity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope: Literal["entity"]
    source_entity_id: str


class SemanticStageScopeGeneration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope: Literal["generation"]


SemanticStageScope = Annotated[
    SemanticStageScopeEntity | SemanticStageScopeGeneration,
    Field(discriminator="scope"),
]


# These name state types below their own definition, and the wire gate reads the
# resolved annotations (MEDULLA-DURABLE-KERNEL-R875.6, MEDULLA-CQ-ORCH-R821.1).
SemanticGenerationCheckpoint.model_rebuild(force=True)
SemanticGenerationDependencyCheckpoint.model_rebuild(force=True)
