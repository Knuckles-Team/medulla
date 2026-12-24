# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: transactions calls.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import _EgOctets
from .shared_op import Plan


class BatchUpdateReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    added_edges: Annotated[int, Field(ge=0)]
    added_embeddings: Annotated[int, Field(ge=0)]
    added_nodes: Annotated[int, Field(ge=0)]
    errors: list[str]
    removed_edges: Annotated[int, Field(ge=0)]
    removed_nodes: Annotated[int, Field(ge=0)]
    upserted_edges: Annotated[int, Field(ge=0)]
    upserted_nodes: Annotated[int, Field(ge=0)]


class BeliefMaterialization(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    confidence: float
    node_id: str


class ChangeEnvelopeBatch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    results: list[ChangeEnvelopeOutcome]


class ChangeEnvelopeOutcomeApplied(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    result: Literal["applied"]


class ChangeEnvelopeOutcomeIdempotentSkip(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    result: Literal["idempotent_skip"]


class ChangeEnvelopeOutcomeConflict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    result: Literal["conflict"]


ChangeEnvelopeOutcome = Annotated[
    ChangeEnvelopeOutcomeApplied
    | ChangeEnvelopeOutcomeIdempotentSkip
    | ChangeEnvelopeOutcomeConflict,
    Field(discriminator="result"),
]


class CommitOutcomeValue1(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    committed: bool
    replayed: bool


class MethodBatchUpdate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BatchUpdate"]
    params: MethodBatchUpdateParams


class MethodMultiGraphBatchUpdate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MultiGraphBatchUpdate"]
    params: MethodMultiGraphBatchUpdateParams


class MethodApplyMultisigMutation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ApplyMultisigMutation"]
    params: MethodApplyMultisigMutationParams


class MethodBeginTxn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BeginTxn"]
    params: MethodBeginTxnParams


class MethodTxnAddNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TxnAddNode"]
    params: MethodTxnAddNodeParams


class MethodTxnRemoveNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TxnRemoveNode"]
    params: MethodTxnRemoveNodeParams


class MethodTxnAddEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TxnAddEdge"]
    params: MethodTxnAddEdgeParams


class MethodTxnRemoveEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TxnRemoveEdge"]
    params: MethodTxnRemoveEdgeParams


class MethodTxnCas(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TxnCas"]
    params: MethodTxnCasParams


class MethodTxnAddEmbedding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TxnAddEmbedding"]
    params: MethodTxnAddEmbeddingParams


class MethodTxnBlobRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TxnBlobRef"]
    params: MethodTxnBlobRefParams


class MethodTxnAddMeasurement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TxnAddMeasurement"]
    params: MethodTxnAddMeasurementParams


class MethodTxnAxiom(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TxnAxiom"]
    params: MethodTxnAxiomParams


class MethodTxnConstruct(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TxnConstruct"]
    params: MethodTxnConstructParams


class MethodTxnPlanWriteback(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TxnPlanWriteback"]
    params: MethodTxnPlanWritebackParams


class MethodTxnMaterializeBelief(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TxnMaterializeBelief"]
    params: MethodTxnMaterializeBeliefParams


class MethodCommit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Commit"]
    params: MethodCommitParams


class MethodRollback(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Rollback"]
    params: MethodRollbackParams


class MethodApplyMultisigMutationParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    mutation_type: str
    query: str
    signatures: list[str]
    threshold: Annotated[int, Field(ge=0)]


class MethodBatchUpdateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    operations_msgpack: _EgOctets


class MethodBeginTxnParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str | None = None
    isolation: str | None = None


class MethodCommitParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    idempotency_key: str | None = None
    txn_id: str


class MethodMultiGraphBatchUpdateParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batches_msgpack: _EgOctets


class MethodRollbackParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    txn_id: str


class MethodTxnAddEdgeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str | None = None
    properties_msgpack: _EgOctets
    source_id: str
    target_id: str
    txn_id: str


class MethodTxnAddEmbeddingParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    embedding: list[float]
    graph: str | None = None
    node_id: str
    txn_id: str


class MethodTxnAddMeasurementParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str | None = None
    points: _EgOctets
    series: str
    txn_id: str


class MethodTxnAddNodeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str | None = None
    node_id: str
    properties_msgpack: _EgOctets
    txn_id: str


class MethodTxnAxiomParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str | None = None
    turtle: str
    txn_id: str


class MethodTxnBlobRefParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    graph: str | None = None
    node_id: str
    txn_id: str


class MethodTxnCasParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    conditions_msgpack: _EgOctets
    graph: str | None = None
    node_id: str
    txn_id: str
    updates_msgpack: _EgOctets


class MethodTxnConstructParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str | None = None
    sparql: str
    txn_id: str


class MethodTxnMaterializeBeliefParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str | None = None
    node_id: str
    txn_id: str


class MethodTxnPlanWritebackParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    anchor_id: str
    graph: str | None = None
    plan: Plan
    relationship: str
    txn_id: str


class MethodTxnRemoveEdgeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str | None = None
    source_id: str
    target_id: str
    txn_id: str


class MethodTxnRemoveNodeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str | None = None
    node_id: str
    txn_id: str


class ShardFanoutOutcomeCommitted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    status: Literal["committed"]


class ShardFanoutOutcomeFailed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    status: Literal["failed"]
    code: str
    message: str


ShardFanoutOutcome = Annotated[
    ShardFanoutOutcomeCommitted | ShardFanoutOutcomeFailed,
    Field(discriminator="status"),
]


class ShardFanoutReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    commit_us: Annotated[int, Field(ge=0)]
    graph: str
    outcome: ShardFanoutOutcome
    queued_us: Annotated[int, Field(ge=0)]
    shard_index: Annotated[int, Field(ge=0)]


class MultiGraphBatchReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    errors: dict[str, str]
    fanout: list[ShardFanoutReport] = Field(default_factory=list)
    results: dict[str, BatchUpdateReport]


CommitOutcome = bool | CommitOutcomeValue1
