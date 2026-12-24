# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Models: shared base 1.

A new class goes beside the class that uses it. When classes of two modules use it,
it goes into a ``shared_*`` module. ``tests/test_models_package.py`` checks both.
"""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field

from .._shared import Digest256
from ..connector_pack import PackHeadRef
from .shared_base_2 import Direction


def _eg_unique_items(value):
    if value is not None and len(set(value)) != len(value):
        raise ValueError("engine list items must be unique")
    return value


class AgentLibraryKind(str, Enum):
    AGENT = "agent"
    TOOL = "tool"
    SUGGESTION = "suggestion"


class ObserverKind(str, Enum):
    admission = "admission"
    release_gate = "release_gate"
    ci_gate = "ci_gate"
    alert = "alert"
    security_audit = "security_audit"
    remediation = "remediation"
    evolution_proposal = "evolution_proposal"
    a2a_handoff = "a2a_handoff"
    sandbox = "sandbox"
    query = "query"
    decision = "decision"


class CodeRelation(str, Enum):
    CONTAINS = "Contains"
    CALLS = "Calls"
    DEPENDS_ON = "DependsOn"


class ConnectorPackSourceApprovalResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str
    committed_version: Annotated[int, Field(ge=0)]
    connector: str
    contract_digest: Digest256
    head: PackHeadRef
    registration: PackSourceRegistration
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str


class ControlLeaseStatus(str, Enum):
    ACTIVE = "active"
    CONSUMED = "consumed"
    REVOKED = "revoked"
    EXPIRED = "expired"


class ControlLeaseView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decided_by: str | None = None
    expires_at_ms: Annotated[int, Field(ge=0)]
    grant: dict[str, Any]
    hard_expires_at_ms: Annotated[int, Field(ge=0)]
    host_start_provenance: HostStartProvenance | None = None
    issued_at_ms: Annotated[int, Field(ge=0)]
    kind: str
    lease_id: str
    revision: Annotated[int, Field(ge=0)]
    status: ControlLeaseStatus
    updated_at_ms: Annotated[int, Field(ge=0)]


class CursorPositionSequence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["sequence"]
    value: Annotated[int, Field(ge=0)]


class CursorPositionTimestampMillis(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["timestamp_millis"]
    value: int


class CursorPositionOpaque(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: Literal["opaque"]
    value: CursorPositionOpaqueValue


CursorPosition = Annotated[
    CursorPositionSequence | CursorPositionTimestampMillis | CursorPositionOpaque,
    Field(discriminator="kind"),
]


class CursorPositionOpaqueValue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cursor_type: str
    value: str


class JudgeCalibration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    annotated_set_ref: str
    judge_ref: str
    kappa_ppm: Annotated[int, Field(ge=0)]
    n: Annotated[int, Field(ge=0)]


class LifecycleRecordKind(str, Enum):
    would_dispatch = "would_dispatch"
    scenario_run = "scenario_run"


class ModelRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dimension: Annotated[int, Field(ge=0)]
    id: str
    revision: str


class ProposalInput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    as_of_ms: int
    connector_operation: str | None = None
    external_id: str
    id: str
    risk_tier: RiskTier
    system_of_record: str


class RiskTier(str, Enum):
    LOW = "low"
    MEDIUM = "medium"
    HIGH = "high"


class DevelopmentLaneQuotaCharge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    global_count: Annotated[int, Field(ge=0)]
    global_observed_disk_bytes: Annotated[int, Field(ge=0)]
    global_predicted_disk_bytes: Annotated[int, Field(ge=0)]
    global_retained_disk_bytes: Annotated[int, Field(ge=0)]
    host_count: Annotated[int, Field(ge=0)]
    host_observed_disk_bytes: Annotated[int, Field(ge=0)]
    host_predicted_disk_bytes: Annotated[int, Field(ge=0)]
    host_retained_disk_bytes: Annotated[int, Field(ge=0)]
    owner_count: Annotated[int, Field(ge=0)]
    owner_observed_disk_bytes: Annotated[int, Field(ge=0)]
    owner_predicted_disk_bytes: Annotated[int, Field(ge=0)]
    owner_retained_disk_bytes: Annotated[int, Field(ge=0)]
    policy_revision: Annotated[int, Field(ge=0)]
    repository_count: Annotated[int, Field(ge=0)]
    repository_observed_disk_bytes: Annotated[int, Field(ge=0)]
    repository_predicted_disk_bytes: Annotated[int, Field(ge=0)]
    repository_retained_disk_bytes: Annotated[int, Field(ge=0)]
    revision: Annotated[int, Field(ge=0)]
    schema_version: DevelopmentLaneQuotaChargeSchemaVersion
    session_count: Annotated[int, Field(ge=0)]
    session_observed_disk_bytes: Annotated[int, Field(ge=0)]
    session_predicted_disk_bytes: Annotated[int, Field(ge=0)]
    session_retained_disk_bytes: Annotated[int, Field(ge=0)]
    tenant_count: Annotated[int, Field(ge=0)]
    tenant_observed_disk_bytes: Annotated[int, Field(ge=0)]
    tenant_predicted_disk_bytes: Annotated[int, Field(ge=0)]
    tenant_retained_disk_bytes: Annotated[int, Field(ge=0)]
    workspace_count: Annotated[int, Field(ge=0)]
    workspace_observed_disk_bytes: Annotated[int, Field(ge=0)]
    workspace_predicted_disk_bytes: Annotated[int, Field(ge=0)]
    workspace_retained_disk_bytes: Annotated[int, Field(ge=0)]


class DevelopmentLaneQuotaChargeSchemaVersion(str, Enum):
    V_1 = "1"


class ForeignReadExecutionRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    execution_id: Annotated[int, Field(ge=0)]
    query_digest: Digest256


class GapStatus(str, Enum):
    OPEN = "open"
    SPECIFIED = "specified"
    RESOLVED = "resolved"
    DEFERRED = "deferred"


class Grant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    action: RbacAction
    effect: GrantEffect
    resource: ResourceSelector
    role: str


class GrantEffect(str, Enum):
    ALLOW = "Allow"
    DENY = "Deny"


class GraphSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    direction: str | None = None
    limit: Annotated[int, Field(ge=0)] | None = None
    node_label: str
    relation: str | None = None


class HostStartProvenance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    issuer_ref: str
    schema_version: Annotated[int, Field(ge=0)]


class JobUsage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    run_s: Annotated[int, Field(ge=0)]
    tokens: Annotated[int, Field(ge=0)]


class JobReproducibilityManifest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm_ref: str
    environment_version: str
    implementation_version: str
    input_content_digest: str
    input_dataset_ref: str
    input_snapshot_version: Annotated[int, Field(ge=0)]
    params_digest: str
    policy_fingerprint: str
    read_snapshot_version: Annotated[int, Field(ge=0)] | None = None


class JobResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    calibration: JobResultCalibration | None = None
    content_digest: str
    counterexample_refs: list[str] = Field(default_factory=list)
    dataset_ref: str
    evidence_refs: list[str] = Field(default_factory=list)
    reproducibility: JobReproducibilityManifest
    rows: list[dict[str, Any]]
    schema_: list[JobResultColumn] = Field(..., alias="schema")
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    uncertainty: float | None = None
    usage: JobUsage | None = None


class JobResultColumn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    logical_type: str
    name: str
    nullable: bool


class FreshResult(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content_digest: str
    query_digest: str
    query_text: str
    refresh_id: str
    retrieved_at: Annotated[int, Field(ge=0)]
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    source_connection_iri: str
    url: str


class SkillCanary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    challenger_revision: str
    champion_revision: str
    skill_ref: str
    traffic_ppm: Annotated[int, Field(ge=0)]
    window_ms: Annotated[int, Field(ge=0)]


class FeedbackOutcome(str, Enum):
    OK = "ok"
    ERROR = "error"
    CORRECTION = "correction"


class FeedbackEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_id: str
    event_id: Annotated[str, Field(min_length=1, max_length=128)]
    event_time_ms: Annotated[int, Field(ge=0)]
    evidence_digests: Annotated[list[str], Field(max_length=64)]
    evidence_ids: Annotated[list[str], Field(max_length=64)]
    option_id: str
    outcome: FeedbackOutcome
    record_digest: str
    record_id: str
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    source_revision: Annotated[int, Field(ge=1)]


class OutboxPositionView(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    batch_id: str
    created_at_ms: Annotated[int, Field(ge=0)]
    ordinal: Annotated[int, Field(ge=0)]
    sequence: Annotated[int, Field(ge=0)]


class PackSourceApproval(str, Enum):
    HELD = "held"
    APPROVED = "approved"


class PackSourceKind(str, Enum):
    MCP_TOOL = "mcp_tool"
    HTTP_ENDPOINT = "http_endpoint"
    GRAPHQL_QUERY = "graphql_query"
    A2A_SKILL = "a2a_skill"
    VIRTUAL_GRAPH = "virtual_graph"


class PackSourceRegistration(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approval: PackSourceApproval | None = None
    class_iri: str
    connector: str
    contract_iri: str
    entity: str
    key_field: str
    operation: str
    resource_uri: str
    source_id: str
    source_kind: PackSourceKind


class PointerEvent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_ms: Annotated[int, Field(ge=0)]
    principal: str
    receipt_digest: str | None = None
    target: str | None = None
    transition: PointerTransition


class PointerTransition(str, Enum):
    ACTIVATED = "activated"
    ROLLED_BACK = "rolled_back"


class RbacAction(str, Enum):
    READ = "Read"
    WRITE = "Write"
    ADMIN = "Admin"


class ResourceRequirement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cpu_weight: Annotated[int, Field(ge=0)]
    disk_mib: Annotated[int, Field(ge=0)]
    memory_mib: Annotated[int, Field(ge=0)]
    process_slots: Annotated[int, Field(ge=0)]


class ResourceSelectorGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Graph: str


class ResourceSelectorLabel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Label: str


class ResourceSelectorPattern(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    Pattern: str


RevisionStage = Literal["draft", "evaluated", "published", "champion", "retired"]


class Role(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    name: str
    parents: list[str] = Field(default_factory=list)


class SemanticIndexOperation(str, Enum):
    SEMANTIC_BINDING_CREATE = "semantic_binding_create"
    SEMANTIC_BINDING_GET = "semantic_binding_get"
    SEMANTIC_BINDING_LIST = "semantic_binding_list"
    SEMANTIC_BINDING_REFRESH = "semantic_binding_refresh"
    SEMANTIC_BINDING_DISABLE = "semantic_binding_disable"
    SEMANTIC_BINDING_DROP = "semantic_binding_drop"
    SEMANTIC_SEARCH = "semantic_search"
    SEMANTIC_QUEUE_STATUS = "semantic_queue_status"


class SemanticQueueClass(str, Enum):
    FAST = "fast"
    MEDIUM = "medium"
    SLOW_HEAVY = "slow_heavy"


class TrendFlip(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bar_open: int
    bar_revision: Annotated[int, Field(ge=0)]
    effective_at: int
    event_id: str
    from_: Direction = Field(..., alias="from")
    key_digest: str
    line: int
    observed_at: int
    price: int
    to: Direction


class VectorSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    limit: Annotated[int, Field(ge=0)] | None = None
    node_label: str


class LatencyClass(str, Enum):
    INTERACTIVE = "interactive"
    ANALYTICAL = "analytical"


JobResultCalibration = Annotated[tuple[float, float], Field(min_length=2, max_length=2)]


ResourceSelector = (
    Literal["All"]
    | ResourceSelectorPattern
    | ResourceSelectorLabel
    | ResourceSelectorGraph
)


class ObserverRefParticipant(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    participant: str


ObserverRef = Literal["system"] | ObserverRefParticipant


class ProofVerdict(str, Enum):
    PASS = "pass"  # nosec B105 - verdict enum label, not a credential
    FAIL = "fail"


class ProofReceipt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_digest: Annotated[str, Field(min_length=64, max_length=64)]
    axioms: list[str]
    checker_id: Annotated[str, Field(min_length=1)]
    declaration: Annotated[str, Field(min_length=1)]
    has_sorry: bool
    toolchain_version: Annotated[str, Field(min_length=1)]
    verdict: ProofVerdict


class EvidenceChannel(str, Enum):
    OUTCOME = "outcome"
    OPTIMIZATION = "optimization"
    HEALTH = "health"
    PROCESS = "process"
    MINED = "mined"


class MemoryDocKind(str, Enum):
    NOTE = "note"
    SEARCH_STATE = "search_state"


class MemorySnapshotHead(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    content_digest: Digest256
    content_len: Annotated[int, Field(ge=0)]
    doc_id: DocId
    graph_incarnation: str
    parent_revision: Annotated[int, Field(ge=0)] | None = None
    provenance: SnapshotProvenance
    retain_until_ms: Annotated[int, Field(ge=0)] | None = None
    revision: Annotated[int, Field(ge=0)]
    doc_kind: MemoryDocKind | None = None


class SnapshotProvenance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor: str
    policy_digest: Digest256
    request_id: RequestId


DocId = str


ParamValue = bool | int | float | str


RequestId = str


class FlagKind(str, Enum):
    MISSING = "missing"
    WRONG = "wrong"


class FlagState(str, Enum):
    OPEN = "open"
    CURATED = "curated"
    DISMISSED = "dismissed"


class KnowledgeKind(str, Enum):
    SKILL = "skill"
    DOMAIN = "domain"
    DATA_ACCESS = "data_access"


class FrictionState(str, Enum):
    REPORTED = "reported"
    TRIAGED = "triaged"
    ROOT_CAUSED = "root_caused"
    FIXED = "fixed"
    EVALUATED = "evaluated"
    APPROVED = "approved"
    MEASURED = "measured"
    REGRESSION_CHECKED = "regression_checked"
    CLOSED = "closed"
    REJECTED = "rejected"


class IndexlessBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_cost_units: Annotated[int, Field(ge=0)]
    max_rows: Annotated[int, Field(ge=0)]
    max_visits: Annotated[int, Field(ge=0)]


class PathOp(str, Enum):
    ADD = "add"
    MODIFY = "modify"
    DELETE = "delete"
    RENAME = "rename"


class GitObjectFormat(str, Enum):
    SHA1 = "sha1"
    SHA256 = "sha256"


MemoryTier = Literal["working", "episodic", "procedural", "semantic"]


MemoryKind = Literal[
    "fact", "episode", "conversation_turn", "rule", "search_state", "session_note"
]


class MediaAttachment(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blob_digest: str
    byte_len: Annotated[int, Field(ge=0)]
    derivation_ids: list[str] = Field(default_factory=list)
    mime: str


class MemoryRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    access_count: Annotated[int, Field(ge=0)] = 0
    attachments: list[MediaAttachment] = Field(default_factory=list)
    expires_at_ms: int | None = None
    forgotten: bool = False
    importance: float = 0.0
    kind: MemoryKind
    last_access_ms: int = 0
    last_decay_ms: int = 0
    legal_hold: bool = False
    memory_id: str
    pattern_key: str | None = None
    provenance_key: str | None = None
    schema_version: Annotated[int, Field(ge=0)] = 1
    session_id: str | None = None
    speaker: str | None = None
    support_count: Annotated[int, Field(ge=0)] = 0
    tenant: str
    text: str
    tier: MemoryTier
    timestamp_ms: int = 0
    token_estimate: Annotated[int, Field(ge=0)] = 0
    topics: list[str] = Field(default_factory=list)


class ScopeRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scope_id: str


class Modality(str, Enum):
    TEXT = "text"
    IMAGE = "image"
    AUDIO = "audio"
    VIDEO = "video"


class ModalityBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    modality: Modality
    encoder: str


class EmbeddingSpaceRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    revision: str
    model_hash: str
    preprocessing_hash: str
    dimensions: Annotated[int, Field(ge=0)]
    normalize: bool
    digest: str
    modalities: list[ModalityBinding] = Field(default_factory=list)
