# Wire models for the engine methods, maintained by hand alongside the Rust
# serde types in crates/medulla-types (the source of truth).
"""Generated wire DTOs that more than one surface reaches (EH-377)."""

from __future__ import annotations

from enum import Enum
from typing import Annotated, Any, Literal

from pydantic import BaseModel, BeforeValidator, ConfigDict, Field, PlainSerializer


def _eg_octets(value):
    if isinstance(value, list):
        if any(type(item) is not int or not 0 <= item <= 255 for item in value):
            raise ValueError("engine octets must be integers between 0 and 255")
        return bytes(value)
    if not isinstance(value, bytes):
        raise ValueError("engine octets must be bytes or an integer array")
    return value


_EgOctets = Annotated[
    bytes,
    BeforeValidator(_eg_octets),
    PlainSerializer(list, return_type=list[int], when_used="json"),
]


class AbstainReasonUncoveredCapability(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capability: str
    reason: Literal["uncovered_capability"]


class AbstainReasonUnresolvedCapabilityIri(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    iri: str
    reason: Literal["unresolved_capability_iri"]


class AbstainReasonUnmappedTask(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    reason: Literal["unmapped_task"]
    text_digest: str


class AbstainReasonInfeasible(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    constraints: BoundedVec_string_64
    reason: Literal["infeasible"]


class AbstainReasonBudgetExhausted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    incumbent: str | None = None
    lower_bound: Scalar
    reason: Literal["budget_exhausted"]


class AbstainReasonLimitBreach(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bound: int
    observed: int
    reason: Literal["limit_breach"]
    rule_id: str
    signal_iri: str


class AbstainReasonUnknownFact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    component_id: str
    field: str
    reason: Literal["unknown_fact"]


class AbstainReasonIneligibleExternalAgent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    component_id: str
    reason: Literal["ineligible_external_agent"]


class AbstainReasonRecordTooLarge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bytes: Annotated[int, Field(ge=0)]
    reason: Literal["record_too_large"]


class AbstainReasonPolicyLoosening(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    field: str
    reason: Literal["policy_loosening"]


class AbstainReasonInsufficientConfidence(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    reason: Literal["insufficient_confidence"]


class AbstainReasonFamily(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: RefusalCode
    detail: str
    family: QuestionKind
    reason: Literal["family"]


class AbstainReasonSurface(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: RefusalCode
    detail: str
    reason: Literal["surface"]
    surface: RefusalSurface


class RefusalSurface(str, Enum):
    DECISION_LOG = "decision_log"
    DECISION_EVAL = "decision_eval"
    ASSEMBLE = "assemble"
    POLICY_EVOLUTION = "policy_evolution"
    DECISION_COMMIT = "decision_commit"
    PARTICIPANT_READ = "participant_read"


RefusalCode = Annotated[str, Field(pattern="^[A-Z][A-Z0-9_]*$")]


AbstainReason = Annotated[
    AbstainReasonUncoveredCapability
    | AbstainReasonUnresolvedCapabilityIri
    | AbstainReasonUnmappedTask
    | AbstainReasonInfeasible
    | AbstainReasonBudgetExhausted
    | AbstainReasonUnknownFact
    | AbstainReasonLimitBreach
    | AbstainReasonIneligibleExternalAgent
    | AbstainReasonRecordTooLarge
    | AbstainReasonPolicyLoosening
    | AbstainReasonInsufficientConfidence
    | AbstainReasonFamily
    | AbstainReasonSurface,
    Field(discriminator="reason"),
]


class AgentComponentEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_scope: str
    attributes: dict[str, str] | None = None
    classification: list[str] = Field(default_factory=list)
    component_id: str
    content_digest: str
    content_ref: str | None = None
    created_at_ms: Annotated[int, Field(ge=0)]
    declared_capabilities: list[str] = Field(default_factory=list)
    declared_required_capabilities: list[str] = Field(default_factory=list)
    definition_digest: str
    entry_revision: Annotated[int, Field(ge=0)]
    facts: AgentComponentFacts
    kind: AgentComponentKind
    lifecycle: AgentLibraryLifecycle
    policy_digest: str
    provenance: ComponentProvenance
    purpose_id: str
    required_capabilities: list[str] = Field(default_factory=list)
    requires: list[ComponentDependency] = Field(default_factory=list)
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    source_revision: str
    source_revision_digest: str
    summary: str
    tenant_id: str
    updated_at_ms: Annotated[int, Field(ge=0)]
    version: str


class AgentComponentFactsModelProfile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_window_tokens: Annotated[int, Field(ge=0)]
    cost: CostFacts | None = None
    facts: Literal["model_profile"]
    input_capabilities: ModelInputCapabilities | None = None
    latency_declared: DeclaredLatency | None = None
    latency_observed_ref: ObservationRef | None = None
    max_output_tokens: Annotated[int, Field(ge=0)]
    modalities: ModalityFacts | None = None
    model_identity: str
    provider: str
    reasoning_controls: ReasoningControls | None = None
    shell_proficiency: MeasuredFact_ShellProficiency | None = None
    stopping_behaviour: MeasuredFact_StoppingBehaviour | None = None
    supports_structured_output: bool
    supports_tools: bool
    supports_vision: bool


class AgentComponentFactsSystemPrompt(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    body_sha256: str | None = None
    facts: Literal["system_prompt"]
    prompt_mode: PromptMode
    schema_revision: Annotated[int, Field(ge=0)] | None = None
    token_estimate: Annotated[int, Field(ge=0)]
    variables: list[str]


class AgentComponentFactsTool(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cost: CostFacts | None = None
    declared_by: ToolFactDeclarer | None = None
    destructive_hint: bool | None = None
    effect: ToolEffect
    facts: Literal["tool"]
    idempotent_hint: bool | None = None
    input_schema_digest: str | None = None
    latency_declared: DeclaredLatency | None = None
    modalities: ModalityFacts | None = None
    open_world_hint: bool | None = None
    output_schema_digest: str | None = None
    read_only_hint: bool | None = None
    read_only_unproven: bool | None = None
    required_scopes: list[str]
    schema_tokens: Annotated[int, Field(ge=0)] | None = None
    side_effects: ToolSideEffects | None = None


class AgentComponentFactsToolset(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    facts: Literal["toolset"]
    transport: ToolsetTransport


class AgentComponentFactsOpaque(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    facts: Literal["opaque"]


AgentComponentFacts = Annotated[
    AgentComponentFactsModelProfile
    | AgentComponentFactsSystemPrompt
    | AgentComponentFactsTool
    | AgentComponentFactsToolset
    | AgentComponentFactsOpaque,
    Field(discriminator="facts"),
]


class AgentComponentKind(str, Enum):
    MODEL_PROFILE = "model_profile"
    SYSTEM_PROMPT = "system_prompt"
    TOOL = "tool"
    TOOLSET = "toolset"
    MCP_SERVER = "mcp_server"
    MCP_PROMPT = "mcp_prompt"
    MCP_RESOURCE = "mcp_resource"
    SKILL = "skill"
    ONTOLOGY = "ontology"
    SCHEMA = "schema"
    OUTPUT_VALIDATOR = "output_validator"
    PREDICATE = "predicate"
    SHAPES = "shapes"
    A2A_AGENT_CARD = "a2a_agent_card"
    DECISION_RECORD = "decision_record"
    DECISION_POLICY = "decision_policy"
    DECISION_HEAD = "decision_head"
    FEATURE_SCHEMA = "feature_schema"
    RUBRIC = "rubric"
    NL_TEMPLATE = "nl_template"
    GUARDRAIL_RULE = "guardrail_rule"
    RULE_INVARIANT = "rule_invariant"
    RED_TEAM_ATTACK = "red_team_attack"
    RED_TEAM_TRANSFORM = "red_team_transform"
    RED_TEAM_SCORER = "red_team_scorer"
    PLAYBOOK = "playbook"
    PLANNER_COST_HEAD = "planner_cost_head"


class AgentGraphEdgeKind(str, Enum):
    FEEDS = "feeds"
    LOOPS_BACK = "loops_back"


class AgentGraphEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    condition: ComponentDependency | None = None
    from_: str = Field(..., alias="from")
    kind: AgentGraphEdgeKind = AgentGraphEdgeKind.FEEDS
    to: str


class AgentGraphEntryRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_scope: str
    composed_work_ceiling: Annotated[int, Field(ge=0)]
    definition_digest: str
    entry_revision: Annotated[int, Field(ge=0)]
    graph_id: str
    policy_digest: str
    purpose_id: str
    tenant_id: str


class AgentGraphNode(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    deps_contract: ComponentDependency | None = None
    kind: AgentGraphNodeKind
    node_id: str
    output_contract: ComponentDependency | None = None


class AgentGraphNodeKindAgent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent: AgentGraphNodeKindAgentBody


class AgentGraphNodeKindAgentBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    definition_digest: str


class AgentGraphNodeKindDecision(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: AgentGraphNodeKindDecisionBody


class AgentGraphNodeKindDecisionBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    decision: ComponentDependency


class AgentGraphNodeKindGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: AgentGraphNodeKindGraphBody


class AgentGraphNodeKindGraphBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph_id: str
    shape_digest: str


class AgentGraphNodeKindTemplate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    template: AgentGraphNodeKindTemplateBody


class AgentGraphNodeKindTemplateBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bindings: dict[str, ComponentDependency]
    definition_digest: str
    template_id: str


class AgentGraphShape(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edges: list[AgentGraphEdge]
    entry_node: str
    max_iterations: Annotated[int, Field(ge=0)]
    nodes: list[AgentGraphNode]


class AgentLibraryLifecycle(str, Enum):
    PUBLISHED = "published"
    RETIRED = "retired"
    WITHDRAWN = "withdrawn"


class AgentLibraryMutationContext(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    actor_scope: str
    attempt_nonce: Nonce
    caller_principal: str
    created_at_ms: Annotated[int, Field(ge=0)]
    expected_revision: Annotated[int, Field(ge=0)] | None = None
    idempotency_key: str
    policy_decision_id: str
    policy_digest: str
    policy_revision: str
    principal: str
    purpose_id: str
    request_id: Annotated[int, Field(ge=0)]
    tenant_id: str
    trace_id: str | None = None


class Algorithm(str, Enum):
    DEPTH_FIRST_DUAL_ASCENT = "depth_first_dual_ascent"


class AssemblyConstraints(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    context_budget_tokens: Annotated[int, Field(ge=0)] | None = None
    cost_budget: CostBudget | None = None
    max_components: Annotated[int, Field(ge=0)] | None = None
    max_p95_latency_ms: Annotated[int, Field(ge=0)] | None = None
    modalities_in: BoundedVec_string_16 = Field(default_factory=list)
    modalities_out: BoundedVec_string_16 = Field(default_factory=list)
    require_structured_output: bool | None = None
    require_tools: bool | None = None
    require_adequacy: bool = False


class SourceSlotMap(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    field_path: str
    source_slot: str


class StepContract(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    input_schema: Any
    source_schema_digest: str
    source_slots: Annotated[list[SourceSlotMap], Field(max_length=64)]
    step_id: str


class AskedTools(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    servers: Annotated[list[str], Field(max_length=1024)] | None = Field(default=None)
    tools: Annotated[list[str], Field(max_length=4096)] | None = Field(default=None)


class AssemblyRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    assistant_profile_ref: str | None = None
    candidates: LibraryCandidateScope
    coding_agent: CodingAgentRequest | None = None
    patterns: BoundedVec_string_8 | None = None
    policy: DecisionPolicyRef
    primitive_edges: BoundedVec_PrimitiveEdge_1024 | None = None
    prompts: list[dict[str, Any]] | None = None
    replacements: BoundedVec_PrimitiveReplacement_64 | None = None
    requirements: AssemblyRequirements
    solver: SolverBudget | None = None
    step_contracts: Annotated[list[StepContract], Field(max_length=64)] | None = None
    template_key: str | None = None
    templates: BoundedVec_AgentGraphEntryRef_8 = Field(default_factory=list)
    tenant_id: str
    tool_set: AskedTools | None = None
    evidence_streams: Annotated[list[EvidenceStreamRef], Field(max_length=16)] = Field(
        default_factory=list
    )


class AssemblyRequirements(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capabilities: BoundedVec_string_32 = Field(default_factory=list)
    constraints: AssemblyConstraints | None = None
    denies: BoundedVec_string_64 = Field(default_factory=list)
    pins: BoundedVec_ComponentDependency_64 = Field(default_factory=list)
    required_input_media: BoundedVec_ModelInputMediaType_4 | None = None
    task_mappings: BoundedVec_ClaimedTaskMapping_32 = Field(default_factory=list)
    tasks: BoundedVec_string_32 = Field(default_factory=list)
    topology: TopologyRequirements | None = None
    unmapped_task_digests: BoundedVec_string_32 = Field(default_factory=list)


class AssemblyStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capabilities: BoundedVec_string_16 = Field(default_factory=list)
    position: Annotated[int, Field(ge=0, le=65535)]
    step: str
    task: str


class BoundProofRoot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    root: BoundProofRootBody


class BoundProofRootBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dual: LagrangeDual


class BoundProofTree(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    tree: BoundProofTreeBody


class BoundProofTreeBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    nodes: list[ProofNode]


class CandidateFacts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    classification: BoundedVec_string_64
    component_id: str
    declared_capabilities: BoundedVec_string_64
    definition_digest: str
    entry_revision: Annotated[int, Field(ge=0)]
    fact_premises: BoundedVec_PremiseRef_32
    facts: AgentComponentFacts
    kind: AgentComponentKind
    lifecycle: AgentLibraryLifecycle
    primitive: PrimitiveContract | None = None
    required_capabilities: BoundedVec_string_64
    requires: BoundedVec_ComponentDependency_256
    size: SourceSize | None = None
    adequacy: Adequacy | None = None
    observed_run_cost: ObservedRunCost | None = None


class CandidateSourceRecordAgentLibrary(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    classification_under: str | None = None
    kinds: BoundedVec_AgentComponentKind_16
    source: Literal["agent_library"]


class CandidateSourceRecordGraph(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    plan_digest: str
    source: Literal["graph"]


class CandidateSourceRecordDeclared(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    options_digest: str
    source: Literal["declared"]


CandidateSourceRecord = Annotated[
    CandidateSourceRecordAgentLibrary
    | CandidateSourceRecordGraph
    | CandidateSourceRecordDeclared,
    Field(discriminator="source"),
]


class CapacityHeadroom(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    available: Annotated[int, Field(ge=0)]
    cell_id: str
    class_: CapacityResourceClass = Field(..., alias="class")
    epoch: Annotated[int, Field(ge=0)]


class CapacityResourceClass(str, Enum):
    LLM_GENERATOR = "llm_generator"
    LLM_EMBEDDING = "llm_embedding"
    GPU = "gpu"
    WORKER = "worker"
    CPU = "cpu"
    BROKER = "broker"
    MEMORY = "memory"
    BUILD_SLOT = "build_slot"


class CapacityScope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cells: BoundedVec_string_8
    priority: LeasePriority


class CellLease(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    amount: Annotated[int, Field(ge=0)]
    cell_id: str
    class_: CapacityResourceClass = Field(..., alias="class")


class Certificate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: Algorithm
    config: SolverConfig
    incumbent: Incumbent | None = None
    lower_bound: Scalar | None = None
    model_digest: Sha256Digest
    nodes_expanded: Annotated[int, Field(ge=0)]
    proof: BoundProof
    status: SolveStatus


class ClaimProvenance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    model_profile: ComponentDependency | None = None
    producer: str
    prompt_digest: str | None = None


class ClaimedTaskMapping(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    provenance: ClaimProvenance
    task_iris: BoundedVec_string_8
    text_digest: str


class CoefficientKnown(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    known: int


class ColdStartDeterministicOnly(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    mode: Literal["deterministic_only"]


class ColdStartAdvisoryUncalibrated(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    mode: Literal["advisory_uncalibrated"]


class ColdStartExplore(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    budget: ExplorationBudget
    mode: Literal["explore"]


ColdStart = Annotated[
    ColdStartDeterministicOnly | ColdStartAdvisoryUncalibrated | ColdStartExplore,
    Field(discriminator="mode"),
]


class ComponentDependency(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    component_id: str
    definition_digest: str
    kind: AgentComponentKind


class ComponentProvenanceNative(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    origin: Literal["native"]


class ComponentProvenanceSourcePackage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    origin: Literal["source_package"]
    package_id: str
    package_version: str


class ComponentProvenanceMcpServer(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    origin: Literal["mcp_server"]
    server: ComponentDependency
    upstream_name: str


ComponentProvenance = Annotated[
    ComponentProvenanceNative
    | ComponentProvenanceSourcePackage
    | ComponentProvenanceMcpServer,
    Field(discriminator="origin"),
]


class ConstraintBodyAtLeast(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_least: ConstraintBodyAtLeastBody


class ConstraintBodyAtLeastBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    k: Annotated[int, Field(ge=0)]
    vars: list[VarId]


class ConstraintBodyAtMost(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    at_most: ConstraintBodyAtMostBody


class ConstraintBodyAtMostBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    k: Annotated[int, Field(ge=0)]
    vars: list[VarId]


class ConstraintBodyExactlyOne(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    exactly_one: ConstraintBodyExactlyOneBody


class ConstraintBodyExactlyOneBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    vars: list[VarId]


class ConstraintBodyFix(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fix: ConstraintBodyFixBody


class ConstraintBodyFixBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    value: bool
    var: VarId


class ConstraintBodyImplication(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    implication: ConstraintBodyImplicationBody


class ConstraintBodyImplicationBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    antecedent: VarId
    consequent: VarId


class ConstraintBodyImpliesAny(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    implies_any: ConstraintBodyImpliesAnyBody


class ConstraintBodyImpliesAnyBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    antecedent: VarId
    consequents: list[VarId]


class ConstraintBodyLinear(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    linear: ConstraintBodyLinearBody


class ConstraintBodyLinearBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    relation: Relation
    rhs: int
    terms: list[Term]


class ConstraintSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    body: ConstraintBody
    label: str


class CostBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    currency: str
    max_micros: Annotated[int, Field(ge=0)]
    strict: bool


class CostFacts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    currency: str
    input_per_mtok_micros: Annotated[int, Field(ge=0)] | None = None
    output_per_mtok_micros: Annotated[int, Field(ge=0)] | None = None
    per_call_micros: Annotated[int, Field(ge=0)] | None = None
    price_source: PriceSource
    quality: FactQuality


class CoverageDerivation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    chain: BoundedVec_DerivationEdge_16
    covered_by: str | None = None
    required: str


class CandidateCut(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    last_rank: Annotated[int, Field(ge=0)]
    matched: Annotated[int, Field(ge=0)]


class NarrowedScope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    catalog_digest: str
    matched: Annotated[int, Field(ge=0)]


class DecisionInputs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    candidate_cut: CandidateCut | None = None
    candidates: BoundedVec_CandidateFacts_64
    catalog_digest: str
    narrowed_from: NarrowedScope | None = None
    ontology_digest: str
    policy: DecisionPolicy
    policy_digest: str
    profile: ProfileConstraint | None = None
    prompt_selection: PromptSelection | None = None
    receipt_age_limit_s: Annotated[int, Field(ge=0)] | None = None
    request: AssemblyRequest
    solver: SolverIdentity
    steps: BoundedVec_AssemblyStep_64 = Field(default_factory=list)
    templates: BoundedVec_TemplateFacts_8 = Field(default_factory=list)
    topology: TopologyInputs | None = None


class DecisionOutcomeSolved(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    certificate: Certificate
    graph_digest: str
    outcome: Literal["solved"]
    slots: BoundedVec_SlotAssignment_64
    topology: TopologyPlan | None = None


class DecisionOutcomeAbstained(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    outcome: Literal["abstained"]
    reasons: BoundedVec_AbstainReason_64


DecisionOutcome = Annotated[
    DecisionOutcomeSolved | DecisionOutcomeAbstained,
    Field(discriminator="outcome"),
]


class RecommendationApproval(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    approval_revision: Annotated[int, Field(ge=0)]
    approved_at_ms: Annotated[int, Field(ge=0)]
    record_digest: str
    record_id: str
    reviewer_principal: str


class DecisionPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    a2a_requires_observation: bool
    accepted_gap: Scalar
    approval_required: bool = False
    cold_start: ColdStart
    knobs: dict[str, KnobValue] | None = None
    max_nogood_rounds: Annotated[int, Field(ge=0, le=255)]
    max_slots: Annotated[int, Field(ge=0, le=255)]
    max_templates: Annotated[int, Field(ge=0, le=255)]
    max_why_not_per_slot: Annotated[int, Field(ge=0, le=255)]
    node_budget: Annotated[int, Field(ge=0)]
    objective: ObjectiveOrder
    reasoning: dict[str, ReasoningStrategy] | None = None
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    statistical: StatisticalPolicy | None = None
    topology: TopologyPolicy | None = None
    unknown_cost: UnknownCostRule
    safety_bounds: Annotated[list[SafetyBound], Field(max_length=32)] = Field(
        default_factory=list
    )
    limits: Annotated[list[LimitRule], Field(max_length=64)] = Field(
        default_factory=list
    )
    entry_trust: EntryTrustPolicy = Field(
        default_factory=lambda: EntryTrustPolicy(known_source_digests=[])
    )


class DecisionPolicyRefChampion(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    policy: Literal["champion"]
    policy_id: str


class DecisionPolicyRefDefault(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    policy: Literal["default"]


class DecisionPolicyRefPinned(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    component: ComponentDependency
    policy: Literal["pinned"]


DecisionPolicyRef = Annotated[
    DecisionPolicyRefChampion | DecisionPolicyRefDefault | DecisionPolicyRefPinned,
    Field(discriminator="policy"),
]


class DecisionQuestion(str, Enum):
    ASSEMBLE = "assemble"


class DecisionRecord(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    caller_principal: str
    candidate_source: CandidateSourceRecord
    created_at_ms: Annotated[int, Field(ge=0)]
    derivation_class: DerivationClass
    derivations: BoundedVec_CoverageDerivation_32
    eliminated: BoundedVec_Elimination_64
    evidence_class: EvidenceClass
    inputs: DecisionInputs
    inputs_digest: str
    outcome: DecisionOutcome
    premises: BoundedVec_PremiseRef_1024
    question: DecisionQuestion
    record_digest: str
    record_id: str
    resolution_kind: ResolutionKind
    schema_version: Annotated[int, Field(ge=0, le=65535)]
    tenant_id: str
    trace_fidelity: TraceFidelity
    uniqueness: BoundedVec_UniquenessProof_2 | None = None
    why_not: BoundedVec_WhyNot_64


class DeclaredLatency(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    p50_ms: Annotated[int, Field(ge=0)]
    p95_ms: Annotated[int, Field(ge=0)]


class DerivationClass(str, Enum):
    PROOF = "proof"


class DerivationEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    broader: str
    class_: PremiseClass = Field(..., alias="class")
    narrower: str
    source: EdgeSource


class DualEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    numerator: Scalar
    row: RowId


class EdgeSourceNativeOntology(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    edge: Literal["native_ontology"]


class EdgeSourceComponentClassification(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    component_id: str
    edge: Literal["component_classification"]


EdgeSource = Annotated[
    EdgeSourceNativeOntology | EdgeSourceComponentClassification,
    Field(discriminator="edge"),
]


class Elimination(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    component_id: str
    violation: Violation


class EvidenceClass(str, Enum):
    PROOF = "proof"
    OBSERVATION = "observation"
    CLAIM = "claim"


class ExplorationBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fraction: UnitRationalWire
    questions: BoundedVec_string_16
    spend_at_risk_micros: Annotated[int, Field(ge=0)]


class FactQuality(str, Enum):
    MEASURED = "measured"
    ESTIMATED = "estimated"
    DECLARED = "declared"
    UNAVAILABLE = "unavailable"


class Incumbent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    objective: ObjectiveValue
    selected: list[bool]


class LagrangeDual(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    denominator: Annotated[int, Field(ge=0)]
    entries: list[DualEntry]


class LeafProofBound(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bound: LeafProofBoundBody


class LeafProofBoundBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dual: LagrangeDual


class LeafProofInfeasible(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    infeasible: LeafProofInfeasibleBody


class LeafProofInfeasibleBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dual: LagrangeDual


class LeaseDemand(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    amount: Annotated[int, Field(ge=0)]
    class_: CapacityResourceClass = Field(..., alias="class")


class LeasePlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    per_cell: BoundedVec_CellLease_8
    priority: LeasePriority


class LeasePriority(str, Enum):
    INTERACTIVE = "interactive"
    ORCHESTRATION = "orchestration"
    HYDRATION = "hydration"
    BACKGROUND_INGESTION = "background_ingestion"
    LAND_GATE = "land_gate"
    TRAIN = "train"
    LANE = "lane"


class LevelValue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    known: Scalar
    unknown_selected: Annotated[int, Field(ge=0)]


class LibraryCandidateScope(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    classification_under: str | None = None
    kinds: BoundedVec_AgentComponentKind_16


class McpCatalogSnapshotBinding(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    authorization_scope_digest: Digest256
    catalog_generation: Annotated[int, Field(ge=0)]
    child_connection_generation: Annotated[int, Field(ge=0)]
    configuration_revision: Annotated[int, Field(ge=0)]
    snapshot_digest: Digest256


class MeasuredFact_ShellProficiency(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evaluation_run_ref: ObservationRef
    value: ShellProficiency


class MeasuredFact_StoppingBehaviour(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evaluation_run_ref: ObservationRef
    value: StoppingBehaviour


class ModalityFacts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    input: list[str] = Field(default_factory=list)
    output: list[str] = Field(default_factory=list)


class ReasoningForm(str, Enum):
    NONE = "none"
    ON_OFF = "on_off"
    NAMED_LEVELS = "named_levels"
    TOKEN_BUDGET = "token_budget"


class ReasoningControls(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    can_switch_off: bool = False
    default_value: str | None = None
    form: ReasoningForm
    strengths: list[str] = Field(default_factory=list)
    values: list[str] = Field(default_factory=list)


class ModelInputCapabilities(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_aggregate_bytes: Annotated[int, Field(ge=0)]
    max_parts: Annotated[int, Field(ge=0)]
    media_types: list[ModelInputMediaType]


class ModelInputMediaType(str, Enum):
    TEXT_PLAIN = "text/plain"
    IMAGE_PNG = "image/png"
    IMAGE_JPEG = "image/jpeg"
    IMAGE_WEBP = "image/webp"


class ObjectiveLevelKind(str, Enum):
    UNCOVERED = "uncovered"
    COMPONENTS = "components"
    DECLARED_COST = "declared_cost"
    DECLARED_P95_LATENCY = "declared_p95_latency"
    ARTIFACT_BYTES = "artifact_bytes"
    LINE_COUNT = "line_count"
    OBSERVED_RUN_COST = "observed_run_cost"


class ObjectiveLevelSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    label: str
    terms: list[ObjectiveTerm]


class ObjectiveOrderLexicographic(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    levels: BoundedVec_ObjectiveLevelKind_8
    order: Literal["lexicographic"]


class ObjectiveOrderWeighted(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    order: Literal["weighted"]
    weights: BoundedVec_WeightedLevel_8


ObjectiveOrder = Annotated[
    ObjectiveOrderLexicographic | ObjectiveOrderWeighted,
    Field(discriminator="order"),
]


class ObjectiveTerm(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    coefficient: Coefficient
    var: VarId


class ObjectiveValue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    levels: list[LevelValue]
    scalar: Scalar


class ObservationRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    digest: str
    evaluation_id: str


class PremiseClass(str, Enum):
    DEFINITION = "definition"
    CLAIM = "claim"
    OBSERVATION = "observation"
    PROOF = "proof"


class PremiseProvenanceNativeOntology(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    ontology_digest: str
    provenance: Literal["native_ontology"]


class PremiseProvenancePolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    policy_digest: str
    provenance: Literal["policy"]


class PremiseProvenancePublisher(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    component_id: str
    definition_digest: str
    provenance: Literal["publisher"]


class PremiseProvenanceConnectorPack(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    binding_revision: Annotated[int, Field(ge=0)]
    connector: str
    entry_digest: str
    pack_digest: str
    provenance: Literal["connector_pack"]


class PremiseProvenanceClaimedMapping(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    producer: str
    provenance: Literal["claimed_mapping"]
    text_digest: str


class PremiseProvenanceObservation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evaluation_id: str
    provenance: Literal["observation"]


class PremiseProvenanceRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    field: str
    provenance: Literal["request"]


class PremiseProvenanceSchemaSource(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    provenance: Literal["schema_source"]
    schema_digest: str
    source_key: str


class PremiseProvenanceCapacityCell(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    cell_id: str
    epoch: Annotated[int, Field(ge=0)]
    provenance: Literal["capacity_cell"]


class PremiseProvenanceGraphRow(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    graph: str
    graph_version: Annotated[int, Field(ge=0)]
    provenance: Literal["graph_row"]


class PremiseProvenanceRetrievedEntry(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    entry_id: str
    provenance: Literal["retrieved_entry"]
    source_digest: str


PremiseProvenance = Annotated[
    PremiseProvenanceNativeOntology
    | PremiseProvenancePolicy
    | PremiseProvenancePublisher
    | PremiseProvenanceConnectorPack
    | PremiseProvenanceClaimedMapping
    | PremiseProvenanceObservation
    | PremiseProvenanceRequest
    | PremiseProvenanceSchemaSource
    | PremiseProvenanceCapacityCell
    | PremiseProvenanceGraphRow
    | PremiseProvenanceRetrievedEntry,
    Field(discriminator="provenance"),
]


class TrustTier(str, Enum):
    UNVERIFIED = "unverified"
    ATTESTED = "attested"
    VERIFIED = "verified"


class PremiseRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_: PremiseClass = Field(..., alias="class")
    fact: str
    provenance: PremiseProvenance
    subject: str
    trust_tier: TrustTier | None = None


class PriceSourcePublisher(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    source: Literal["publisher"]


class PriceSourceConnectorPack(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    entry_digest: str
    source: Literal["connector_pack"]


class PriceSourceOperator(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    reference: str
    source: Literal["operator"]


PriceSource = Annotated[
    PriceSourcePublisher | PriceSourceConnectorPack | PriceSourceOperator,
    Field(discriminator="source"),
]


class PromptMode(str, Enum):
    STATIC = "static"
    DYNAMIC = "dynamic"


class ProofNodeBranch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    branch: ProofNodeBranchBody


class ProofNodeBranchBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    first: bool
    var: VarId


class ProofNodeForced(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    forced: ProofNodeForcedBody


class ProofNodeForcedBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    row: RowId
    value: bool
    var: VarId


class ProofNodeLeaf(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    leaf: ProofNodeLeafBody


class ProofNodeLeafBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    proof: LeafProof


class QuantScaleTag(str, Enum):
    PICO = "pico"
    Q32 = "q32"


class QuantisedValue(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    scale: QuantScaleTag
    value: int


class Relation(str, Enum):
    LESS_EQUAL = "less_equal"
    GREATER_EQUAL = "greater_equal"
    EQUAL = "equal"


class ResolutionKind(str, Enum):
    CONSTRAINT = "constraint"
    ENTAILMENT = "entailment"
    OPTIMIZATION = "optimization"
    STATISTICAL = "statistical"
    ABSTENTION = "abstention"


class SchemaAuthority(str, Enum):
    ADMIN = "admin"
    PACK = "pack"


class ShellProficiency(str, Enum):
    LOW = "low"
    MEDIUM = "medium"
    HIGH = "high"


class SlotAssignment(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    component: ComponentDependency
    slot: str


class SlotPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    node_id: str
    rounds: Annotated[int, Field(ge=0, le=255)]
    tokens: Annotated[int, Field(ge=0)] | None = None
    width: Annotated[int, Field(ge=0, le=255)]


class SlotRole(str, Enum):
    PARENT = "parent"
    CHILD = "child"
    PEER = "peer"
    AGGREGATOR = "aggregator"
    VERIFIER = "verifier"


class SlotTopology(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    harness: str | None = None
    lease: BoundedVec_LeaseDemand_6 = Field(default_factory=list)
    max_rounds: Annotated[int, Field(ge=0, le=255)]
    max_width: Annotated[int, Field(ge=0, le=255)]
    min_width: Annotated[int, Field(ge=0, le=255)]
    node_id: str
    p95_ms: Annotated[int, Field(ge=0)] | None = None
    required_agent_kind: str | None = None
    role: SlotRole
    tokens: Annotated[int, Field(ge=0)] | None = None


class SolveModelSpec(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    constraints: list[ConstraintSpec]
    objective: list[ObjectiveLevelSpec]
    variables: list[str]


class SolveStatusFeasibleWithGap(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    feasible_with_gap: SolveStatusFeasibleWithGapBody


class SolveStatusFeasibleWithGapBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    gap: Scalar


class SolveStatusInfeasible(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    infeasible: SolveStatusInfeasibleBody


class SolveStatusInfeasibleBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    core: list[RowId]


class SolveStatusInfeasibleByDeterministicSearch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    infeasible_by_deterministic_search: SolveStatusInfeasibleByDeterministicSearchBody


class SolveStatusInfeasibleByDeterministicSearchBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    nodes_expanded: Annotated[int, Field(ge=0)]


class SolveStatusOptimalByDeterministicSearch(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    optimal_by_deterministic_search: SolveStatusOptimalByDeterministicSearchBody


class SolveStatusOptimalByDeterministicSearchBody(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    nodes_expanded: Annotated[int, Field(ge=0)]


class SolverBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_why_not_per_slot: Annotated[int, Field(ge=0, le=255)]
    node_budget: Annotated[int, Field(ge=0)]


class SolverConfig(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    accepted_gap: Scalar
    bound_denominator: Annotated[int, Field(ge=0)]
    max_certificate_leaves: Annotated[int, Field(ge=0)]
    node_budget: Annotated[int, Field(ge=0)]


class SolverIdentity(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    algorithm: Algorithm
    node_budget: Annotated[int, Field(ge=0)]


class StatisticalPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    alpha: UnitRationalWire
    approved_commit_principals: BoundedVec_string_64 = Field(default_factory=list)
    audit_sample: UnitRationalWire
    compact_after_ms: Annotated[int, Field(ge=0)] | None = None
    delta: UnitRationalWire
    drop_blob_after_ms: Annotated[int, Field(ge=0)] | None = None
    epsilon: UnitRationalWire
    min_ess: QuantisedValue
    min_outcome_fidelity: TraceFidelityLevel
    min_support: Annotated[int, Field(ge=0)]
    n_min: Annotated[int, Field(ge=0)]
    tenant_public_features: bool


class StopRuleMaxRounds(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    n: Annotated[int, Field(ge=0, le=255)]
    rule: Literal["max_rounds"]


class StopRuleQuorum(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    k: Annotated[int, Field(ge=0, le=255)]
    n: Annotated[int, Field(ge=0, le=255)]
    rule: Literal["quorum"]


class StopRuleVerifierPass(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_rounds: Annotated[int, Field(ge=0, le=255)]
    rule: Literal["verifier_pass"]


class StopRuleBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rule: Literal["budget"]


class StopRuleDeadline(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    rule: Literal["deadline"]


StopRule = Annotated[
    StopRuleMaxRounds
    | StopRuleQuorum
    | StopRuleVerifierPass
    | StopRuleBudget
    | StopRuleDeadline,
    Field(discriminator="rule"),
]


class StoppingBehaviour(str, Enum):
    STOPS_EARLY = "stops_early"
    BALANCED = "balanced"
    OVER_VERIFIES = "over_verifies"


class SubagentAllowance(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fallback: SubagentFallback
    harness: str
    max_children: Annotated[int, Field(ge=0, le=255)]
    max_depth: Annotated[int, Field(ge=0, le=255)]
    max_tokens: Annotated[int, Field(ge=0)] | None = None
    node_id: str


class SubagentFallbackDisabled(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fallback: Literal["disabled"]


class SubagentFallbackTokenBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fallback: Literal["token_budget"]
    max_tokens: Annotated[int, Field(ge=0)]


SubagentFallback = Annotated[
    SubagentFallbackDisabled | SubagentFallbackTokenBudget,
    Field(discriminator="fallback"),
]


class TemplateFacts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    definition_digest: str
    entry_revision: Annotated[int, Field(ge=0)]
    graph_id: str
    shape: AgentGraphShape
    topology: TopologyFacts | None = None


class Term(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    coefficient: int
    var: VarId


class ToolEffect(str, Enum):
    READ = "read"
    WRITE = "write"


class ToolFactDeclarer(str, Enum):
    CONNECTOR = "connector"
    MCP_HINT = "mcp_hint"
    CERTIFIED = "certified"


class ToolSideEffects(str, Enum):
    NONE = "none"
    WORKSPACE_WRITE = "workspace_write"
    EXTERNAL_WRITE = "external_write"
    NETWORK = "network"


class ToolsetTransport(str, Enum):
    MCP = "mcp"
    FUNCTION = "function"
    SKILL = "skill"


class TopologyAdmission(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admit_class: str
    authority: SchemaAuthority
    axioms: BoundedVec_string_16 = Field(default_factory=list)
    source_key: str
    task_class: str
    topology_class: str


class TopologyCaps(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    max_depth: Annotated[int, Field(ge=0, le=255)]
    max_rounds: Annotated[int, Field(ge=0, le=255)]
    max_tokens: Annotated[int, Field(ge=0)] | None = None
    max_width: Annotated[int, Field(ge=0, le=255)]


class TopologyFacts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    class_iri: str
    depth: Annotated[int, Field(ge=0, le=255)]
    slots: BoundedVec_SlotTopology_6
    stop: StopRule


class TopologyInputs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    admissions: BoundedVec_TopologyAdmission_64 = Field(default_factory=list)
    headroom: BoundedVec_CapacityHeadroom_8 = Field(default_factory=list)
    schema_digest: str
    verify_required_by: BoundedVec_string_8 = Field(default_factory=list)


class TopologyPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    allowances: BoundedVec_SubagentAllowance_6 = Field(default_factory=list)
    class_iri: str
    lease: LeasePlan
    makespan_ms: Annotated[int, Field(ge=0)] | None = None
    slots: BoundedVec_SlotPlan_6
    stop: StopRule


class TopologyPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    caps: TopologyCaps
    token_budget_harnesses: BoundedVec_string_16 = Field(default_factory=list)


class TopologyRequirements(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capacity: CapacityScope
    caps: TopologyCaps
    deadline_ms: Annotated[int, Field(ge=0)] | None = None
    per_agent_subtasks: Annotated[int, Field(ge=0)]
    subtasks: Annotated[int, Field(ge=0)]
    task_classes: BoundedVec_string_8


class TraceFidelityFullStep(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    fidelity: Literal["full_step"]


class TraceFidelityTruncated(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    dropped: BoundedVec_string_16
    fidelity: Literal["truncated"]


TraceFidelity = Annotated[
    TraceFidelityFullStep | TraceFidelityTruncated,
    Field(discriminator="fidelity"),
]


class TraceFidelityLevel(str, Enum):
    FULL_STEP = "full_step"
    TOOL_CALLS = "tool_calls"
    FINAL_OUTPUT = "final_output"


class UnitRationalWire(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    denominator: Annotated[int, Field(ge=0)]
    numerator: Annotated[int, Field(ge=0)]


class UnknownCostRule(str, Enum):
    EXCLUDE_WHEN_STRICT = "exclude_when_strict"
    RANK_BELOW_KNOWN = "rank_below_known"


class ViolationDenied(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["denied"]


class ViolationWithdrawn(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["withdrawn"]


class ViolationRetired(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["retired"]


class ViolationIneligibleExternalAgent(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["ineligible_external_agent"]


class ViolationContextWindowTooSmall(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    available: Annotated[int, Field(ge=0)]
    required: Annotated[int, Field(ge=0)]
    violation: Literal["context_window_too_small"]


class ViolationMissingToolSupport(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["missing_tool_support"]


class ViolationMissingStructuredOutput(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["missing_structured_output"]


class ViolationMissingModality(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    iri: str
    violation: Literal["missing_modality"]


class ViolationUnknownCostUnderStrictBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["unknown_cost_under_strict_budget"]


class ViolationOverBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    level: ObjectiveLevelKind
    violation: Literal["over_budget"]


class ViolationTemplateValidation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: str
    violation: Literal["template_validation"]


class ViolationUnknownLatencyUnderBudget(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["unknown_latency_under_budget"]


class ViolationInfeasibleWhenForced(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["infeasible_when_forced"]


class ViolationPlacement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    reason: str
    violation: Literal["placement"]


class ViolationPrimitiveContract(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    code: str
    violation: Literal["primitive_contract"]


class ViolationInadequate(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["inadequate"]


class ViolationUnknownAdequacy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    violation: Literal["unknown_adequacy"]


Violation = Annotated[
    ViolationDenied
    | ViolationWithdrawn
    | ViolationRetired
    | ViolationIneligibleExternalAgent
    | ViolationContextWindowTooSmall
    | ViolationMissingToolSupport
    | ViolationMissingStructuredOutput
    | ViolationMissingModality
    | ViolationUnknownCostUnderStrictBudget
    | ViolationOverBudget
    | ViolationTemplateValidation
    | ViolationUnknownLatencyUnderBudget
    | ViolationInfeasibleWhenForced
    | ViolationPlacement
    | ViolationPrimitiveContract
    | ViolationInadequate
    | ViolationUnknownAdequacy,
    Field(discriminator="violation"),
]


class WeightedLevel(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    level: ObjectiveLevelKind
    weight: Annotated[int, Field(ge=0)]


class WhyNot(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    component_id: str
    forced_objective: ObjectiveValue | None = None
    slot: str
    violation: Violation | None = None


AgentGraphNodeKind = (
    AgentGraphNodeKindAgent
    | AgentGraphNodeKindTemplate
    | AgentGraphNodeKindGraph
    | AgentGraphNodeKindDecision
    | Literal["fanout"]
    | Literal["join"]
    | Literal["end"]
)


BoundProof = BoundProofTree | BoundProofRoot


BoundedVec_AbstainReason_64 = Annotated[list[AbstainReason], Field(max_length=64)]


BoundedVec_AssemblyStep_64 = Annotated[list[AssemblyStep], Field(max_length=64)]


BoundedVec_AgentComponentKind_16 = Annotated[
    list[AgentComponentKind],
    Field(
        max_length=16,
    ),
]


BoundedVec_AgentGraphEntryRef_8 = Annotated[
    list[AgentGraphEntryRef],
    Field(
        max_length=8,
    ),
]


BoundedVec_CandidateFacts_64 = Annotated[list[CandidateFacts], Field(max_length=64)]


BoundedVec_CapacityHeadroom_8 = Annotated[list[CapacityHeadroom], Field(max_length=8)]


BoundedVec_CellLease_8 = Annotated[list[CellLease], Field(max_length=8)]


BoundedVec_ClaimedTaskMapping_32 = Annotated[
    list[ClaimedTaskMapping],
    Field(
        max_length=32,
    ),
]


BoundedVec_ComponentDependency_256 = Annotated[
    list[ComponentDependency],
    Field(
        max_length=256,
    ),
]


BoundedVec_ComponentDependency_64 = Annotated[
    list[ComponentDependency],
    Field(
        max_length=64,
    ),
]


BoundedVec_CoverageDerivation_32 = Annotated[
    list[CoverageDerivation],
    Field(
        max_length=32,
    ),
]


BoundedVec_DerivationEdge_16 = Annotated[list[DerivationEdge], Field(max_length=16)]


BoundedVec_Elimination_64 = Annotated[list[Elimination], Field(max_length=64)]


BoundedVec_LeaseDemand_6 = Annotated[list[LeaseDemand], Field(max_length=6)]


BoundedVec_ObjectiveLevelKind_8 = Annotated[
    list[ObjectiveLevelKind],
    Field(
        max_length=8,
    ),
]


BoundedVec_PremiseRef_1024 = Annotated[list[PremiseRef], Field(max_length=1024)]


BoundedVec_PremiseRef_32 = Annotated[list[PremiseRef], Field(max_length=32)]


BoundedVec_SlotAssignment_64 = Annotated[list[SlotAssignment], Field(max_length=64)]


BoundedVec_SlotPlan_6 = Annotated[list[SlotPlan], Field(max_length=6)]


BoundedVec_SlotTopology_6 = Annotated[list[SlotTopology], Field(max_length=6)]


BoundedVec_SubagentAllowance_6 = Annotated[list[SubagentAllowance], Field(max_length=6)]


BoundedVec_TemplateFacts_8 = Annotated[list[TemplateFacts], Field(max_length=8)]


BoundedVec_TopologyAdmission_64 = Annotated[
    list[TopologyAdmission],
    Field(
        max_length=64,
    ),
]


BoundedVec_WeightedLevel_8 = Annotated[list[WeightedLevel], Field(max_length=8)]


BoundedVec_WhyNot_64 = Annotated[list[WhyNot], Field(max_length=64)]


BoundedVec_string_16 = Annotated[list[str], Field(max_length=16)]


BoundedVec_string_256 = Annotated[list[str], Field(max_length=256)]


BoundedVec_string_32 = Annotated[list[str], Field(max_length=32)]


BoundedVec_string_64 = Annotated[list[str], Field(max_length=64)]


BoundedVec_string_8 = Annotated[list[str], Field(max_length=8)]


Coefficient = str | CoefficientKnown | Literal["unknown"]

ConstraintBody = (
    ConstraintBodyLinear
    | ConstraintBodyImplication
    | ConstraintBodyImpliesAny
    | ConstraintBodyExactlyOne
    | ConstraintBodyAtMost
    | ConstraintBodyAtLeast
    | ConstraintBodyFix
)


Digest256 = Annotated[
    str,
    Field(
        pattern="^[0-9a-f]{64}$",
        min_length=64,
        max_length=64,
    ),
]


LeafProof = LeafProofBound | LeafProofInfeasible


Nonce = Annotated[str, Field(pattern="^[0-9a-f]{64}$", min_length=64, max_length=64)]


ProofNode = ProofNodeBranch | ProofNodeForced | ProofNodeLeaf


RowId = Annotated[int, Field(ge=0)]


Scalar = str


Sha256Digest = str


SolveStatus = (
    Literal["optimal"]
    | SolveStatusOptimalByDeterministicSearch
    | SolveStatusFeasibleWithGap
    | SolveStatusInfeasible
    | SolveStatusInfeasibleByDeterministicSearch
    | Literal["budget_exhausted"]
)


VarId = Annotated[int, Field(ge=0)]


class CodingAgentRequest(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent: VerifiedAgentFact
    artifact_contract_digest: str
    skills: BoundedVec_SkillTransformation_32


class KnobValueDecimalMicros(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["decimal_micros"]
    value: int


class KnobValueDurationMs(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["duration_ms"]
    value: Annotated[int, Field(ge=0)]


class KnobValueInteger(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    type: Literal["integer"]
    value: int


class PrimitiveContract(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    capabilities: list[str]
    effects: list[SideEffectClass]
    input_schema_digest: str
    kind: PrimitiveKind
    output_schema_digest: str
    primitive_id: str
    version: str


class PrimitiveEdge(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    consumer: str
    producer: str


class PrimitiveKind(str, Enum):
    PROMPT = "prompt"
    TOOL = "tool"
    MEMORY = "memory"
    CONTROL_FLOW = "control_flow"


class PrimitiveReplacement(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    new: str
    old: str


class ProfileConstraint(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    blocked_capabilities: BoundedVec_string_64
    profile_id: str
    removed: BoundedVec_string_64
    removed_total: Annotated[int, Field(ge=0)] | None = None
    revision: Annotated[int, Field(ge=0)]


class SelectedPromptFacts(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    connector: str
    covered_capabilities: BoundedVec_string_32
    digest: str
    prompt_component_id: str
    score_q32: int


class PromptSelection(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    excluded: BoundedVec_string_64 = Field(default_factory=list)
    selected: SelectedPromptFacts | None = None


class ReasoningStrategy(str, Enum):
    CHAIN = "chain"
    TREE = "tree"
    GRAPH = "graph"
    PLANNING = "planning"


class SideEffectClass(str, Enum):
    READ_ONLY = "read_only"
    GRAPH_WRITE = "graph_write"
    EXTERNAL = "external"
    IRREVERSIBLE = "irreversible"


class SkillTransformation(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    input_schema_digest: str
    output_schema_digest: str
    skill_id: str
    version: str


class SqlColumnProfile(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    # Rust declaration order: it is the named-MessagePack digest order, and the
    # digest projection cannot address map values, so the model order is the wire order.
    sql_type: SqlColumnType
    is_foreign_key: bool
    distinct_ratio_q32: Annotated[int, Field(ge=0)]
    sample_count: Annotated[int, Field(ge=0)]


class SqlColumnType(str, Enum):
    BOOLEAN = "boolean"
    TIMESTAMP = "timestamp"
    TEXT = "text"
    NUMERIC = "numeric"


class UniquenessProof(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    certificate: Certificate
    scope: UniquenessScope


class UniquenessScope(str, Enum):
    AFTER_ELIMINATION = "after_elimination"
    ALL_CANDIDATES = "all_candidates"


class VerifiedAgentFact(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    capabilities: BoundedVec_string_64
    discovery_age_s: Annotated[int, Field(ge=0)]
    discovery_receipt_digest: str
    revision: str


BoundedVec_ModelInputMediaType_4 = Annotated[
    list[ModelInputMediaType], Field(max_length=4)
]


BoundedVec_PrimitiveEdge_1024 = Annotated[list[PrimitiveEdge], Field(max_length=1024)]


BoundedVec_PrimitiveReplacement_64 = Annotated[
    list[PrimitiveReplacement], Field(max_length=64)
]


BoundedVec_SkillTransformation_32 = Annotated[
    list[SkillTransformation], Field(max_length=32)
]


BoundedVec_UniquenessProof_2 = Annotated[list[UniquenessProof], Field(max_length=2)]


KnobValue = Annotated[
    KnobValueInteger | KnobValueDecimalMicros | KnobValueDurationMs,
    Field(discriminator="type"),
]


QuestionKind = (
    str
    | Literal["pre_tool_risk"]
    | Literal["connector_event_triage"]
    | Literal["connector_tool_choice"]
    | Literal["connector_write_back"]
    | Literal["tool_subset"]
    | Literal["harness_config"]
    | Literal["task_plan"]
    | Literal["harness_contrast"]
    | Literal["placement"]
    | Literal["context_budget"]
    | Literal["round_verdict"]
    | Literal["stage_allocation"]
    | Literal["probe_verdict"]
    | Literal["item_recommendation"]
    | Literal["load_set"]
    | Literal["usage_guidance"]
    | Literal["branch_outcome"]
    | Literal["edit_concentration"]
    | Literal["recruit"]
    | Literal["resolve_conflict"]
    | Literal["council_coordination"]
    | Literal["merge_arming"]
    | Literal["revert_or_fix_forward"]
    | Literal["defect_triage"]
    | Literal["promotion"]
    | Literal["reasoning_paradigm"]
    | Literal["model_capacity"]
    | Literal["route"]
    | Literal["rank"]
    | Literal["classify"]
    | Literal["resolve_entity"]
    | Literal["schema_mapping"]
    | Literal["template_choice"]
    | Literal["retrieval_plan"]
    | Literal["ingestion_lane"]
    | Literal["enrichment_schedule"]
    | Literal["placement_plan"]
    | Literal["over_window_plan"]
    | Literal["instruction_disclosure"]
    | Literal["changeset_review"]
    | Literal["temporal_basis"]
    | Literal["thought_search"]
    | Literal["comparative_analysis_plan"]
    | Literal["context_package"]
    | Literal["topology"]
    | Literal["program_lookup"]
    | Literal["skill_workflow_compile"]
    | Literal["skill_upgrade"]
    | Literal["team_coordination"]
    | Literal["capability_designation"]
    | Literal["context_replacement"]
    | Literal["recursion_mode"]
    | Literal["sub_call_admission"]
    | Literal["command_config"]
    | Literal["run_adjustment"]
    | Literal["path_preference"]
    | Literal["correction_admission"]
    | Literal["field_shielding"]
    | Literal["graph_intake"]
    | Literal["tool_necessity"]
    | Literal["decision_table_eval"]
    | Literal["branch_select"]
    | Literal["feedback_loop"]
    | Literal["planning_admission"]
    | Literal["tool_action_admission"]
    | Literal["a2a_route"]
    | Literal["paper_admission"]
    | Literal["held_item_admission"]
    | Literal["criterion_review"]
    | Literal["generated_code_admission"]
    | Literal["credential_reuse"]
    | Literal["runtime_quota"]
    | Literal["insight_selection"]
    | Literal["tool_relevance"]
    | Literal["fanout_aggregate"]
    | Literal["delegation_admission"]
    | Literal["answer_ranking"]
    | Literal["serving_technique_activation"]
    | Literal["process_remediation"]
    | Literal["ingest_shortfall"]
    | Literal["capacity_proposal"]
    | Literal["scale_intent"]
    | Literal["probe_selection"]
    | Literal["reward_decomposition"]
    | Literal["research_next"]
    | Literal["feature_match"]
    | Literal["curriculum_promotion"]
    | Literal["population_drift"]
    | Literal["fanout_width"]
    | Literal["autonomy_verdict"]
    | Literal["trajectory_join"]
    | Literal["step_verification"]
    | Literal["adversarial_admission"]
    | Literal["skill_evolution"]
    | Literal["playbook_triage"]
    | Literal["trajectory_ladder"]
    | Literal["analyst_synthesis"]
    | Literal["process_plan"]
)


class EvidenceStreamRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    kind: EvidenceStreamKind
    stream_id: str
    revision: Annotated[int, Field(ge=0)]
    digest: str


class SourceSize(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    artifact_bytes: Annotated[int, Field(ge=0)]
    line_count: Annotated[int, Field(ge=0, le=4294967295)]
    measured_revision: Annotated[int, Field(ge=0)]


class Adequacy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    adequate: bool
    evaluation_id: str


class SafetyBound(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    bound_id: str
    revision: Annotated[int, Field(ge=0)]
    digest: str
    metric_id: str
    unit: str
    comparison: BoundComparison
    limit_q32: int


class LimitRule(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    id: str
    metric: LimitMetric
    bound: int
    scope: str


class EntryTrustPolicy(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    known_source_digests: list[str]


class EvidenceStreamKind(str, Enum):
    SIMULATION = "simulation"
    INSPECTION = "inspection"
    PROCESS_KNOWLEDGE = "process_knowledge"


class LimitMetric(str, Enum):
    POSITION_SIZE = "position_size"
    DRAWDOWN = "drawdown"
    SECTOR_CONCENTRATION = "sector_concentration"


class BoundComparison(str, Enum):
    LT = "lt"
    LE = "le"
    GT = "gt"
    GE = "ge"


class CodingAgentPlan(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    agent_id: str
    agent_revision: str
    artifact_contract_digest: str
    discovery_receipt_digest: str
    skills: Annotated[list[SkillTransformation], Field(max_length=32)]


class ObservedRunCost(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    measured_revision: Annotated[int, Field(ge=0)]
    micros: Annotated[int, Field(ge=0)]


class TopologyCommitOutcome(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    evidence_graph_id: str
    evidence_revision: Annotated[int, Field(ge=0)]
    premises: list[str]


class EnumerationPage(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    run_id: str
    page: Annotated[int, Field(ge=0, le=4294967295)]
    last_page: bool
    complete: bool
    ids_digest: str | None = None
    ids: Annotated[list[SourceEntityRef], Field(max_length=16384)]


class SourceEntityRef(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True, defer_build=True)

    record_id: str
    stream: str


AbstainReasonUncoveredCapability.model_rebuild()

AbstainReasonUnresolvedCapabilityIri.model_rebuild()

AbstainReasonUnmappedTask.model_rebuild()

AbstainReasonInfeasible.model_rebuild()

AbstainReasonBudgetExhausted.model_rebuild()

AbstainReasonUnknownFact.model_rebuild()
AbstainReasonLimitBreach.model_rebuild()

AbstainReasonIneligibleExternalAgent.model_rebuild()

AbstainReasonRecordTooLarge.model_rebuild()

AbstainReasonPolicyLoosening.model_rebuild()

AbstainReasonInsufficientConfidence.model_rebuild()

AgentComponentEntry.model_rebuild()

AgentComponentFactsModelProfile.model_rebuild()

AgentComponentFactsSystemPrompt.model_rebuild()

AgentComponentFactsTool.model_rebuild()

AgentComponentFactsToolset.model_rebuild()

AgentComponentFactsOpaque.model_rebuild()

AgentGraphEdge.model_rebuild()

AgentGraphEntryRef.model_rebuild()

AgentGraphNode.model_rebuild()

AgentGraphNodeKindAgent.model_rebuild()

AgentGraphNodeKindAgentBody.model_rebuild()

AgentGraphNodeKindDecision.model_rebuild()

AgentGraphNodeKindDecisionBody.model_rebuild()

AgentGraphNodeKindGraph.model_rebuild()

AgentGraphNodeKindGraphBody.model_rebuild()

AgentGraphNodeKindTemplate.model_rebuild()

AgentGraphNodeKindTemplateBody.model_rebuild()

AgentGraphShape.model_rebuild()

AgentLibraryMutationContext.model_rebuild()

AssemblyConstraints.model_rebuild()

AskedTools.model_rebuild()
AssemblyRequest.model_rebuild()

AssemblyRequirements.model_rebuild()

AssemblyStep.model_rebuild()

BoundProofRoot.model_rebuild()

BoundProofRootBody.model_rebuild()

BoundProofTree.model_rebuild()

BoundProofTreeBody.model_rebuild()

CandidateFacts.model_rebuild()

CandidateSourceRecordAgentLibrary.model_rebuild()

CandidateSourceRecordGraph.model_rebuild()

CandidateSourceRecordDeclared.model_rebuild()

CapacityHeadroom.model_rebuild()

CapacityScope.model_rebuild()

CellLease.model_rebuild()

Certificate.model_rebuild()

ClaimProvenance.model_rebuild()

ClaimedTaskMapping.model_rebuild()

CoefficientKnown.model_rebuild()

ColdStartDeterministicOnly.model_rebuild()

ColdStartAdvisoryUncalibrated.model_rebuild()

ColdStartExplore.model_rebuild()

ComponentDependency.model_rebuild()

ComponentProvenanceNative.model_rebuild()

ComponentProvenanceSourcePackage.model_rebuild()

ComponentProvenanceMcpServer.model_rebuild()

ConstraintBodyAtLeast.model_rebuild()

ConstraintBodyAtLeastBody.model_rebuild()

ConstraintBodyAtMost.model_rebuild()

ConstraintBodyAtMostBody.model_rebuild()

ConstraintBodyExactlyOne.model_rebuild()

ConstraintBodyExactlyOneBody.model_rebuild()

ConstraintBodyFix.model_rebuild()

ConstraintBodyFixBody.model_rebuild()

ConstraintBodyImplication.model_rebuild()

ConstraintBodyImplicationBody.model_rebuild()

ConstraintBodyImpliesAny.model_rebuild()

ConstraintBodyImpliesAnyBody.model_rebuild()

ConstraintBodyLinear.model_rebuild()

ConstraintBodyLinearBody.model_rebuild()

ConstraintSpec.model_rebuild()

CostBudget.model_rebuild()

CostFacts.model_rebuild()

CoverageDerivation.model_rebuild()

DecisionInputs.model_rebuild()

DecisionOutcomeSolved.model_rebuild()

DecisionOutcomeAbstained.model_rebuild()

DecisionPolicy.model_rebuild()

DecisionPolicyRefChampion.model_rebuild()
DecisionPolicyRefDefault.model_rebuild()

DecisionPolicyRefPinned.model_rebuild()

DecisionRecord.model_rebuild()

DeclaredLatency.model_rebuild()

DerivationEdge.model_rebuild()

DualEntry.model_rebuild()

EdgeSourceNativeOntology.model_rebuild()

EdgeSourceComponentClassification.model_rebuild()

Elimination.model_rebuild()

ExplorationBudget.model_rebuild()

Incumbent.model_rebuild()

LagrangeDual.model_rebuild()

LeafProofBound.model_rebuild()

LeafProofBoundBody.model_rebuild()

LeafProofInfeasible.model_rebuild()

LeafProofInfeasibleBody.model_rebuild()

LeaseDemand.model_rebuild()

LeasePlan.model_rebuild()

LevelValue.model_rebuild()

LibraryCandidateScope.model_rebuild()

McpCatalogSnapshotBinding.model_rebuild()

MeasuredFact_ShellProficiency.model_rebuild()

MeasuredFact_StoppingBehaviour.model_rebuild()

ModalityFacts.model_rebuild()

ReasoningControls.model_rebuild()
ModelInputCapabilities.model_rebuild()

ObjectiveLevelSpec.model_rebuild()

ObjectiveOrderLexicographic.model_rebuild()

ObjectiveOrderWeighted.model_rebuild()

ObjectiveTerm.model_rebuild()

ObjectiveValue.model_rebuild()

ObservationRef.model_rebuild()

PremiseProvenanceNativeOntology.model_rebuild()

PremiseProvenancePolicy.model_rebuild()

PremiseProvenancePublisher.model_rebuild()

PremiseProvenanceConnectorPack.model_rebuild()

PremiseProvenanceClaimedMapping.model_rebuild()

PremiseProvenanceObservation.model_rebuild()

PremiseProvenanceRequest.model_rebuild()

PremiseProvenanceSchemaSource.model_rebuild()

PremiseProvenanceCapacityCell.model_rebuild()
PremiseProvenanceGraphRow.model_rebuild()

PremiseProvenanceRetrievedEntry.model_rebuild()

PremiseRef.model_rebuild()

PriceSourcePublisher.model_rebuild()

PriceSourceConnectorPack.model_rebuild()

PriceSourceOperator.model_rebuild()

ProofNodeBranch.model_rebuild()

ProofNodeBranchBody.model_rebuild()

ProofNodeForced.model_rebuild()

ProofNodeForcedBody.model_rebuild()

ProofNodeLeaf.model_rebuild()

ProofNodeLeafBody.model_rebuild()

QuantisedValue.model_rebuild()

SlotAssignment.model_rebuild()

SlotPlan.model_rebuild()

SlotTopology.model_rebuild()

SolveModelSpec.model_rebuild()

SolveStatusFeasibleWithGap.model_rebuild()

SolveStatusFeasibleWithGapBody.model_rebuild()

SolveStatusInfeasible.model_rebuild()

SolveStatusInfeasibleBody.model_rebuild()

SolveStatusInfeasibleByDeterministicSearch.model_rebuild()

SolveStatusInfeasibleByDeterministicSearchBody.model_rebuild()

SolveStatusOptimalByDeterministicSearch.model_rebuild()

SolveStatusOptimalByDeterministicSearchBody.model_rebuild()

SolverBudget.model_rebuild()

SolverConfig.model_rebuild()

SolverIdentity.model_rebuild()

StatisticalPolicy.model_rebuild()

StopRuleMaxRounds.model_rebuild()

StopRuleQuorum.model_rebuild()

StopRuleVerifierPass.model_rebuild()

StopRuleBudget.model_rebuild()

StopRuleDeadline.model_rebuild()

SubagentAllowance.model_rebuild()

SubagentFallbackDisabled.model_rebuild()

SubagentFallbackTokenBudget.model_rebuild()

TemplateFacts.model_rebuild()

Term.model_rebuild()

TopologyAdmission.model_rebuild()

TopologyCaps.model_rebuild()

TopologyFacts.model_rebuild()

TopologyInputs.model_rebuild()

TopologyPlan.model_rebuild()

TopologyPolicy.model_rebuild()

TopologyRequirements.model_rebuild()

TraceFidelityFullStep.model_rebuild()

TraceFidelityTruncated.model_rebuild()

UnitRationalWire.model_rebuild()

ViolationDenied.model_rebuild()

ViolationWithdrawn.model_rebuild()

ViolationRetired.model_rebuild()

ViolationIneligibleExternalAgent.model_rebuild()

ViolationContextWindowTooSmall.model_rebuild()

ViolationMissingToolSupport.model_rebuild()

ViolationMissingStructuredOutput.model_rebuild()

ViolationMissingModality.model_rebuild()

ViolationUnknownCostUnderStrictBudget.model_rebuild()

ViolationOverBudget.model_rebuild()

ViolationTemplateValidation.model_rebuild()

ViolationUnknownLatencyUnderBudget.model_rebuild()

ViolationInfeasibleWhenForced.model_rebuild()

WeightedLevel.model_rebuild()

WhyNot.model_rebuild()


__all__ = [
    "AbstainReason",
    "AbstainReasonBudgetExhausted",
    "AbstainReasonIneligibleExternalAgent",
    "AbstainReasonInfeasible",
    "AbstainReasonInsufficientConfidence",
    "AbstainReasonLimitBreach",
    "AbstainReasonPolicyLoosening",
    "AbstainReasonRecordTooLarge",
    "AbstainReasonUncoveredCapability",
    "AbstainReasonUnknownFact",
    "AbstainReasonUnmappedTask",
    "AbstainReasonUnresolvedCapabilityIri",
    "AgentComponentEntry",
    "AgentComponentFacts",
    "AgentComponentFactsModelProfile",
    "AgentComponentFactsOpaque",
    "AgentComponentFactsSystemPrompt",
    "AgentComponentFactsTool",
    "AgentComponentFactsToolset",
    "AgentComponentKind",
    "AgentGraphEdge",
    "AgentGraphEdgeKind",
    "AgentGraphEntryRef",
    "AgentGraphNode",
    "AgentGraphNodeKind",
    "AgentGraphNodeKindAgent",
    "AgentGraphNodeKindAgentBody",
    "AgentGraphNodeKindDecision",
    "AgentGraphNodeKindDecisionBody",
    "AgentGraphNodeKindGraph",
    "AgentGraphNodeKindGraphBody",
    "AgentGraphNodeKindTemplate",
    "AgentGraphNodeKindTemplateBody",
    "AgentGraphShape",
    "AgentLibraryLifecycle",
    "AgentLibraryMutationContext",
    "Algorithm",
    "AssemblyConstraints",
    "AskedTools",
    "AssemblyRequest",
    "ReasoningControls",
    "ReasoningForm",
    "SourceSlotMap",
    "StepContract",
    "AssemblyRequirements",
    "AssemblyStep",
    "BoundProof",
    "BoundProofRoot",
    "BoundProofRootBody",
    "BoundProofTree",
    "BoundProofTreeBody",
    "BoundedVec_AbstainReason_64",
    "BoundedVec_AssemblyStep_64",
    "BoundedVec_AgentComponentKind_16",
    "BoundedVec_AgentGraphEntryRef_8",
    "BoundedVec_CandidateFacts_64",
    "BoundedVec_CapacityHeadroom_8",
    "BoundedVec_CellLease_8",
    "BoundedVec_ClaimedTaskMapping_32",
    "BoundedVec_ComponentDependency_256",
    "BoundedVec_ComponentDependency_64",
    "BoundedVec_CoverageDerivation_32",
    "BoundedVec_DerivationEdge_16",
    "BoundedVec_Elimination_64",
    "BoundedVec_LeaseDemand_6",
    "BoundedVec_ObjectiveLevelKind_8",
    "BoundedVec_PremiseRef_1024",
    "BoundedVec_PremiseRef_32",
    "BoundedVec_SlotAssignment_64",
    "BoundedVec_SlotPlan_6",
    "BoundedVec_SlotTopology_6",
    "BoundedVec_SubagentAllowance_6",
    "BoundedVec_TemplateFacts_8",
    "BoundedVec_TopologyAdmission_64",
    "BoundedVec_WeightedLevel_8",
    "BoundedVec_WhyNot_64",
    "BoundedVec_string_16",
    "BoundedVec_string_256",
    "BoundedVec_string_32",
    "BoundedVec_string_64",
    "BoundedVec_string_8",
    "CandidateFacts",
    "CandidateSourceRecord",
    "CandidateSourceRecordAgentLibrary",
    "CandidateSourceRecordDeclared",
    "CandidateSourceRecordGraph",
    "CapacityHeadroom",
    "CapacityResourceClass",
    "CapacityScope",
    "CellLease",
    "Certificate",
    "ClaimProvenance",
    "ClaimedTaskMapping",
    "Coefficient",
    "CoefficientKnown",
    "ColdStart",
    "ColdStartAdvisoryUncalibrated",
    "ColdStartDeterministicOnly",
    "ColdStartExplore",
    "ComponentDependency",
    "ComponentProvenance",
    "ComponentProvenanceMcpServer",
    "ComponentProvenanceNative",
    "ComponentProvenanceSourcePackage",
    "ConstraintBody",
    "ConstraintBodyAtLeast",
    "ConstraintBodyAtLeastBody",
    "ConstraintBodyAtMost",
    "ConstraintBodyAtMostBody",
    "ConstraintBodyExactlyOne",
    "ConstraintBodyExactlyOneBody",
    "ConstraintBodyFix",
    "ConstraintBodyFixBody",
    "ConstraintBodyImplication",
    "ConstraintBodyImplicationBody",
    "ConstraintBodyImpliesAny",
    "ConstraintBodyImpliesAnyBody",
    "ConstraintBodyLinear",
    "ConstraintBodyLinearBody",
    "ConstraintSpec",
    "CostBudget",
    "CostFacts",
    "CoverageDerivation",
    "DecisionInputs",
    "DecisionOutcome",
    "DecisionOutcomeAbstained",
    "DecisionOutcomeSolved",
    "DecisionPolicy",
    "DecisionPolicyRef",
    "DecisionPolicyRefChampion",
    "DecisionPolicyRefDefault",
    "DecisionPolicyRefPinned",
    "DecisionQuestion",
    "DecisionRecord",
    "DeclaredLatency",
    "DerivationClass",
    "DerivationEdge",
    "Digest256",
    "DualEntry",
    "EdgeSource",
    "EdgeSourceComponentClassification",
    "EdgeSourceNativeOntology",
    "Elimination",
    "EvidenceClass",
    "ExplorationBudget",
    "FactQuality",
    "Incumbent",
    "LagrangeDual",
    "LeafProof",
    "LeafProofBound",
    "LeafProofBoundBody",
    "LeafProofInfeasible",
    "LeafProofInfeasibleBody",
    "LeaseDemand",
    "LeasePlan",
    "LeasePriority",
    "LevelValue",
    "LibraryCandidateScope",
    "McpCatalogSnapshotBinding",
    "MeasuredFact_ShellProficiency",
    "MeasuredFact_StoppingBehaviour",
    "ModalityFacts",
    "ModelInputCapabilities",
    "ModelInputMediaType",
    "Nonce",
    "ObjectiveLevelKind",
    "ObjectiveLevelSpec",
    "ObjectiveOrder",
    "ObjectiveOrderLexicographic",
    "ObjectiveOrderWeighted",
    "ObjectiveTerm",
    "ObjectiveValue",
    "ObservationRef",
    "PremiseClass",
    "PremiseProvenance",
    "PremiseProvenanceCapacityCell",
    "PremiseProvenanceGraphRow",
    "PremiseProvenanceRetrievedEntry",
    "PremiseProvenanceClaimedMapping",
    "PremiseProvenanceConnectorPack",
    "PremiseProvenanceNativeOntology",
    "PremiseProvenanceObservation",
    "PremiseProvenancePolicy",
    "PremiseProvenancePublisher",
    "PremiseProvenanceRequest",
    "PremiseProvenanceSchemaSource",
    "PremiseRef",
    "TrustTier",
    "PriceSource",
    "PriceSourceConnectorPack",
    "PriceSourceOperator",
    "PriceSourcePublisher",
    "PromptMode",
    "ProofNode",
    "ProofNodeBranch",
    "ProofNodeBranchBody",
    "ProofNodeForced",
    "ProofNodeForcedBody",
    "ProofNodeLeaf",
    "ProofNodeLeafBody",
    "QuantScaleTag",
    "QuantisedValue",
    "Relation",
    "ResolutionKind",
    "RowId",
    "Scalar",
    "SchemaAuthority",
    "Sha256Digest",
    "ShellProficiency",
    "SlotAssignment",
    "SlotPlan",
    "SlotRole",
    "SlotTopology",
    "SolveModelSpec",
    "SolveStatus",
    "SolveStatusFeasibleWithGap",
    "SolveStatusFeasibleWithGapBody",
    "SolveStatusInfeasible",
    "SolveStatusInfeasibleBody",
    "SolveStatusInfeasibleByDeterministicSearch",
    "SolveStatusInfeasibleByDeterministicSearchBody",
    "SolveStatusOptimalByDeterministicSearch",
    "SolveStatusOptimalByDeterministicSearchBody",
    "SolverBudget",
    "SolverConfig",
    "SolverIdentity",
    "StatisticalPolicy",
    "StopRule",
    "StopRuleBudget",
    "StopRuleDeadline",
    "StopRuleMaxRounds",
    "StopRuleQuorum",
    "StopRuleVerifierPass",
    "StoppingBehaviour",
    "SubagentAllowance",
    "SubagentFallback",
    "SubagentFallbackDisabled",
    "SubagentFallbackTokenBudget",
    "TemplateFacts",
    "Term",
    "ToolEffect",
    "ToolFactDeclarer",
    "ToolSideEffects",
    "ToolsetTransport",
    "TopologyAdmission",
    "TopologyCaps",
    "TopologyFacts",
    "TopologyInputs",
    "TopologyPlan",
    "TopologyPolicy",
    "TopologyRequirements",
    "TraceFidelity",
    "TraceFidelityFullStep",
    "TraceFidelityLevel",
    "TraceFidelityTruncated",
    "UnitRationalWire",
    "UnknownCostRule",
    "VarId",
    "Violation",
    "ViolationContextWindowTooSmall",
    "ViolationDenied",
    "ViolationInadequate",
    "ViolationIneligibleExternalAgent",
    "ViolationInfeasibleWhenForced",
    "ViolationMissingModality",
    "ViolationMissingStructuredOutput",
    "ViolationMissingToolSupport",
    "ViolationOverBudget",
    "ViolationPlacement",
    "ViolationRetired",
    "ViolationTemplateValidation",
    "ViolationUnknownAdequacy",
    "ViolationUnknownCostUnderStrictBudget",
    "ViolationUnknownLatencyUnderBudget",
    "ViolationWithdrawn",
    "WeightedLevel",
    "WhyNot",
    "AbstainReasonFamily",
    "AbstainReasonSurface",
    "RefusalCode",
    "RefusalSurface",
    "ViolationPrimitiveContract",
    "BoundedVec_ModelInputMediaType_4",
    "BoundedVec_PrimitiveEdge_1024",
    "BoundedVec_PrimitiveReplacement_64",
    "BoundedVec_SkillTransformation_32",
    "BoundedVec_UniquenessProof_2",
    "CodingAgentRequest",
    "KnobValue",
    "KnobValueDecimalMicros",
    "KnobValueDurationMs",
    "KnobValueInteger",
    "PrimitiveContract",
    "PrimitiveEdge",
    "PrimitiveKind",
    "PrimitiveReplacement",
    "ProfileConstraint",
    "PromptSelection",
    "SelectedPromptFacts",
    "ReasoningStrategy",
    "RecommendationApproval",
    "SideEffectClass",
    "SkillTransformation",
    "SqlColumnProfile",
    "SqlColumnType",
    "UniquenessProof",
    "UniquenessScope",
    "VerifiedAgentFact",
    "EvidenceStreamRef",
    "SourceSize",
    "Adequacy",
    "SafetyBound",
    "LimitRule",
    "EntryTrustPolicy",
    "EvidenceStreamKind",
    "LimitMetric",
    "BoundComparison",
    "CodingAgentPlan",
    "ObservedRunCost",
    "TopologyCommitOutcome",
    "EnumerationPage",
    "SourceEntityRef",
]
