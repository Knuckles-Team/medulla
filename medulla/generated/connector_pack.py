# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Generated ConnectorPack nested wire DTOs."""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field, model_validator

from ._shared import (
    AgentLibraryMutationContext,
    BoundedVec_string_64,
    DeclaredLatency,
    Digest256,
    McpCatalogSnapshotBinding,
    MeasuredFact_ShellProficiency,
    MeasuredFact_StoppingBehaviour,
    ModelInputCapabilities,
    ModelInputMediaType,
    Nonce,
    ObservationRef,
    ReasoningControls,
    ShellProficiency,
    StoppingBehaviour,
    ToolFactDeclarer,
    ToolSideEffects,
)

CONNECTOR_PACK_SCHEMA_VERSION = 3


class ConnectorPackBindRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    context: AgentLibraryMutationContext
    importer: str


class ConnectorPackImportRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    allow_mass_withdrawal: bool | None = None
    context: AgentLibraryMutationContext
    expected_head: PackHeadRef | None = None
    index: ConnectorPackIndex


class ConnectorPackIndex(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    archive: PackArchiveRef
    catalog: McpCatalogSnapshotBinding
    connector: str
    pages: list[PackEntryPage]
    pack_digest: Digest256
    producer: PackProducer
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    server: PackEntry
    server_package_version: str
    target_vocabulary: list[str] = Field(default_factory=list)


class ConnectorPackOpStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["status"]
    request: ConnectorPackStatusRequest


class ConnectorPackOpImport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["import"]
    request: ConnectorPackImportRequest


class ConnectorPackOpApproveSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["approve_source"]
    request: ConnectorPackSourceApprovalRequest


class ConnectorPackOpBind(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["bind"]
    request: ConnectorPackBindRequest


class ConnectorPackOpUnbind(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["unbind"]
    request: ConnectorPackUnbindRequest


class ConnectorPackOpRetire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["retire"]
    request: ConnectorPackRetireRequest


class ConnectorPackOpReproject(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["reproject"]
    request: ConnectorPackReprojectRequest


class ConnectorPackOpReconcileBodies(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["reconcile_bodies"]
    request: ConnectorPackReconcileRequest


class ConnectorPackOpReconcileCatalog(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["reconcile_catalog"]
    request: McpCatalogReconcileRequest


class ConnectorPackOpAttestSelfServedCatalog(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["attest_self_served_catalog"]
    request: McpSelfServedCatalogAttestRequest


class ConnectorPackOpOverview(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["overview"]
    request: ConnectorPackOverviewRequest


class ConnectorPackOpDescribe(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["describe"]
    request: ConnectorPackDescribeRequest


class ConnectorPackOpCatalogAuthorityStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["catalog_authority_status"]
    request: McpCatalogAuthorityStatusRequest


class ConnectorPackOpCatalogOwnerPrincipal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["catalog_owner_principal"]
    request: McpCatalogAuthorityStatusRequest


class ConnectorPackOpCatalogBindingStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["catalog_binding_status"]
    request: McpCatalogAuthorityStatusRequest


class ConnectorPackOpCatalogRequestOwnerPrincipal(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["catalog_request_owner_principal"]
    request: McpCatalogAuthorityStatusRequest


class ConnectorPackOpCatalogReconciliationReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["catalog_reconciliation_receipt"]
    request: McpCatalogReconciliationReceiptRequest


class ConnectorPackOpConformanceEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["conformance_evidence"]
    request: ConnectorPackConformanceEvidenceRequest


class ConnectorPackOpRevokeConformanceEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    op: Literal["revoke_conformance_evidence"]
    request: ConnectorPackRevokeEvidenceRequest


ConnectorPackOp = Annotated[
    ConnectorPackOpStatus
    | ConnectorPackOpImport
    | ConnectorPackOpApproveSource
    | ConnectorPackOpBind
    | ConnectorPackOpUnbind
    | ConnectorPackOpRetire
    | ConnectorPackOpReproject
    | ConnectorPackOpReconcileBodies
    | ConnectorPackOpReconcileCatalog
    | ConnectorPackOpAttestSelfServedCatalog
    | ConnectorPackOpDescribe
    | ConnectorPackOpOverview
    | ConnectorPackOpCatalogAuthorityStatus
    | ConnectorPackOpCatalogOwnerPrincipal
    | ConnectorPackOpCatalogBindingStatus
    | ConnectorPackOpCatalogRequestOwnerPrincipal
    | ConnectorPackOpCatalogReconciliationReceipt
    | ConnectorPackOpConformanceEvidence
    | ConnectorPackOpRevokeConformanceEvidence,
    Field(discriminator="op"),
]


class ConnectorPackOverviewRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    after: str | None = None
    limit: Annotated[int, Field(ge=0, le=4294967295)] | None = None
    tenant_id: str


class PackCatalogProgress(str, Enum):
    UNDESCRIBED = "undescribed"
    WAITING = "waiting"
    WRITTEN = "written"
    WITHDRAWN = "withdrawn"


class RedactedTexts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    count: Annotated[int, Field(ge=0)] = 0
    names: list[str] = Field(default_factory=list)


class RefusedClass(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_: str = Field(alias="class")
    held_by: str


class RefusedClasses(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    count: Annotated[int, Field(ge=0)] = 0
    classes: list[RefusedClass] = Field(default_factory=list)


class HeldPack(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approved: bool
    binding_revision: Annotated[int, Field(ge=0)]
    catalog: PackCatalogProgress
    content_digest: Digest256
    evidence_digest: Digest256 | None = None
    failed_attempt: str | None = None
    failed_detail: str | None = None
    next_attempt_ms: int | None = None
    pack_digest: Digest256
    projection: PackProjectionState
    redacted: RedactedTexts = Field(default_factory=RedactedTexts)
    refused_classes: RefusedClasses = Field(default_factory=RefusedClasses)
    server_package_version: str


class ConnectorPackOverviewRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    held: HeldPack | None = None
    look_alikes: list[str] = Field(default_factory=list)


class ConnectorPackOverview(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connectors: list[ConnectorPackOverviewRow]
    next: str | None = None
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str


class StatedEffect(str, Enum):
    READ = "read"
    WRITE = "write"
    DESTROY = "destroy"


class ToolDifference(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    effect: StatedEffect | None = None
    served: bool
    tool: str


class AdmissionReceiptHead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admitted_at_ms: Annotated[int, Field(ge=0)]
    evidence_digest: Digest256
    receipt_id: str


class ConnectorStatement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    differences: list[ToolDifference] = Field(default_factory=list)
    owner: str | None = None
    pack_digest: Digest256
    receipt: AdmissionReceiptHead
    server_version: str


class ConnectorPackDescribeRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context: AgentLibraryMutationContext
    graph: str
    statements: list[ConnectorStatement]


class PackAgreement(str, Enum):
    MATCHES = "matches"
    DIFFERS_FROM_PACK = "differs_from_pack"


class StatementOutcomeAccepted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agreement: PackAgreement
    connector: str
    outcome: Literal["accepted"]
    pack_digest: Digest256


class StatementOutcomeRefused(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: str
    connector: str
    detail: str
    outcome: Literal["refused"]


StatementOutcome = Annotated[
    StatementOutcomeAccepted | StatementOutcomeRefused,
    Field(discriminator="outcome"),
]


class ConnectorPackDescribeResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcomes: list[StatementOutcome]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str


class ConformanceEvidenceState(str, Enum):
    ACTIVE = "active"
    REVOKED = "revoked"


class ConformanceEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    expires_at: Annotated[int, Field(ge=0)]
    issued_at: Annotated[int, Field(ge=0)]
    pack_digest: Digest256
    revision: Annotated[int, Field(ge=0)]
    revoked_at: Annotated[int, Field(ge=0)] | None = None
    state: ConformanceEvidenceState
    tenant_id: str
    tool_fingerprints: dict[str, Digest256]


class ConnectorPackConformanceEvidenceRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    tenant_id: str


class ConnectorPackRevokeEvidenceRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    context: AgentLibraryMutationContext


class ConnectorPackReconcileRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context: AgentLibraryMutationContext


class ConnectorPackReprojectRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    context: AgentLibraryMutationContext


class ConnectorPackRetireRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    context: AgentLibraryMutationContext
    uri_pages: list[PackUriPage]


class ConnectorPackSourceApprovalRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    context: AgentLibraryMutationContext
    contract_digest: Digest256
    contract_iri: str
    expected_head: PackHeadRef
    resource_uri: str


class ReleaseStatus(str, Enum):
    PENDING = "pending"
    ACTIVE = "active"
    SUPERSEDED = "superseded"
    REJECTED = "rejected"


class HeldPackRelease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    change_request: ChangeRequestRef
    contract_digest: str
    reason: str | None = None
    status: ReleaseStatus
    superseded_by: str | None = None
    version: str


class ConnectorPackStatus(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    head: PackHeadView | None = None
    held_releases: list[HeldPackRelease] = Field(default_factory=list)
    importer: str | None = None
    last_receipt: PackImportReceipt | None = None
    members: PackMemberCounts
    projection: PackProjectionState
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str
    warnings: BoundedVec_PackWarning_256


class ConnectorPackStatusRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    full: bool = False
    tenant_id: str


class ConnectorPackUnbindRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    context: AgentLibraryMutationContext


class DeclaredCost(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    currency: str
    input_per_mtok_micros: Annotated[int, Field(ge=0)] | None = None
    output_per_mtok_micros: Annotated[int, Field(ge=0)] | None = None
    per_call_micros: Annotated[int, Field(ge=0)] | None = None


class McpCatalogAuthorityStatusRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    server_name: str
    tenant_id: str


class McpCatalogReconciliationReceiptRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    tenant_id: str


class McpCatalogReconciliationReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    acknowledged_families: list[str]
    catalog_generation: Annotated[int, Field(ge=0)]
    issued_at_ms: Annotated[int, Field(ge=0)]
    snapshot_digest: Digest256
    tenant_id: str


class McpCatalogReconcileRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    child_connection_generation: Annotated[int, Field(ge=0)]
    child_id: str
    component_digest: Digest256
    component_id: str
    component_revision: Annotated[int, Field(ge=0)]
    context: AgentLibraryMutationContext
    discovery_tenant: str
    expected_catalog_generation: Annotated[int, Field(ge=0)] | None = None
    four_family_digest: Digest256
    local_catalog_epoch: Annotated[int, Field(ge=0)]
    registration_config_digest: Digest256
    registry_digest: Digest256
    registry_revision: Annotated[int, Field(ge=0)]
    server_name: str


class McpSelfServedCatalogAttestRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    context: AgentLibraryMutationContext
    expected_catalog_generation: Annotated[int, Field(ge=0)] | None = None
    four_family_digest: Digest256
    registration_config_digest: Digest256
    registry_digest: Digest256
    registry_revision: Annotated[int, Field(ge=0)]
    server_entry_digest: Digest256
    server_name: str


class PackEntryOrigin(str, Enum):
    STATED = "stated"
    LISTED_BY_RELEASE = "listed_by_release"


class PackAnnotations(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    contract_version: str | None = None
    cost: DeclaredCost | None = None
    declared_by: ToolFactDeclarer | None = None
    destructive_hint: bool | None = None
    idempotent_hint: bool | None = None
    latency_declared: DeclaredLatency | None = None
    modalities_in: BoundedVec_string_64 = Field(default_factory=list)
    modalities_out: BoundedVec_string_64 = Field(default_factory=list)
    model: PackModelFacts | None = None
    open_world_hint: bool | None = None
    origin: PackEntryOrigin | None = None
    prompt_role: PackPromptRole | None = None
    provides: BoundedVec_string_64 = Field(default_factory=list)
    read_only_hint: bool | None = None
    required_scopes: BoundedVec_string_64 = Field(default_factory=list)
    requires_capabilities: BoundedVec_string_64 = Field(default_factory=list)
    schema_tokens: Annotated[int, Field(ge=0)] | None = None
    sdk_contract_pin: str | None = None
    side_effects: ToolSideEffects | None = None
    tool_mode: PackToolMode | None = None


class PackArchiveRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blob_digest: str
    length: Annotated[int, Field(ge=0)]
    sha256: Digest256


class PackDispositionCounts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    published: Annotated[int, Field(ge=0)]
    republished: Annotated[int, Field(ge=0)]
    revised: Annotated[int, Field(ge=0)]
    unchanged: Annotated[int, Field(ge=0)]
    withdrawn: Annotated[int, Field(ge=0)]


class PackEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    annotations: PackAnnotations | None = None
    body: PackSection
    input_schema: PackSection | None = None
    kind: PackEntryKind
    media_type: str
    name: str
    output_schema: PackSection | None = None
    references: BoundedVec_PackRef_64 = Field(default_factory=list)
    uri: str


class PackEntryKind(str, Enum):
    MCP_SERVER = "mcp_server"
    TOOL = "tool"
    SKILL = "skill"
    PROMPT = "prompt"
    RESOURCE = "resource"
    RESOURCE_TEMPLATE = "resource_template"
    ONTOLOGY = "ontology"
    SHAPES = "shapes"
    MODEL_PROFILE = "model_profile"
    A2A_CARD = "a2a_card"
    SKILL_FILE = "skill_file"
    CROSSWALK = "crosswalk"
    CONCEPT_PATH = "concept_path"
    EXTERNAL_SCHEMA = "external_schema"
    SEED_PART = "seed_part"


class PackHeadRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_revision: Annotated[int, Field(ge=0)]
    pack_digest: Digest256


class PackHeadView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_revision: Annotated[int, Field(ge=0)]
    catalog: McpCatalogSnapshotBinding
    committed_at_ms: Annotated[int, Field(ge=0)]
    content_digest: Digest256
    pack_digest: Digest256
    record_id: str
    server_contract_version: str | None = None
    server_package_version: str
    visible_record_id: str | None = None


class SeedPartOutcome(str, Enum):
    INSERTED = "inserted"
    REPLACED = "replaced"
    UNCHANGED = "unchanged"


class SeedImportReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    content_digest: Digest256
    graph_revision: str
    outcomes: dict[str, SeedPartOutcome]


class ConformanceReport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    checked_rules: list[str]
    violations: list[str]


class ChangeRequestRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    proposed_digest: str
    target: str


class PackReleaseEvidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    break_count: Annotated[int, Field(ge=0)]
    change_request: ChangeRequestRef | None = None
    contract_digest: str
    previous_contract_digest: str | None = None


class PackImportReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str
    binding_revision: Annotated[int, Field(ge=0)]
    catalog: McpCatalogSnapshotBinding
    committed_version: Annotated[int, Field(ge=0)]
    conformance: ConformanceReport | None = None
    connector: str
    content_digest: Digest256
    counts: PackDispositionCounts
    object_model_shape_digest: Digest256 | None = None
    pack_digest: Digest256
    previous_pack_digest: Digest256 | None = None
    projection: PackProjectionState
    proof_justifications: list[PackProofJustification] = Field(default_factory=list)
    record_id: str
    release: PackReleaseEvidence | None = None
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    seed: SeedImportReceipt | None = None
    tenant_id: str
    warnings: BoundedVec_PackWarning_256


class PackImportResultImported(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    receipt: PackImportReceipt
    result: Literal["imported"]


class PackImportResultUnchanged(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_revision: Annotated[int, Field(ge=0)]
    pack_digest: Digest256
    result: Literal["unchanged"]


class PackImportResultRejected(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    budget_exhausted: bool
    held: PackReleaseEvidence | None = None
    pack_digest: Digest256 | None = None
    result: Literal["rejected"]
    violations: BoundedVec_PackViolation_256


PackImportResult = Annotated[
    PackImportResultImported | PackImportResultUnchanged | PackImportResultRejected,
    Field(discriminator="result"),
]


class PackMemberCounts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    published: Annotated[int, Field(ge=0)]
    retired: Annotated[int, Field(ge=0)]
    withdrawn: Annotated[int, Field(ge=0)]


class PackModelFacts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_window_tokens: Annotated[int, Field(ge=0)]
    input_capabilities: ModelInputCapabilities | None = None
    max_output_tokens: Annotated[int, Field(ge=0)]
    model_identity: str
    provider: str
    reasoning_controls: ReasoningControls | None = None
    shell_proficiency: MeasuredFact_ShellProficiency | None = None
    stopping_behaviour: MeasuredFact_StoppingBehaviour | None = None
    supports_structured_output: bool | None = None
    supports_tools: bool | None = None
    supports_vision: bool | None = None


class PackProducer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    version: str


class PackProofJustification(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    claim_iri: str
    theorem_digest: str
    toolchain_digest: str


class PackProjectionStateNone(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    projection: Literal["none"]


class PackProjectionStatePending(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    projection: Literal["pending"]


class PackProjectionStateApplied(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    graph_version: Annotated[int, Field(ge=0)]
    projection: Literal["applied"]


class PackProjectionStateFailed(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: str
    detail: str | None = None
    projection: Literal["failed"]


PackProjectionState = Annotated[
    PackProjectionStateNone
    | PackProjectionStatePending
    | PackProjectionStateApplied
    | PackProjectionStateFailed,
    Field(discriminator="projection"),
]


class PackPromptRole(str, Enum):
    SYSTEM = "system"
    TASK = "task"
    TEMPLATE = "template"


class PackRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: PackEntryKind
    uri: str


class PackChunk(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    length: Annotated[int, Field(ge=0)]
    sha256: Digest256


class PackEntryPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: BoundedVec_PackEntry_1024
    position: Annotated[int, Field(ge=0, le=4294967295)]
    previous_page_digest: Digest256


class PackUriPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entries: BoundedVec_string_1024
    position: Annotated[int, Field(ge=0, le=4294967295)]
    previous_page_digest: Digest256


class PackSection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    chunks: list[PackChunk] = Field(default_factory=list)
    length: Annotated[int, Field(ge=0)]
    offset: Annotated[int, Field(ge=0)]
    sha256: Digest256


class PackToolMode(str, Enum):
    CONDENSED = "condensed"
    VERBOSE = "verbose"


class PackViolation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: PackViolationCode
    detail: str
    uri: str | None = None
    # The code as the engine sent it, set only when it is not a known member
    # (then `code` is `PackViolationCode.UNKNOWN`).
    raw_code: str | None = None

    @model_validator(mode="before")
    @classmethod
    def _keep_unknown_code(cls, value: Any) -> Any:
        if isinstance(value, dict):
            code = value.get("code")
            if isinstance(code, str) and code not in _KNOWN_VIOLATION_CODES():
                return {**value, "code": PackViolationCode.UNKNOWN, "raw_code": code}
        return value


def _KNOWN_VIOLATION_CODES() -> frozenset[str]:
    return frozenset(c.value for c in PackViolationCode)


class PackViolationCode(str, Enum):
    MALFORMED_INDEX = "MALFORMED_INDEX"
    UNKNOWN_ENTRY_KIND = "UNKNOWN_ENTRY_KIND"
    PACK_TOO_LARGE = "PACK_TOO_LARGE"
    ARCHIVE_MISSING = "ARCHIVE_MISSING"
    ARCHIVE_DIGEST_MISMATCH = "ARCHIVE_DIGEST_MISMATCH"
    MALFORMED_SECTIONS = "MALFORMED_SECTIONS"
    PACK_DIGEST_MISMATCH = "PACK_DIGEST_MISMATCH"
    DUPLICATE_COMPONENT_ID = "DUPLICATE_COMPONENT_ID"
    FORBIDDEN_ENTRY_KIND = "FORBIDDEN_ENTRY_KIND"
    MALFORMED_BODY = "MALFORMED_BODY"
    MISSING_TOOL_SCHEMA = "MISSING_TOOL_SCHEMA"
    UNKNOWN_CAPABILITY_IRI = "UNKNOWN_CAPABILITY_IRI"
    INVALID_ANNOTATION = "INVALID_ANNOTATION"
    INVALID_FACTS = "INVALID_FACTS"
    ONTOLOGY_INVALID = "ONTOLOGY_INVALID"
    SHAPES_INVALID = "SHAPES_INVALID"
    ONTOLOGY_INCONSISTENT = "ONTOLOGY_INCONSISTENT"
    VALIDATION_BUDGET_EXCEEDED = "VALIDATION_BUDGET_EXCEEDED"
    SHACL_VIOLATION = "SHACL_VIOLATION"
    UNRESOLVED_REFERENCE = "UNRESOLVED_REFERENCE"
    REFERENCE_CYCLE = "REFERENCE_CYCLE"
    INVALID_COMPONENT = "INVALID_COMPONENT"
    IMPORTER_MISMATCH = "IMPORTER_MISMATCH"
    PACK_MASS_WITHDRAWAL = "PACK_MASS_WITHDRAWAL"
    RETIRED_ENTRY_RETURNED = "RETIRED_ENTRY_RETURNED"
    ONTOLOGY_ORPHAN = "ONTOLOGY_ORPHAN"
    ONTOLOGY_PACK_IMPORTS_CORE = "ONTOLOGY_PACK_IMPORTS_CORE"
    SKILL_GRAPH_LAYER_IRI_MISMATCH = "SKILL_GRAPH_LAYER_IRI_MISMATCH"
    SKILL_GRAPH_LAYER_WITHOUT_GRAPH = "SKILL_GRAPH_LAYER_WITHOUT_GRAPH"
    CROSSWALK_SOURCE_UNKNOWN = "CROSSWALK_SOURCE_UNKNOWN"
    CROSSWALK_SOURCE_OUT_OF_SCOPE = "CROSSWALK_SOURCE_OUT_OF_SCOPE"
    CROSSWALK_TARGET_UNKNOWN = "CROSSWALK_TARGET_UNKNOWN"
    CROSSWALK_CONFLICT = "CROSSWALK_CONFLICT"
    CROSSWALK_CATEGORY_CONFLICT = "CROSSWALK_CATEGORY_CONFLICT"
    CROSSWALK_LIMIT_EXCEEDED = "CROSSWALK_LIMIT_EXCEEDED"
    CROSSWALK_REVISION_MISMATCH = "CROSSWALK_REVISION_MISMATCH"
    CROSSWALK_EVIDENCE_INVALID = "CROSSWALK_EVIDENCE_INVALID"
    CONCEPT_PATH_MALFORMED = "CONCEPT_PATH_MALFORMED"
    CONCEPT_PATH_DUPLICATE_ALIAS = "CONCEPT_PATH_DUPLICATE_ALIAS"
    CONCEPT_PATH_PARENT_CONFLICT = "CONCEPT_PATH_PARENT_CONFLICT"
    CONCEPT_PATH_IRI_CONFLICT = "CONCEPT_PATH_IRI_CONFLICT"
    CONCEPT_PATH_STALE_REVISION = "CONCEPT_PATH_STALE_REVISION"
    NUTRIENT_ID_UNMAPPED = "NUTRIENT_ID_UNMAPPED"
    CONTRACT_SHACL_VIOLATION = "CONTRACT_SHACL_VIOLATION"
    ONTOLOGY_CORE_CONFLICT = "ONTOLOGY_CORE_CONFLICT"
    PROMPT_BLUEPRINT_INVALID = "PROMPT_BLUEPRINT_INVALID"
    EXTERNAL_KIND_UNSUPPORTED = "EXTERNAL_KIND_UNSUPPORTED"
    EXTERNAL_TERM_DUPLICATE = "EXTERNAL_TERM_DUPLICATE"
    EXTERNAL_KIND_MISMATCH = "EXTERNAL_KIND_MISMATCH"
    EXTERNAL_MAPPING_STALE = "EXTERNAL_MAPPING_STALE"
    EXTERNAL_SOURCE_OUT_OF_SCOPE = "EXTERNAL_SOURCE_OUT_OF_SCOPE"
    EXTERNAL_REPORT_FORGED = "EXTERNAL_REPORT_FORGED"
    CONTRACT_BREAK_PENDING = "CONTRACT_BREAK_PENDING"
    CONTRACT_BREAK_REJECTED = "CONTRACT_BREAK_REJECTED"
    CLASS_IN_USE = "CLASS_IN_USE"
    PACK_SCHEMA_INCOMPATIBLE = "PACK_SCHEMA_INCOMPATIBLE"
    PACK_PLAN_STALE = "PACK_PLAN_STALE"
    OBJECT_MODEL_INVALID = "OBJECT_MODEL_INVALID"
    INTERFACE_UNIMPLEMENTED = "INTERFACE_UNIMPLEMENTED"
    SEED_TOO_LARGE = "SEED_TOO_LARGE"
    SEED_BULK_DATA = "SEED_BULK_DATA"
    SEED_SHACL_VIOLATION = "SEED_SHACL_VIOLATION"
    SEED_DIGEST_MISMATCH = "SEED_DIGEST_MISMATCH"
    SEED_INVALID = "SEED_INVALID"
    # Client-only fallback for a code this client does not know; the raw
    # code is kept in `PackViolation.raw_code`. Not an engine code.
    UNKNOWN = "UNKNOWN"


class PackWarning(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: PackWarningCode
    detail: str
    uri: str | None = None


class PackWarningCode(str, Enum):
    EMPTY_DESCRIPTION = "EMPTY_DESCRIPTION"
    UNRESOLVED_CAPABILITY_IRI = "UNRESOLVED_CAPABILITY_IRI"
    DUPLICATE_SHAPE_IRI = "DUPLICATE_SHAPE_IRI"
    UNDECODABLE_RECORD_REPLACED = "UNDECODABLE_RECORD_REPLACED"
    EXTERNAL_TERM_UNMAPPED = "EXTERNAL_TERM_UNMAPPED"
    PROOF_DIGEST_MISMATCH = "PROOF_DIGEST_MISMATCH"
    PROOF_NOT_PROVEN = "PROOF_NOT_PROVEN"
    PROVER_UNAVAILABLE = "PROVER_UNAVAILABLE"
    PROVER_BUDGET_EXCEEDED = "PROVER_BUDGET_EXCEEDED"
    PROMPT_NAME_MISSING = "PROMPT_NAME_MISSING"
    TEMPLATE_NOT_DERIVED = "TEMPLATE_NOT_DERIVED"
    TEMPLATE_BLOCKED = "TEMPLATE_BLOCKED"
    TEMPLATE_TIGHTENED = "TEMPLATE_TIGHTENED"


class PackWriteErrorCode(str, Enum):
    PACK_HEAD_CONFLICT = "PACK_HEAD_CONFLICT"
    PACK_PLAN_STALE = "PACK_PLAN_STALE"
    BODY_MISSING = "BODY_MISSING"
    RESERVED_COMPONENT_ID = "RESERVED_COMPONENT_ID"
    IDEMPOTENCY_CONFLICT = "IDEMPOTENCY_CONFLICT"
    SOURCE_REGISTRATION_NOT_FOUND = "SOURCE_REGISTRATION_NOT_FOUND"
    SOURCE_CONTRACT_MISMATCH = "SOURCE_CONTRACT_MISMATCH"
    CONNECTOR_PACK_IMPORTER_UNRESOLVED = "CONNECTOR_PACK_IMPORTER_UNRESOLVED"
    PACK_DIGEST_MISMATCH = "PACK_DIGEST_MISMATCH"
    PACK_NOT_APPROVED = "PACK_NOT_APPROVED"
    EFFECT_LOOSER_THAN_PACK = "EFFECT_LOOSER_THAN_PACK"
    EMPTY_EVIDENCE = "EMPTY_EVIDENCE"
    MCP_REGISTRATION_STALE = "MCP_REGISTRATION_STALE"
    MCP_REGISTRATION_CONFIG_CHANGED = "MCP_REGISTRATION_CONFIG_CHANGED"


BoundedVec_PackEntry_1024 = Annotated[list[PackEntry], Field(max_length=1024)]


BoundedVec_PackRef_64 = Annotated[list[PackRef], Field(max_length=64)]


BoundedVec_PackViolation_256 = Annotated[list[PackViolation], Field(max_length=256)]


BoundedVec_PackWarning_256 = Annotated[list[PackWarning], Field(max_length=256)]


BoundedVec_string_1024 = Annotated[list[str], Field(max_length=1024)]

ConnectorPackBindRequest.model_rebuild()

ConnectorPackImportRequest.model_rebuild()

ConnectorPackIndex.model_rebuild()

ConnectorPackOpStatus.model_rebuild()

ConnectorPackOpImport.model_rebuild()

ConnectorPackOpApproveSource.model_rebuild()

ConnectorPackOpBind.model_rebuild()

ConnectorPackOpUnbind.model_rebuild()

ConnectorPackOpRetire.model_rebuild()

ConnectorPackOpReproject.model_rebuild()

ConnectorPackOpReconcileBodies.model_rebuild()

ConnectorPackOpReconcileCatalog.model_rebuild()

ConnectorPackOpAttestSelfServedCatalog.model_rebuild()

ConnectorPackOpCatalogAuthorityStatus.model_rebuild()

ConnectorPackOpCatalogOwnerPrincipal.model_rebuild()

ConnectorPackOpCatalogBindingStatus.model_rebuild()

ConnectorPackOpCatalogRequestOwnerPrincipal.model_rebuild()

ConnectorPackOpCatalogReconciliationReceipt.model_rebuild()

ConnectorPackOpConformanceEvidence.model_rebuild()

ConnectorPackOpRevokeConformanceEvidence.model_rebuild()

ConformanceEvidence.model_rebuild()

ConnectorPackConformanceEvidenceRequest.model_rebuild()

ConnectorPackRevokeEvidenceRequest.model_rebuild()

ConnectorPackReconcileRequest.model_rebuild()

ConnectorPackReprojectRequest.model_rebuild()

ConnectorPackRetireRequest.model_rebuild()

ConnectorPackSourceApprovalRequest.model_rebuild()

ConnectorPackStatus.model_rebuild()

ConnectorPackStatusRequest.model_rebuild()

ConnectorPackUnbindRequest.model_rebuild()

DeclaredCost.model_rebuild()

McpCatalogAuthorityStatusRequest.model_rebuild()

McpCatalogReconciliationReceiptRequest.model_rebuild()

McpCatalogReconciliationReceipt.model_rebuild()

McpCatalogReconcileRequest.model_rebuild()

McpSelfServedCatalogAttestRequest.model_rebuild()

AdmissionReceiptHead.model_rebuild()

ConnectorPackDescribeRequest.model_rebuild()

ConnectorPackDescribeResult.model_rebuild()

ConnectorPackOpDescribe.model_rebuild()

ConnectorPackOpOverview.model_rebuild()

ConnectorPackOverview.model_rebuild()

ConnectorPackOverviewRequest.model_rebuild()

ConnectorPackOverviewRow.model_rebuild()

HeldPack.model_rebuild()

RedactedTexts.model_rebuild()
RefusedClass.model_rebuild()
RefusedClasses.model_rebuild()

ConnectorStatement.model_rebuild()

StatementOutcomeAccepted.model_rebuild()

StatementOutcomeRefused.model_rebuild()

ToolDifference.model_rebuild()

PackAnnotations.model_rebuild()

PackArchiveRef.model_rebuild()

PackDispositionCounts.model_rebuild()

PackEntry.model_rebuild()

PackHeadRef.model_rebuild()

PackHeadView.model_rebuild()

SeedImportReceipt.model_rebuild()

PackImportReceipt.model_rebuild()

PackImportResultImported.model_rebuild()

PackImportResultUnchanged.model_rebuild()

PackImportResultRejected.model_rebuild()

PackMemberCounts.model_rebuild()

PackModelFacts.model_rebuild()

PackProducer.model_rebuild()

PackProjectionStateNone.model_rebuild()

PackProjectionStatePending.model_rebuild()

PackProjectionStateApplied.model_rebuild()

PackProjectionStateFailed.model_rebuild()

PackRef.model_rebuild()

PackEntryPage.model_rebuild()

PackSection.model_rebuild()

PackUriPage.model_rebuild()

PackViolation.model_rebuild()

PackWarning.model_rebuild()


__all__ = [
    "AgentLibraryMutationContext",
    "BoundedVec_PackEntry_1024",
    "BoundedVec_PackRef_64",
    "BoundedVec_PackViolation_256",
    "BoundedVec_PackWarning_256",
    "BoundedVec_string_64",
    "BoundedVec_string_1024",
    "ConnectorPackBindRequest",
    "ConnectorPackImportRequest",
    "ConnectorPackIndex",
    "ConnectorPackOp",
    "ConnectorPackOpApproveSource",
    "ConnectorPackOpAttestSelfServedCatalog",
    "ConnectorPackOpBind",
    "ConnectorPackOpCatalogAuthorityStatus",
    "ConnectorPackOpCatalogBindingStatus",
    "ConnectorPackOpCatalogOwnerPrincipal",
    "ConnectorPackOpCatalogReconciliationReceipt",
    "ConnectorPackOpCatalogRequestOwnerPrincipal",
    "ConnectorPackOpConformanceEvidence",
    "ConnectorPackOpRevokeConformanceEvidence",
    "ConformanceEvidence",
    "ConformanceEvidenceState",
    "ConnectorPackConformanceEvidenceRequest",
    "ConnectorPackRevokeEvidenceRequest",
    "ConnectorPackOpImport",
    "ConnectorPackOpReconcileBodies",
    "ConnectorPackOpReconcileCatalog",
    "ConnectorPackOpReproject",
    "ConnectorPackOpRetire",
    "ConnectorPackOpStatus",
    "ConnectorPackOpUnbind",
    "ConnectorPackReconcileRequest",
    "ConnectorPackReprojectRequest",
    "ConnectorPackRetireRequest",
    "ConnectorPackSourceApprovalRequest",
    "ConnectorPackStatus",
    "ConnectorPackStatusRequest",
    "ConnectorPackUnbindRequest",
    "DeclaredCost",
    "DeclaredLatency",
    "Digest256",
    "McpCatalogAuthorityStatusRequest",
    "McpCatalogReconcileRequest",
    "McpCatalogReconciliationReceipt",
    "McpCatalogReconciliationReceiptRequest",
    "McpCatalogSnapshotBinding",
    "McpSelfServedCatalogAttestRequest",
    "MeasuredFact_ShellProficiency",
    "MeasuredFact_StoppingBehaviour",
    "ModelInputCapabilities",
    "ModelInputMediaType",
    "Nonce",
    "ObservationRef",
    "PackAnnotations",
    "PackEntryOrigin",
    "PackArchiveRef",
    "PackDispositionCounts",
    "PackEntry",
    "PackEntryKind",
    "PackHeadRef",
    "PackHeadView",
    "ConformanceReport",
    "ChangeRequestRef",
    "PackReleaseEvidence",
    "PackImportReceipt",
    "ReasoningControls",
    "SeedImportReceipt",
    "SeedPartOutcome",
    "PackImportResult",
    "PackImportResultImported",
    "PackImportResultRejected",
    "PackImportResultUnchanged",
    "PackMemberCounts",
    "PackModelFacts",
    "PackProducer",
    "PackProofJustification",
    "PackProjectionState",
    "PackProjectionStateApplied",
    "PackProjectionStateFailed",
    "PackProjectionStateNone",
    "PackProjectionStatePending",
    "PackPromptRole",
    "PackRef",
    "PackChunk",
    "PackEntryPage",
    "PackSection",
    "PackToolMode",
    "PackUriPage",
    "PackViolation",
    "PackViolationCode",
    "PackWarning",
    "PackWarningCode",
    "PackWriteErrorCode",
    "ShellProficiency",
    "StoppingBehaviour",
    "ToolFactDeclarer",
    "ToolSideEffects",
    "AdmissionReceiptHead",
    "ConnectorPackDescribeRequest",
    "ConnectorPackDescribeResult",
    "ConnectorPackOpDescribe",
    "ConnectorPackOpOverview",
    "ConnectorPackOverview",
    "ConnectorPackOverviewRequest",
    "ConnectorPackOverviewRow",
    "HeldPack",
    "RedactedTexts",
    "RefusedClass",
    "RefusedClasses",
    "PackCatalogProgress",
    "ConnectorStatement",
    "StatementOutcomeAccepted",
    "StatementOutcomeRefused",
    "ToolDifference",
    "PackAgreement",
    "StatedEffect",
    "StatementOutcome",
]
