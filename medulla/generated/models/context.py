# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: context.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated

from pydantic import BaseModel, ConfigDict, Field


class BundleEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    budget_used_tokens: Annotated[int, Field(ge=0)]
    certificate_bound_tokens: Annotated[int, Field(ge=0)]
    excluded: list[ExcludedItem]
    input_scores: list[InputScore]
    key_inputs: KeyInputs
    normalization: list[SourceNormalization]
    rerank: RerankEvidence | None = None
    resolutions: dict[str, Annotated[int, Field(ge=0, le=255)]]
    rrf_k: Annotated[int, Field(ge=0)]
    selected: list[str]
    stages: list[PipelineStage] = Field(default_factory=list)
    unchecked_dropped: list[DroppedRecord]


BundleKey = str


class ContextPackageSelection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    certificate_digest: str
    chosen_ids: Annotated[list[str], Field(max_length=64)]
    effective_capacity_tokens: Annotated[int, Field(ge=0)]
    input_digest: str
    model_digest: str
    objective_micro: int
    total_cost_micro: Annotated[int, Field(ge=0)] | None = None
    total_latency_ms: Annotated[int, Field(ge=0)] | None = None
    total_tokens: Annotated[int, Field(ge=0)]
    verified: bool


class DroppedReason(str, Enum):
    DENIED = "denied"
    TIMEOUT = "timeout"
    UNAVAILABLE = "unavailable"


class DroppedRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    reason: DroppedReason
    record_id: str


class ExcludedItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    item_id: str
    reason: ExclusionReason


class ExclusionReason(str, Enum):
    BELOW_GAP = "below_gap"
    OVER_BUDGET = "over_budget"
    DENIED = "denied"
    OUT_OF_SCOPE = "out_of_scope"
    DOMINATED = "dominated"


class FallbackReason(str, Enum):
    SCORER_UNAVAILABLE = "scorer_unavailable"
    NO_CALIBRATION = "no_calibration"


class InputScore(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calibrated: float
    node_id: str
    raw: float
    source: str


class KeyInputs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph_revision: Annotated[int, Field(ge=0)]
    policy_digest: str
    tenant: str


class PipelineStage(str, Enum):
    FUSE = "fuse"
    RERANK = "rerank"
    CALIBRATE = "calibrate"
    CUT = "cut"
    SELECT = "select"


class ProofEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_: str = Field(..., alias="from")
    relationship: str
    to: str


class RerankEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calibration_digest: str | None = None
    fallback: FallbackReason | None = None
    input_ranks: list[Annotated[int, Field(ge=0)]]
    output_ranks: list[Annotated[int, Field(ge=0)]]
    scorer_name: str
    scorer_version: str


class SourceNormalization(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    curve_digest: str | None = None
    fallback: FallbackReason | None = None
    source: str


class ContextBundle(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    items: list[ContextItem]
    excluded: list[ExcludedItem]
    certificate: ContextPackageSelection | None = None
    key: BundleKey
    evidence: BundleEvidence
    scope_digest: str = Field(default="")


class ContextItem(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    item_id: str
    resolution: Annotated[int, Field(ge=0, le=255)]
    tokens: Annotated[int, Field(ge=0)]
    value_micro: Annotated[int, Field(ge=0)]
    citation: ContextBundleCitation
    proof_edges: list[ProofEdge]


class ContextBundleCitation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source_id: str
    cited_start: Annotated[int, Field(ge=0)]
    cited_end: Annotated[int, Field(ge=0)]
    source_revision: Annotated[int, Field(ge=0)]
    content_digest: str
    url: str | None = None
    retrieved_at: int | None = None
    backend: str | None = None
    query_digest: str | None = None
