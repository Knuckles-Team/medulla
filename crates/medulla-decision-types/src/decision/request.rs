//! What a caller asks the assembly layer for, and what comes back.
//!
//! An assembly request states requirements and a candidate scope; it never
//! states an answer. Everything the engine used to reach its answer is echoed
//! into the record, so the reply is checkable without re-reading the library.

use serde::{Deserialize, Serialize};

use super::record::DecisionRecord;
use medulla_agent_types::agent_component::{ModelInputCapabilities, ModelInputMediaType};
use medulla_agent_types::{
    agent_component::AgentComponentCommittedResult, agent_component::AgentComponentKind,
    agent_component::ComponentDependency,
};
use medulla_agent_types::{
    agent_library::AgentLibraryEntryDraft, agent_library::AgentLibraryMutationContext,
};
use medulla_agent_types_agent_graph::agent_graph::AgentGraphDraft;
use medulla_agent_types_agent_graph::delegation::AgentGraphEntryRef;
use medulla_decision_statistical_types::decision::policy::DecisionPolicy;
use medulla_types_contract::contract::BoundedVec;

/// Which policy decides this request: re-exported from the agent-component
/// vocabulary it wraps, so the `decision::DecisionPolicyRef` path is kept
/// (MEDULLA-SDLC-R006.7).
use medulla_agent_types::agent_component::DecisionPolicyRef;

/// How a free-text task was mapped onto native task IRIs, and by what.
///
/// A mapping is a CLAIM, never a proof: it is recorded with its producer so a
/// record that leans on one is classified by its weakest premise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ClaimProvenance {
    pub producer: String,
    #[serde(default)]
    pub model_profile: Option<ComponentDependency>,
    #[serde(default)]
    pub prompt_digest: Option<String>,
}

/// One claimed free-text-to-task mapping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ClaimedTaskMapping {
    /// `sha256:<hex>` of the free text, never the text.
    pub text_digest: String,
    pub task_iris: BoundedVec<String, 8>,
    pub provenance: ClaimProvenance,
}

/// A currency-denominated ceiling on the selection's declared cost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CostBudget {
    /// ISO 4217, exactly three ASCII uppercase letters.
    pub currency: String,
    pub max_micros: u64,
    /// Strict means an unknown cost is excluded rather than ranked below.
    pub strict: bool,
}

/// Non-capability requirements the assembly must satisfy.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AssemblyConstraints {
    #[serde(default)]
    pub max_components: Option<u32>,
    #[serde(default)]
    pub context_budget_tokens: Option<u64>,
    #[serde(default)]
    pub cost_budget: Option<CostBudget>,
    #[serde(default)]
    pub max_p95_latency_ms: Option<u32>,
    #[serde(default)]
    pub require_tools: bool,
    #[serde(default)]
    pub require_structured_output: bool,
    #[serde(default)]
    pub modalities_in: BoundedVec<String, 16>,
    #[serde(default)]
    pub modalities_out: BoundedVec<String, 16>,
    /// A candidate with no adequacy evaluation is eliminated rather than
    /// assumed adequate (MEDULLA-DECISION-ENGINE-R014.100.1).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub require_adequacy: bool,
}

/// What the assembled agent has to be able to do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AssemblyRequirements {
    /// Native `eg:task/*` IRIs.
    #[serde(default)]
    pub tasks: BoundedVec<String, 32>,
    /// Native `eg:capability/*` IRIs.
    #[serde(default)]
    pub capabilities: BoundedVec<String, 32>,
    #[serde(default)]
    pub task_mappings: BoundedVec<ClaimedTaskMapping, 32>,
    /// Digests of free text no mapping covered. Each becomes an abstention
    /// reason rather than a silently dropped requirement.
    #[serde(default)]
    pub unmapped_task_digests: BoundedVec<String, 32>,
    #[serde(default)]
    pub constraints: AssemblyConstraints,
    #[serde(default)]
    pub pins: BoundedVec<ComponentDependency, 64>,
    /// Component ids that must not be selected.
    #[serde(default)]
    pub denies: BoundedVec<String, 64>,
    /// A swarm-topology question over the request's templates. Absent from a
    /// plain assembly, so a v1 request keeps its exact digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topology: Option<medulla_agent_types_agent_graph::agent_topology::TopologyRequirements>,
    /// Input media the selected model must declare (MEDULLA-DECISION-ENGINE-R815).
    /// Omitted from the encoding, and so from the digest, when empty.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub required_input_media: BoundedVec<ModelInputMediaType, 4>,
}

/// Which slice of the agent library the candidates come from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct LibraryCandidateScope {
    pub kinds: BoundedVec<AgentComponentKind, 16>,
    /// Restrict to components classified under this ontology term.
    #[serde(default)]
    pub classification_under: Option<String>,
}

/// A caller's per-request solver budget. It may only TIGHTEN the policy; a
/// request that tries to widen one is refused with `POLICY_LOOSENING`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SolverBudget {
    pub node_budget: u64,
    pub max_why_not_per_slot: u8,
}

/// One typed edge of the proposed primitive wiring: the output of `producer`
/// feeds the input of `consumer`. Both name candidate component ids
/// (MEDULLA-DECISION-ENGINE-R036.100.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PrimitiveEdge {
    pub producer: String,
    pub consumer: String,
}

/// One replacement the request proposes: candidate `new` takes the place of
/// candidate `old` in a graph (MEDULLA-DECISION-ENGINE-R036.100.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PrimitiveReplacement {
    pub old: String,
    pub new: String,
}

/// One assembly question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AssemblyRequest {
    pub tenant_id: String,
    pub requirements: AssemblyRequirements,
    pub candidates: LibraryCandidateScope,
    /// Candidate graph templates. Empty asks for a one-agent graph.
    #[serde(default)]
    pub templates: BoundedVec<AgentGraphEntryRef, 8>,
    pub policy: DecisionPolicyRef,
    #[serde(default)]
    pub solver: Option<SolverBudget>,
    /// The typed edges of the proposed primitive wiring. Each must type-check
    /// (producer output schema equals consumer input schema). Absent when
    /// empty, so a request without them keeps its bytes.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub primitive_edges: BoundedVec<PrimitiveEdge, 1024>,
    /// The replacements the request proposes; each must be safe to substitute.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub replacements: BoundedVec<PrimitiveReplacement, 64>,
    /// A saved assistant profile whose tool allowlist narrows the candidates
    /// (MEDULLA-DECISION-ENGINE-R036.107). Absent when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant_profile_ref: Option<String>,
    /// Verified coding-agent facts and the skills to compose on them
    /// (MEDULLA-DECISION-ENGINE-R036.101). Absent when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coding_agent:
        Option<medulla_decision_program_types::decision::coding_agent::CodingAgentRequest>,
    /// Evidence streams the decision rests on, referenced and never read
    /// (MEDULLA-DECISION-ENGINE-R019.100.1). Omitted when empty.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub evidence_streams:
        BoundedVec<medulla_decision_policy_types::decision::evidence_stream::EvidenceStreamRef, 16>,
    /// The workflow pattern nodes (`workflow:<process_iri>:v<n>`) the assembly reads and
    /// validates (MEDULLA-ORCH-VOCAB-R800.3). Absent when empty, so a request without them
    /// keeps its bytes.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub patterns: BoundedVec<String, 8>,
    /// The prompt templates to render, one assignment each (MEDULLA-ORCH-VOCAB-R800.3). Absent
    /// when empty.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub prompts: BoundedVec<PromptAssignment, 8>,
    /// The declared input contract of each step the request names, with the schema digest of
    /// the source revision it was read at (MEDULLA-ORCH-VOCAB-R005.100). Absent when empty, so
    /// a request without them keeps its bytes.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub step_contracts: BoundedVec<StepContract, 64>,
    /// The graph template to assemble, named by its published graph id
    /// (MEDULLA-PLACEMENT-R001.12), for a caller that holds the key and not the revision pin.
    /// The handler resolves it to the newest published revision in the verified tenant's
    /// library, writes that exact reference into `templates` and clears this field, so the
    /// sealed record names the revision it solved. Refused with `ASSEMBLY_INPUTS_INVALID`
    /// when `templates` is also non-empty, when the key is empty, or when no published
    /// revision exists. Absent when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_key: Option<String>,
}

/// The source slot that supplies one declared field of a step's input schema
/// (MEDULLA-ORCH-VOCAB-R005.100). `field_path` is the dotted path of a leaf of `input_schema`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceSlotMap {
    pub field_path: String,
    pub source_slot: String,
}

/// One step's input contract: the JSON Schema of its input, one [`SourceSlotMap`] per declared
/// field, and the `sha256:<hex>` schema digest of the source revision the schema was read at
/// (MEDULLA-ORCH-VOCAB-R005.100).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StepContract {
    pub step_id: String,
    pub input_schema: serde_json::Value,
    pub source_slots: BoundedVec<SourceSlotMap, 64>,
    pub source_schema_digest: String,
}

/// What the assembly declares about one step's shielded input: the schema digest, the declared
/// field paths, and the digest the receiving harness checks its projection against. The
/// projection itself is applied before dispatch, never here (MEDULLA-ORCH-VOCAB-R005.100).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StepShield {
    pub step_id: String,
    pub schema_digest: String,
    pub declared_paths: BoundedVec<String, 64>,
    pub projected_digest: String,
}

/// One typed value for a named slot of a prompt template (MEDULLA-ORCH-VOCAB-R800.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SlotAssignment {
    pub name: String,
    pub value: medulla_work_types_orchestration::orchestration::definitions::SlotValue,
}

/// A prompt template assigned to one assembled agent, with its slot values
/// (MEDULLA-ORCH-VOCAB-R800.3). `agent_slot` indexes `AssemblyResult.agents` (0 for the
/// one-agent graph).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PromptAssignment {
    pub agent_slot: u32,
    pub template_id: String,
    pub values: BoundedVec<SlotAssignment, 32>,
}

/// One rendered prompt: the text travels beside the draft, never inside the durable identity
/// (MEDULLA-ORCH-VOCAB-R800.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RenderedPrompt {
    pub agent_slot: u32,
    pub template_id: String,
    pub template_digest: String,
    pub text: String,
    pub render_digest: String,
}

/// The answer: always a record, and a graph draft only when one was proved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AssemblyResult {
    pub schema_version: u16,
    pub record: DecisionRecord,
    /// `Some` exactly when the record's outcome is `Solved`: a one-agent
    /// graph whose agent node pins [`Self::agent`]. Its `synthesis_evidence`
    /// is empty until the record is committed; the caller then sets it to the
    /// committed `DecisionRecord` component and publishes it (§4.6).
    #[serde(default)]
    pub graph: Option<AgentGraphDraft>,
    /// The assembled agents the graph runs, one per slot (one for the
    /// one-agent graph); empty exactly when `graph` is `None`. Each must be
    /// published before the graph that pins it.
    #[serde(default)]
    pub agents: BoundedVec<AgentLibraryEntryDraft, 8>,
    /// The exact integer programme the record's certificate was issued over,
    /// so a client can verify the certificate without trusting the engine.
    #[serde(default)]
    pub model: Option<medulla_decision_policy_types::solve::ModelSpec>,
    /// The selected model component's `definition_digest` (64 lowercase hex,
    /// SHA-256); `Some` exactly when the outcome is `Solved`.
    #[serde(default)]
    pub model_revision: Option<String>,
    /// The selected profile's declared input capabilities; `None` when the
    /// outcome is not `Solved` or the profile declares nothing (unknown).
    #[serde(default)]
    pub model_input: Option<ModelInputCapabilities>,
    /// The composed coding-agent plan; `Some` exactly when the request asked
    /// for one and the outcome is `Solved` (MEDULLA-DECISION-ENGINE-R036.101).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coding_agent_plan:
        Option<medulla_decision_program_types::decision::coding_agent::CodingAgentPlan>,
    /// The prompts the request assigned, rendered (MEDULLA-ORCH-VOCAB-R800.3). Absent when
    /// empty.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub rendered_prompts: BoundedVec<RenderedPrompt, 8>,
    /// The shield declaration of every step contract the request carried
    /// (MEDULLA-ORCH-VOCAB-R005.100). Absent when empty.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub step_shields: BoundedVec<StepShield, 64>,
}

/// Commit one assembly record as a durable `DecisionRecord` component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionCommitRequest {
    pub context: AgentLibraryMutationContext,
    /// This wave commits library-sourced v1 records only.
    pub record: DecisionRecord,
    /// Compare-and-set: the catalog digest the record was decided against.
    pub expected_catalog_digest: String,
    /// What a capacity-backed topology record publishes beside itself
    /// (MEDULLA-DECISION-ENGINE-R113.2.5). Required when the solved plan leases
    /// capacity; absent for every other record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topology: Option<TopologyCommitEvidence>,
    /// The id of the capacity-denied decision this commit is the one allowed retry of
    /// (MEDULLA-DECISION-ENGINE-R113.3.3). The commit consumes that denial's durable retry
    /// allowance before it is accepted; a second use refuses `RETRY_ALLOWANCE_EXHAUSTED`. A
    /// commit that is itself a retry never grants a further allowance when it is denied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_of: Option<String>,
    /// The reviewer's approval receipt, checked when the record's pinned policy
    /// sets `approval_required` (MEDULLA-DECISION-ENGINE-R019.100.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<medulla_decision_policy_types::decision::approval::RecommendationApproval>,
}

/// The ledger graph a topology plan leases from, and the evidence graph that
/// is committed in the same transaction as its decision record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TopologyCommitEvidence {
    /// The graph whose capacity ledger holds the plan's cells.
    pub capacity_graph: String,
    /// The evidence graph: it pins the decision record through
    /// `synthesis_evidence`, and is written with the record.
    pub evidence: medulla_agent_types_agent_graph::agent_graph::AgentGraphPublishRequest,
}

/// The committed record's durable identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionCommitResult {
    pub schema_version: u16,
    /// `"decision:" + hex(record_digest)`.
    pub record_id: String,
    pub component: AgentComponentCommittedResult,
    /// True when an identical commit had already landed.
    pub replayed: bool,
    /// What a capacity-backed topology commit published beside the record
    /// (MEDULLA-DECISION-ENGINE-R113.2.2). Absent for every other record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topology: Option<TopologyCommitOutcome>,
}

/// The lease and evidence a topology commit made visible with its record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TopologyCommitOutcome {
    /// The evidence graph written in the record's transaction.
    pub evidence_graph_id: String,
    /// The evidence graph's head revision after the commit.
    pub evidence_revision: u64,
    /// One `lease:<id>` premise per lease the capacity ledger granted. Empty
    /// on a replay of a stored record, which acquires nothing.
    pub premises: Vec<String>,
}

/// Format identity (RF-ADR-006) of [`AssemblyResult`].
pub const ASSEMBLY_RESULT_SCHEMA_VERSION: u16 = 1;
/// Format identity (RF-ADR-006) of [`DecisionCommitResult`].
pub const DECISION_COMMIT_RESULT_SCHEMA_VERSION: u16 = 1;

/// The reserved component-id prefix every committed decision record carries.
pub const DECISION_COMPONENT_ID_PREFIX: &str = "decision:";

/// Extract the policy component a request pins, if any.
pub fn pinned_policy_component(policy: &DecisionPolicyRef) -> Option<&ComponentDependency> {
    match policy {
        DecisionPolicyRef::Default | DecisionPolicyRef::Champion { .. } => None,
        DecisionPolicyRef::Pinned { component } => Some(component),
    }
}

/// Whether `candidate` only tightens `policy`'s solver budget.
pub fn solver_budget_tightens(policy: &DecisionPolicy, candidate: &SolverBudget) -> bool {
    loosened_solver_field(policy, candidate).is_none()
}

/// The first solver-budget field `candidate` would widen past `policy`, if any.
pub fn loosened_solver_field(
    policy: &DecisionPolicy,
    candidate: &SolverBudget,
) -> Option<&'static str> {
    if candidate.node_budget > policy.node_budget {
        return Some("node_budget");
    }
    if candidate.max_why_not_per_slot > policy.max_why_not_per_slot {
        return Some("max_why_not_per_slot");
    }
    None
}

/// The budget a request actually runs under: the policy's, tightened by the
/// request's own when it names one.
pub fn effective_solver_budget(policy: &DecisionPolicy, request: &AssemblyRequest) -> SolverBudget {
    request.solver.unwrap_or(SolverBudget {
        node_budget: policy.node_budget,
        max_why_not_per_slot: policy.max_why_not_per_slot,
    })
}
