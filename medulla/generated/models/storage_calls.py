# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: storage calls.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import (
    AbstainReason,
    AssemblyRequest,
    AssemblyRequirements,
    CoverageDerivation,
    Digest256,
    EvidenceClass,
    LibraryCandidateScope,
    PremiseRef,
    _EgOctets,
)
from .shared_base_1 import CursorPosition, RevisionStage


class BackupReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admin_batches: Annotated[int, Field(ge=0)]
    bundled_stores: dict[str, Annotated[int, Field(ge=0)]]
    encrypted_recovery_plans: Annotated[int, Field(ge=0)]
    excluded_stores: dict[str, str]
    graph_scopes: Annotated[int, Field(ge=0)]
    prepared_parents: Annotated[int, Field(ge=0)]
    shard_counts: list[RecoveryStoreCounts]
    shards: Annotated[int, Field(ge=0)]
    xshard_decisions: Annotated[int, Field(ge=0)]
    xshard_prepares: Annotated[int, Field(ge=0)]


class CapabilityCoverage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    a2a_card_ids: list[str]
    because: PremiseRef
    capability_iri: str
    library: list[LibraryCoverage]


class CapabilityCoverageOutcomeCovered(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capabilities: list[CapabilityCoverage]
    outcome: Literal["covered"]


class CapabilityCoverageOutcomeAbstained(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: Literal["abstained"]
    reasons: list[AbstainReason]


CapabilityCoverageOutcome = Annotated[
    CapabilityCoverageOutcomeCovered | CapabilityCoverageOutcomeAbstained,
    Field(discriminator="outcome"),
]


class CapabilityCoverageRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidates: LibraryCandidateScope
    requirements: AssemblyRequirements
    tenant_id: str


class CapabilityCoverageResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    coverage: CapabilityCoverageOutcome
    ontology_digest: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]


BoundedVec_PremiseRef_64 = Annotated[list[PremiseRef], Field(max_length=64)]


class ExecutionAnswerPartAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_class: EvidenceClass
    provenance: BoundedVec_PremiseRef_64
    status: Literal["answer"]
    value: Any


class ExecutionAnswerPartAbstain(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_class: EvidenceClass
    provenance: BoundedVec_PremiseRef_64
    reason: AbstainReason
    status: Literal["abstain"]


ExecutionAnswerPart = Annotated[
    ExecutionAnswerPartAnswer | ExecutionAnswerPartAbstain,
    Field(discriminator="status"),
]


class ExecutionAnswerParts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bindings: ExecutionAnswerPart
    coverage: ExecutionAnswerPart
    dag: ExecutionAnswerPart
    guardrails: ExecutionAnswerPart
    staffing: ExecutionAnswerPart
    steps: ExecutionAnswerPart
    workflow: ExecutionAnswerPart


class ExecutionAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    assembled_by: str
    certificate_digest: str
    parts: ExecutionAnswerParts
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    task_iri: str


class AgentExecutionAnswerRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    assembly: AssemblyRequest
    task_iri: str


class DerivedSeriesReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    appended: Annotated[int, Field(ge=0)]
    caught_up: bool
    derived_from: str
    digest: str
    expr: str
    kernel_version: str
    last_ts: int | None = None
    series_id: str
    cursor: Annotated[int, Field(ge=0)] = 0
    model_revision: Annotated[int, Field(ge=0)] | None = None
    checkpoint_digest: str | None = None


class EntailedGuardrail(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entailment_path: list[EntailmentStep]
    rule_id: str
    source_generation: str


class EntailmentStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    broader: str
    narrower: str


class GuardrailEntailmentRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    task_iri: str
    tenant_id: str


class GuardrailEntailmentResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ontology_digest: str
    rules: list[EntailedGuardrail]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    task_iri: str


class KvCasOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    swapped: bool
    version: Annotated[int, Field(ge=0)]


class KvEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    value: _EgOctets
    version: Annotated[int, Field(ge=0)]


class KvNamespaceClass(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_: str = Field(..., alias="class")
    declared: bool
    loss_window_ms: Annotated[int, Field(ge=0)] | None = None


class KvScanPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: list[KvScanRow]
    next_cursor: str | None = None


class KvScanRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    key: str
    value: _EgOctets
    version: Annotated[int, Field(ge=0)]


class KvWriteReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    version: Annotated[int, Field(ge=0)]


class LibraryCoverage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    derivation: CoverageDerivation
    evidence_class: EvidenceClass


class MethodFromMsgpack(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["FromMsgpack"]
    params: MethodFromMsgpackParams


class MethodApplyLedger(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ApplyLedger"]
    params: MethodApplyLedgerParams


class MethodBackup(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Backup"]
    params: MethodBackupParams


class MethodRestore(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["Restore"]
    params: MethodRestoreParams


class MethodTsAppend(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TsAppend"]
    params: MethodTsAppendParams


class MethodTsRange(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TsRange"]
    params: MethodTsRangeParams


class MethodTsAsofJoin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TsAsofJoin"]
    params: MethodTsAsofJoinParams


class MethodTsWindow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TsWindow"]
    params: MethodTsWindowParams


class MethodTsGapFill(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TsGapFill"]
    params: MethodTsGapFillParams


class MethodTsEvict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TsEvict"]
    params: MethodTsEvictParams


class MethodTsDeleteSeries(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TsDeleteSeries"]
    params: MethodTsDeleteSeriesParams


class MethodTsDefineSeries(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TsDefineSeries"]
    params: MethodTsDefineSeriesParams


class MethodBlobBegin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BlobBegin"]
    params: MethodBlobBeginParams


class MethodBlobChunkPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BlobChunkPut"]
    params: MethodBlobChunkPutParams


class MethodBlobCommit(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BlobCommit"]
    params: MethodBlobCommitParams


class MethodBlobFetchBegin(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BlobFetchBegin"]
    params: MethodBlobFetchBeginParams


class MethodBlobChunkGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BlobChunkGet"]
    params: MethodBlobChunkGetParams


class MethodBlobFetchEnd(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BlobFetchEnd"]
    params: MethodBlobFetchEndParams


class MethodBlobRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BlobRef"]
    params: MethodBlobRefParams


class MethodBlobUnref(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["BlobUnref"]
    params: MethodBlobUnrefParams


class MethodMediaPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MediaPut"]
    params: MethodMediaPutParams


class MethodMediaGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MediaGet"]
    params: MethodMediaGetParams


class MethodMediaTombstone(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["MediaTombstone"]
    params: MethodMediaTombstoneParams


class MethodKvGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["KvGet"]
    params: MethodKvGetParams


class MethodKvPut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["KvPut"]
    params: MethodKvPutParams


class MethodKvDelete(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["KvDelete"]
    params: MethodKvDeleteParams


class MethodKvScan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["KvScan"]
    params: MethodKvScanParams


class MethodKvCas(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["KvCas"]
    params: MethodKvCasParams


class MethodKvDeclareNamespace(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["KvDeclareNamespace"]
    params: MethodKvDeclareNamespaceParams


class MethodKvNamespaceDeclaration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["KvNamespaceDeclaration"]
    params: MethodKvNamespaceDeclarationParams


class MethodImportSqliteFile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ImportSqliteFile"]
    params: MethodImportSqliteFileParams


class MethodExportSqliteFile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ExportSqliteFile"]
    params: MethodExportSqliteFileParams


class MethodCapabilityCoverage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["CapabilityCoverage"]
    params: MethodCapabilityCoverageParams


class MethodAgentExecutionAnswer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AgentExecutionAnswer"]
    params: MethodAgentExecutionAnswerParams


class MethodRevisionProposalList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RevisionProposalList"]
    params: MethodRevisionProposalListParams


class MethodGuardrailEntailment(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["GuardrailEntailment"]
    params: MethodGuardrailEntailmentParams


class MethodAccessRequestDecide(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AccessRequestDecide"]
    params: MethodAccessRequestDecideParams


class MethodAccessRequestOpen(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["AccessRequestOpen"]
    params: MethodAccessRequestOpenParams


class MethodDataProductRegister(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["DataProductRegister"]
    params: MethodDataProductRegisterParams


class MethodTsDefineStateSpace(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["TsDefineStateSpace"]
    params: MethodTsDefineStateSpaceParams


class ConfigLayersRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)


class ProjectModeGetRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    project: str


class RetentionCleanupRunRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    dry_run: bool = False
    graph: str


class SchemaDriftRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    drift_id: str


class SchemaDriftListRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    stream: str | None = None


class SchemaRepairApproveRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approval_lease_id: str
    drift_id: str
    proposal_digest: str
    stream: str


class SchemaRepairTarget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    drift_id: str
    stream: str


class MethodConfigLayersParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ConfigLayersRequest


class MethodProjectModeGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: ProjectModeGetRequest


class MethodRetentionCleanupRunParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: RetentionCleanupRunRequest


class MethodSchemaDriftGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: SchemaDriftRef


class MethodSchemaDriftListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: SchemaDriftListRequest


class MethodSchemaRepairApproveParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: SchemaRepairApproveRequest


class MethodSchemaRepairProposeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: SchemaRepairTarget


class MethodConfigLayers(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ConfigLayers"]
    params: MethodConfigLayersParams


class MethodProjectModeGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["ProjectModeGet"]
    params: MethodProjectModeGetParams


class MethodRetentionCleanupRun(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["RetentionCleanupRun"]
    params: MethodRetentionCleanupRunParams


class MethodSchemaDriftGet(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SchemaDriftGet"]
    params: MethodSchemaDriftGetParams


class MethodSchemaDriftList(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SchemaDriftList"]
    params: MethodSchemaDriftListParams


class MethodSchemaRepairApprove(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SchemaRepairApprove"]
    params: MethodSchemaRepairApproveParams


class MethodSchemaRepairPropose(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    method: Literal["SchemaRepairPropose"]
    params: MethodSchemaRepairProposeParams


class MethodApplyLedgerParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    transactions: list[str]


class MethodBackupParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    destination: str
    label: str | None = None


class MethodBlobBeginParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    chunk_size: Annotated[int, Field(ge=0)] | None = None


class MethodBlobChunkGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: Annotated[int, Field(ge=0)]
    idx: Annotated[int, Field(ge=0)]


class MethodBlobChunkPutParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: Annotated[int, Field(ge=0)]
    data: _EgOctets


class MethodBlobCommitParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: Annotated[int, Field(ge=0)]


class MethodBlobFetchBeginParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str


class MethodBlobFetchEndParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: Annotated[int, Field(ge=0)]


class MethodBlobRefParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str


class MethodBlobUnrefParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str


class MethodMediaPutParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    media_type: str
    data: _EgOctets


class MethodMediaGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str


class MethodMediaTombstoneParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str


class MethodAgentExecutionAnswerParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: AgentExecutionAnswerRequest


class MethodCapabilityCoverageParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: CapabilityCoverageRequest


class MethodExportSqliteFileParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    path: str
    tables: list[str] = Field(default_factory=list)


class MethodFromMsgpackParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    msgpack: _EgOctets


class MethodGuardrailEntailmentParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: GuardrailEntailmentRequest


class MethodImportSqliteFileParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    path: str


class MethodKvCasParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_version: Annotated[int, Field(ge=0)]
    key: str
    namespace: str
    new: _EgOctets | None = None
    shared: bool | None = None


class MethodKvDeclareNamespaceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_: str = Field(..., alias="class")
    namespace: str
    shared: bool | None = None


class MethodKvNamespaceDeclarationParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    namespace: str
    shared: bool | None = None


class MethodKvDeleteParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    key: str
    namespace: str
    shared: bool | None = None


class MethodKvGetParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    key: str
    namespace: str
    shared: bool | None = None


class MethodKvPutParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    key: str
    namespace: str
    shared: bool | None = None
    value: _EgOctets


class MethodKvScanParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    limit: Annotated[int, Field(ge=0)]
    namespace: str
    prefix: str
    shared: bool | None = None


class MethodRevisionProposalListParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: RevisionProposalListRequest


class MethodRestoreParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source: str
    target_shards: Annotated[int, Field(ge=0)]


class MethodTsAppendParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bucket_ns: Annotated[int, Field(ge=0)]
    field_names: list[str] = Field(default_factory=list)
    n_fields: Annotated[int, Field(ge=0)]
    points_msgpack: _EgOctets
    series_id: str


class MethodTsAsofJoinParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    left_ts_msgpack: _EgOctets
    series_id: str
    tolerance: int | None = None


class MethodTsDefineSeriesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expr: str
    series_id: str
    source: str


class MethodTsDeleteSeriesParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    series_id: str


class MethodTsEvictParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cutoff: int
    series_id: str


class MethodTsGapFillParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_: int = Field(..., alias="from")
    series_id: str
    step: int
    to: int


class MethodTsRangeParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    from_: int = Field(..., alias="from")
    series_id: str
    to: int


class MethodTsWindowParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agg: str
    from_: int = Field(..., alias="from")
    series_id: str
    to: int
    width: int


class RecoveryStoreCounts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batches: Annotated[int, Field(ge=0)]
    committed: Annotated[int, Field(ge=0)]
    encrypted_private_payloads: Annotated[int, Field(ge=0)]
    fences: Annotated[int, Field(ge=0)]
    maintenance: Annotated[int, Field(ge=0)]
    maintenance_claims: Annotated[int, Field(ge=0)]
    outbox: Annotated[int, Field(ge=0)]
    prepared: Annotated[int, Field(ge=0)]
    replay_nonces: Annotated[int, Field(ge=0)]
    replay_operations: Annotated[int, Field(ge=0)]
    scope_bindings: Annotated[int, Field(ge=0)]
    store_roots: Annotated[int, Field(ge=0)]
    versions: Annotated[int, Field(ge=0)]


class RestoreReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admin_batches: Annotated[int, Field(ge=0)]
    audit: Annotated[int, Field(ge=0)]
    auxiliary: Annotated[int, Field(ge=0)]
    edges: Annotated[int, Field(ge=0)]
    encrypted_recovery_plans: Annotated[int, Field(ge=0)]
    global_: Annotated[int, Field(ge=0)] = Field(..., alias="global")
    graphs: Annotated[int, Field(ge=0)]
    ledger: Annotated[int, Field(ge=0)]
    nodes: Annotated[int, Field(ge=0)]
    prepared_parents: Annotated[int, Field(ge=0)]
    restored_shards: Annotated[int, Field(ge=0)]
    semantic: Annotated[int, Field(ge=0)]
    stage_ref: str
    xshard_decisions: Annotated[int, Field(ge=0)]
    xshard_prepares: Annotated[int, Field(ge=0)]


ProgressState = Literal["awaiting_runs", "measuring", "evaluated"]


class RunCoverage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    expected_runs: Annotated[int, Field(ge=0, le=4294967295)]
    missing_runs: Annotated[int, Field(ge=0, le=4294967295)]
    recorded_runs: Annotated[int, Field(ge=0, le=4294967295)]


class MetricWindow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    end_ms: Annotated[int, Field(ge=0)]
    start_ms: Annotated[int, Field(ge=0)]


class RevisionProposalRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    arm: str | None = None
    author: str
    config_digest: str | None = None
    coverage: RunCoverage
    created_ms: Annotated[int, Field(ge=0)]
    digest: str
    evaluation_receipt_id: str | None = None
    id: str
    metric_window: MetricWindow | None = None
    progress_state: ProgressState
    revision: Annotated[int, Field(ge=0)]
    schema_revision: Annotated[int, Field(ge=0, le=4294967295)]
    source_run_ids: list[str]
    stage: RevisionStage
    subject_kind: str
    subject_ref: str
    technique: str | None = None
    trace_digests: list[str]


class RevisionProposalListRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None


class RevisionProposalPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    next_cursor: str | None = None
    rows: list[RevisionProposalRow]
    schema_version: Annotated[int, Field(ge=0, le=65535)]


class SqlSourceBatchDigests(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_digest: Digest256
    mapping_digest: Digest256
    source_digest: Digest256


class SqlSourceBatchResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    accepted_position: CursorPosition
    affected_count: Annotated[int, Field(ge=0)]
    authority_digest: Digest256
    canonical_digests: SqlSourceBatchDigests
    committed_source_epoch: Annotated[int, Field(ge=1)]


class SqliteExportDestination(str, Enum):
    TRANSFER_ROOT = "transfer-root"


class SqliteExportReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    destination: SqliteExportDestination
    exported_tables: list[SqliteTableRows]


class SqliteImportReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    imported_tables: list[SqliteTableRows]
    source: SqliteImportSource


class SqliteImportSource(str, Enum):
    SQLITE = "sqlite"


class SqliteTableRows(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rows: Annotated[int, Field(ge=0)]
    table: str


BlobFetchBeginResultItem0 = Annotated[int, Field(ge=0)]


BlobFetchBeginResultItem1 = Annotated[int, Field(ge=0)]


BlobFetchBeginResult = Annotated[
    tuple[BlobFetchBeginResultItem0, BlobFetchBeginResultItem1],
    Field(
        min_length=2,
        max_length=2,
    ),
]


BlobGcResultItem0 = Annotated[int, Field(ge=0)]


BlobGcResultItem1 = Annotated[int, Field(ge=0)]


BlobGcResult = Annotated[
    tuple[BlobGcResultItem0, BlobGcResultItem1],
    Field(
        min_length=2,
        max_length=2,
    ),
]


KvGetResult = KvEntry | None


ToMsgpackResult = _EgOctets


TsAsofJoinResult = list[float | None]


TsGapFillResultValueItem = Annotated[
    tuple[int, float, bool],
    Field(
        min_length=3,
        max_length=3,
    ),
]


TsGapFillResult = list[TsGapFillResultValueItem]


TsListSeriesResult = list[str]


TsRangeResultValueItemItem1 = list[float]


TsRangeResultValueItem = Annotated[
    tuple[int, TsRangeResultValueItemItem1],
    Field(
        min_length=2,
        max_length=2,
    ),
]


TsRangeResult = list[TsRangeResultValueItem]


TsWindowResultValueItemItem2 = Annotated[int, Field(ge=0)]


TsWindowResultValueItem = Annotated[
    tuple[int, float, TsWindowResultValueItemItem2],
    Field(
        min_length=3,
        max_length=3,
    ),
]


TsWindowResult = list[TsWindowResultValueItem]


class AccessRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    grant_ref: str | None = None
    principal: str
    product: str
    purpose: str
    state: AccessRequestState


class AccessRequestState(str, Enum):
    PENDING = "pending"
    APPROVED = "approved"
    REJECTED = "rejected"
    REVOKED = "revoked"


class DataContract(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    freshness_s: Annotated[int, Field(ge=0)]
    product: str
    quality_rules: list[str]
    schema_digest: str


class DataProduct(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    datasets: list[str]
    id: str
    owner: str
    ports: list[ProductPort]
    terms: list[str]
    version: str


class DataProductRegistered(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    product: str
    version: str


class MethodAccessRequestDecideParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approve: bool
    principal: str
    product: str
    tenant: str


class MethodAccessRequestOpenParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    request: AccessRequest
    tenant: str


class MethodDataProductRegisterParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    contract: DataContract
    product: DataProduct
    tenant: str


class ProductPort(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: ProductPortKind
    name: str


class ProductPortKind(str, Enum):
    QUERY = "query"
    API = "api"
    STREAM = "stream"
    FILE = "file"


class MethodTsDefineStateSpaceParams(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model: StateSpaceModel
    series_id: str
    source: str


class NoisePolicy(str, Enum):
    UNCORRELATED = "uncorrelated"


class StateSpaceModel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    initial_covariance: list[float]
    initial_mean: list[float]
    kernel_revision: str
    measurement_noise: list[float]
    model_revision: Annotated[int, Field(ge=0)]
    noise_policy: NoisePolicy
    numeric_policy: str
    obs_dim: Annotated[int, Field(ge=0)]
    process_noise: list[float]
    profile: StateSpaceProfile
    state_dim: Annotated[int, Field(ge=0)]
    symmetry_tol: float
    transition: list[float]


class StateSpaceProfile(str, Enum):
    VOLATILITY = "volatility"
    MEAN_REVERSION = "mean_reversion"
    HEDGE = "hedge"
    FACTOR = "factor"
