# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: uql.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any

from pydantic import BaseModel, ConfigDict, Field

from .._shared import Digest256
from ..rdf_report import ProofNodeWire
from .shared_base_1 import IndexlessBudget


class SparqlObjectKind(str, Enum):
    RESOURCE = "resource"
    LITERAL = "literal"


class SparqlProofCoverage(str, Enum):
    COMPLETE = "complete"
    PARTIAL = "partial"


class SparqlResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph_body: str | None = None
    proofs: list[SparqlRowProof]
    rows: list[list[SparqlTerm | None]]
    spatial: list[SparqlSpatialUse] = Field(default_factory=list)
    vars: list[str]


class SparqlRowProof(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    coverage: SparqlProofCoverage
    row: Annotated[int, Field(ge=0)]
    witnesses: list[SparqlWitnessTriple]


class SparqlTerm(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    datatype: str | None = None
    kind: SparqlTermKind
    language: str | None = None
    value: str


class SparqlTermKind(str, Enum):
    IRI = "iri"
    BNODE = "bnode"
    LITERAL = "literal"
    TRIPLE = "triple"


class SparqlSpatialUse(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    function: str
    index_used: bool


class SparqlWitnessTriple(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    object: str
    object_kind: SparqlObjectKind
    predicate: str
    subject: str


class UqlKnowledge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alternative_ids: list[str]
    confidence: float
    contradiction_ids: list[str]
    epistemic_resolved: bool
    evidence_refs: list[str]
    kind: str
    policy_labels: list[str]
    projection: Any | None = None
    proof_ids: list[str]
    source_refs: list[str]
    transformation_ids: list[str]
    tx_from: Annotated[int, Field(ge=0)] | None = None
    tx_until: Annotated[int, Field(ge=0)] | None = None
    valid_from: Annotated[int, Field(ge=0)] | None = None
    valid_until: Annotated[int, Field(ge=0)] | None = None
    provenance_frame: UqlFrameState
    policy_frame: UqlFrameState


class UqlProofCoverage(str, Enum):
    COMPLETE = "complete"
    PARTIAL = "partial"


class UqlProofStepReason(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Reason: UqlProofStepReasonBody


class UqlProofStepReasonBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    clause: str
    proof: ProofNodeWire


class UqlProofStepSparql(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Sparql: UqlProofStepSparqlBody


class UqlProofStepSparqlBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    clause: str
    proof: SparqlRowProof


class UqlProofStepUnproved(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Unproved: UqlProofStepUnprovedBody


class UqlProofStepUnprovedBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    clause: str


class UqlResultExplain(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Explain: UqlResultExplainBody


class UqlResultExplainBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    applied_policies: list[AppliedPolicy] = []
    baseline_digest: str | None = None
    canonical: str
    incremental: bool
    incremental_note: str
    kept_plans: list[KeptPlanReport] = []
    optimized: str
    plan_digest: Digest256 | None = None
    plan_id_count: int = 0
    plan_node_count: int = 0
    plan_root_count: int = 0
    plan_scope_predicates: list[str] = []
    plan_scope_tenant: str | None = None
    query_digest: Digest256 | None = None
    stages: list[UqlStageReport]
    warnings: list[str]


class UqlResultProfile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Profile: UqlResultProfileBody


class UqlResultProfileBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    columns: list[str]
    plan_scope_predicates: list[str] = []
    plan_scope_tenant: str | None = None
    rows: list[UqlRow]
    stages: list[UqlStageReport]
    warnings: list[str]


class UqlResultRows(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Rows: UqlResultRowsBody


class UqlResultRowsBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    columns: list[str]
    cost: CostReport | None = None
    rows: list[UqlRow]
    warnings: list[str]


class UqlRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    channels: list[float | None]
    id: str
    knowledge: UqlKnowledge | None = None
    proof: UqlRowProof | None = None
    provenance: dict[str, str] | None = None
    score: float | None = None


class UqlRowProof(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    coverage: UqlProofCoverage
    steps: list[UqlProofStep]


class UqlStage(str, Enum):
    PLANNED = "planned"
    MEASURED = "measured"


class UqlModality(str, Enum):
    GRAPH = "graph"
    VECTOR = "vector"
    TEXT = "text"
    SPARQL = "sparql"
    FOREIGN = "foreign"
    EPISTEMIC = "epistemic"
    SPATIAL = "spatial"
    TENSOR = "tensor"
    STREAM = "stream"
    TIMESERIES = "timeseries"
    PROBABILISTIC = "probabilistic"
    UDF = "udf"


class UqlStageReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    clause: str
    estimated_rows: float
    micros: Annotated[int, Field(ge=0)] | None = None
    modality: UqlModality
    rows: Annotated[int, Field(ge=0)] | None = None
    stage: UqlStage


class PolicyKind(str, Enum):
    MASK = "mask"
    ROW_FILTER = "row_filter"
    SHAPE = "shape"


class AppliedPolicy(BaseModel):
    """One policy an ``EXPLAIN`` plan is rewritten under; it carries no masked value."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    column: str
    kind: PolicyKind
    tag: str


class KeptPlanReport(BaseModel):
    """A kept plan an ``EXPLAIN`` statement's foreign source reads, with its
    measured evidence."""

    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    baseline_digest: str
    bytes_after: int
    bytes_before: int
    p50_after_us: int
    p50_before_us: int
    plan_digest: str
    receipt_job_id: str
    replays: int
    source: str


UqlProofStep = UqlProofStepSparql | UqlProofStepReason | UqlProofStepUnproved


UqlResult = UqlResultRows | UqlResultExplain | UqlResultProfile


class CostReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    applied_budget: IndexlessBudget
    authorization_revision: Annotated[int, Field(ge=0)]
    cost_used: Annotated[int, Field(ge=0)]
    operation_ids: Annotated[list[str], Field(max_length=64)] = Field(
        default_factory=list
    )
    premises: list[str] = Field(default_factory=list)
    remaining: IndexlessBudget
    rows_visited: Annotated[int, Field(ge=0)]
    visits: Annotated[int, Field(ge=0)]


class IndexlessResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cost: CostReport
    rows: list[Any]


class UqlFrameState(str, Enum):
    RESOLVED = "resolved"
    MISSING = "missing"
    STALE = "stale"
