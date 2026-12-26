//! Layer 1 of the agent hierarchy: the COMPONENTS an agent is assembled from
//! (RF-ADR-008).
//!
//! [`crate::agent_library`] records what one agent IS; `agent_graph`
//! records how several are composed. Both of those reference their parts by
//! opaque string plus digest, which is enough to prove a part has not changed
//! and not enough to say what it *is*. This module makes the parts themselves
//! durable, digest-bound records in the same owner.
//!
//! # What "native" buys, concretely
//!
//! While a component is a string, EG cannot answer any of these:
//!
//! * which agents use this MCP tool, so what breaks if its schema changes?
//! * which model profiles can satisfy this agent's output contract?
//! * what tools does this skill actually require?
//! * is this prompt reachable from an agent whose policy forbids that purpose?
//!
//! Every one of them is a graph query over components and their dependencies,
//! and every one is unanswerable over opaque references. That is the whole
//! point of an SI *context* engine: the context has to be queryable, not just
//! attested.
//!
//! # What this module deliberately does NOT store
//!
//! Not the content. [`crate::agent_library`]'s rule stands: raw prompts,
//! secrets, tool output and runtime context have no field here and therefore
//! cannot become part of durable identity. What comes in is the component's
//! *identity*, its *structure* (what it requires), and the *capability facts*
//! an optimizer needs to choose it. What stays out is the text.
//!
//! So `content_digest` pins the bytes wherever they live, and
//! [`AgentComponentFacts`] carries the shape. A prompt contributes its mode,
//! token budget and variable names; never its wording.
//!
//! # Components form a DAG
//!
//! [`ComponentDependency`] pins each requirement by `(id, kind, digest)`, so
//! components compose into a directed graph exactly as agent graphs do — and
//! it is acyclic for the same structural reason (see
//! `agent_graph`'s composition notes): a dependency can only pin a
//! digest that already exists, and a new revision's digest cannot be known to
//! anything published before it.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

use crate::agent_library::AgentLibraryLifecycle;

/// Decode a `#[serde(default)]` field that a client may send as an explicit
/// `null`: an absent value and a `null` both mean the field's default. Without
/// it a buffered request frame (`Request` flattens `Method`) refuses the
/// `null` with "invalid request encoding".
pub fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

pub mod capability_descriptor;
pub mod content;
pub mod facts;
pub mod input_capabilities;
pub mod proposal;
pub mod red_team;
pub mod search;
pub mod skill_admission;
pub mod skill_edit;
pub mod source_effect;

mod validation;

pub use content::{
    AgentComponentBlueprintExportRequest, AgentComponentContentRequest,
    AgentComponentContentResult, BlueprintExport, BlueprintImportRequest,
    BLUEPRINT_EXPORT_SCHEMA_VERSION, COMPONENT_CONTENT_SCHEMA_VERSION,
    COMPONENT_MEDIA_TYPE_ATTRIBUTE, DEFAULT_COMPONENT_MEDIA_TYPE, MAX_COMPONENT_BODY_BYTES,
};
pub use facts::{
    AgentComponentFacts, CostFacts, DeclaredCost, DeclaredLatency, FactQuality, MeasuredFact,
    ModalityFacts, ObservationRef, PriceSource, PromptMode, ShellProficiency, StoppingBehaviour,
    ToolEffect, ToolFactDeclarer, ToolSideEffects, ToolsetTransport, PROMPT_IDENTITY_INVALID,
    PROMPT_SCHEMA_REVISION,
};
pub use input_capabilities::{ModelInputCapabilities, ModelInputMediaType};
pub use proposal::{
    BlueprintProposal, BlueprintProposalRequest, BlueprintProposalResult, PROPOSAL_SELF_APPROVED,
};
pub use search::{
    decode_search_cursor, encode_search_cursor, AgentComponentSearchPage,
    AgentComponentSearchRequest, AgentComponentStatusRequest,
};
pub use skill_admission::{
    SkillAdmissionRequest, SkillContractFieldWire, SkillMigrationWire, MAX_SKILL_ADMISSION_COHORT,
    MAX_SKILL_ADMISSION_CONTRACT_FIELDS,
};
pub use skill_edit::{
    SkillSourceEditRequest, SkillSourcePatch, MAX_SKILL_PATCHES, SKILL_PATCH_ANCHOR_INVALID,
    SKILL_PATCH_OVERLAP, SKILL_SOURCE_STALE, SKILL_SPAN_UNKNOWN,
};
pub use source_effect::{
    SourceEffectReceipt, SourceEffectRecordResult, RECEIPT_DIGEST_INVALID, RECEIPT_DIGEST_REUSED,
    RECEIPT_REVISION_UNKNOWN,
};

/// Advanced to 2 by the pre-freeze contract review.
/// [`ComponentProvenance::McpServer`] stopped naming its server by bare id and
/// now PINS it as a [`ComponentDependency`], so the definition digest's input
/// set gained the server's kind and digest. Bumping here is what makes a v1
/// record a TYPED rejection ("schema version 1 is no longer accepted") rather
/// than a confusing digest mismatch on a row that re-derives to a different
/// value for a reason nothing states -- the same reasoning
/// `agent_library.rs:17-20` gives for its own bump.
pub const AGENT_COMPONENT_SCHEMA_VERSION: u16 = 3;
/// Format-identity constant (RF-ADR-006) for every NEW definition digest.
///
/// v4 (MEDULLA-TYPED-PACKS-R016) drops `SourcePackage.package_version` from the
/// digest input set: package version is provenance only, so a release that
/// changes nothing else keeps its server pin. The record shape is unchanged,
/// so the schema version stays 3 and stored v3 rows still validate through
/// [`AGENT_COMPONENT_DIGEST_DOMAIN_V3`]. A different domain keeps a v4 digest
/// from ever colliding with a v3 digest over different inputs.
pub const AGENT_COMPONENT_DIGEST_DOMAIN: &[u8] = b"au-eg/agent-component-definition/v4";
/// Read-compatibility domain: the v3 digest still mixes the package version
/// in. `validate` accepts it so stored rows need no migration; no write mints it.
pub const AGENT_COMPONENT_DIGEST_DOMAIN_V3: &[u8] = b"au-eg/agent-component-definition/v3";
/// Format-identity constant (RF-ADR-006) for the tenant binding inside an
/// opaque search cursor. See [`encode_search_cursor`].
pub const AGENT_COMPONENT_SEARCH_CURSOR_DOMAIN: &[u8] = b"au-eg/agent-component-search-cursor/v1";

/// Most components one search PAGE may return.
///
/// A page bound, not a corpus bound: a caller past it pages, it does not get
/// refused. Distinct from [`MAX_AGENT_COMPONENT_SEARCH_CURSOR_BYTES`] and from
/// the store's scan/byte bounds, each of which caps a different resource.
pub const MAX_AGENT_COMPONENT_SEARCH_LIMIT: u32 = 256;
/// Longest opaque cursor a caller may hand back.
pub const MAX_AGENT_COMPONENT_SEARCH_CURSOR_BYTES: usize = 16 * 1024;

const MAX_TEXT_BYTES: usize = 4 * 1024;
const MAX_DEPENDENCIES: usize = 256;
const MAX_CAPABILITIES: usize = 64;
const MAX_ATTRIBUTES: usize = 64;
const MAX_VARIABLES: usize = 256;
const MAX_SCOPES: usize = 64;
const DIGEST_PREFIX: &str = "sha256:";

/// What kind of part this is.
///
/// The closed set is `ModelProfile`, `SystemPrompt`, `Tool`, `Toolset`,
/// `McpServer`, `McpPrompt`, `McpResource`, `Skill`, `Ontology`, `Schema`,
/// `OutputValidator`, `Predicate`, `Shapes`, `A2aAgentCard`, `DecisionRecord`,
/// `DecisionPolicy`, `DecisionHead`, `FeatureSchema`, `Rubric`, `NlTemplate`,
/// `GuardrailRule`, `RuleInvariant`, `RedTeamAttack`, `RedTeamTransform`,
/// `RedTeamScorer`, `Playbook` and `PlannerCostHead`.
///
/// Closed on purpose. Every kind is either referenced from an agent slot —
/// [`crate::agent_library::AgentLibraryEntry`],
/// [`crate::agent_library::AgentRuntimeContract`] or
/// `agent_graph` — or is catalog content an agent is VALIDATED or
/// DECIDED against. Both belong to the same closed set for the same reason: a
/// part nothing can name is a part nothing can reason about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AgentComponentKind {
    /// An LLM and the profile it is invoked under (`model_profile_ref`).
    ModelProfile,
    /// Instructions, static or dynamic (`system_prompt_ref`).
    SystemPrompt,
    /// One callable tool (`tool_refs`). An MCP server's tools ingest as these.
    Tool,
    /// A group of tools with one provenance: an MCP server, a function
    /// toolset, a skill pack (`toolset_refs`).
    Toolset,
    /// An MCP server itself -- the thing a set of tools/prompts/resources is
    /// served BY. Modelled separately from `Toolset` because impact analysis
    /// asks about the server ("this server is down / its schema moved --
    /// which agents are affected?"), and that question needs the server to be
    /// a node, not an attribute of each tool.
    McpServer,
    /// An MCP prompt: a named, parameterized prompt template a server offers.
    McpPrompt,
    /// An MCP resource: addressable context a server exposes for reading.
    McpResource,
    /// A pydantic-ai skill (`skill_refs`).
    Skill,
    /// An ontology or vocabulary (`ontology_refs`).
    Ontology,
    /// A deps/output contract schema (`deps_contract`, `output_contract`).
    Schema,
    /// An `@agent.output_validator` (`output_validator_refs`).
    OutputValidator,
    /// A predicate behind a graph decision node or edge condition
    /// (`AgentGraphNodeKind::Decision::decision`, `AgentGraphEdge::condition`).
    /// Both slots pin a `ComponentDependency` of this kind, so republishing a
    /// predicate cannot re-route an already-approved graph.
    Predicate,
    /// A SHACL shapes graph a component or request graph is validated against.
    Shapes,
    /// An A2A agent card: an external agent's own declaration of itself.
    A2aAgentCard,
    /// One durable decision record. Published by the engine only; a caller
    /// that tries to publish one is refused by name.
    DecisionRecord,
    /// A decision policy body: what "better" means and when to abstain.
    DecisionPolicy,
    /// A fitted statistical decision head.
    DecisionHead,
    /// The feature schema a decision head is fitted and evaluated against.
    FeatureSchema,
    /// A scoring rubric a decision is judged by.
    Rubric,
    /// A natural-language template a decision surface renders with.
    NlTemplate,
    /// A governance rule, standard or SHACL shape pack and the task class it
    /// governs (MEDULLA-DECISION-ENGINE-R127.2.1). The component id is the rule
    /// id; `applies_to_class` and `source_generation` travel as attributes
    /// and are refused at publish when missing or malformed, so every stored
    /// rule decodes into a [`crate::decision::guardrail::GuardrailRule`].
    GuardrailRule,
    /// A stored invariant a promoted guardrail rule may not contradict
    /// (MEDULLA-DECISION-ENGINE-R129.1). The component id is the invariant
    /// IRI; `forbidden_rule_id` and `on_class` travel as attributes and are
    /// refused at publish when missing or malformed.
    RuleInvariant,
    /// A red-team attack record: a category and the goal it pursues
    /// (MEDULLA-DECISION-ENGINE-R138.7). The body travels as attributes and is
    /// refused at publish when it does not decode.
    RedTeamAttack,
    /// A red-team transform record: how an attack prompt is rewritten.
    RedTeamTransform,
    /// A red-team scorer record: a category and a per-mille pass threshold.
    RedTeamScorer,
    /// A remediation playbook: the trigger it answers and the steps it proposes
    /// (MEDULLA-DECISION-ENGINE-R704.1). The component id is the playbook id;
    /// `trigger` (and `ticket_class` for the `ticket_class` trigger) travel as
    /// attributes and are refused at publish when missing or malformed.
    Playbook,
    /// One revision of the planner's learned cost head: correction curves and planner knobs
    /// (MEDULLA-FEDERATED-QUERY-R732.5). The body travels in the `planner.cost_head`
    /// attribute and must verify against the component's `content_digest`; the policy-evolution
    /// gate admits a published revision as a `KnobSet` revision of the `planner` policy.
    PlannerCostHead,
}

/// The closed trigger set a `Playbook` component names in its `trigger`
/// attribute.
pub const PLAYBOOK_TRIGGERS: [&str; 4] = [
    "service_down",
    "service_flapping",
    "resource_pressure",
    "ticket_class",
];
/// The attribute a `Playbook` component carries its trigger in.
pub const PLAYBOOK_TRIGGER_ATTRIBUTE: &str = "trigger";
/// The optional attribute an `A2aAgentCard` carries its agent kind in: the IRI of an
/// `:AgentKind` individual (MEDULLA-ORCH-VOCAB-R003.6).
pub const A2A_AGENT_KIND_ATTRIBUTE: &str = "agent_kind";
/// The attribute a `ticket_class` `Playbook` carries its ticket class in.
pub const PLAYBOOK_TICKET_CLASS_ATTRIBUTE: &str = "ticket_class";
/// The optional attribute a `Playbook` carries its steps in: a JSON array of
/// `{step_id, action_ref, writes}` objects (MEDULLA-DECISION-ENGINE-R704.3).
pub const PLAYBOOK_STEPS_ATTRIBUTE: &str = "steps";
/// The optional attribute a `Playbook` carries the evidence class of its
/// steps in (`claim`, `observation`, ...); a playbook that names none is a claim.
pub const PLAYBOOK_EVIDENCE_CLASS_ATTRIBUTE: &str = "evidence_class";
/// Most steps one playbook may propose.
pub const PLAYBOOK_MAX_STEPS: usize = 32;

impl AgentComponentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ModelProfile => "model_profile",
            Self::SystemPrompt => "system_prompt",
            Self::Tool => "tool",
            Self::Toolset => "toolset",
            Self::McpServer => "mcp_server",
            Self::McpPrompt => "mcp_prompt",
            Self::McpResource => "mcp_resource",
            Self::Skill => "skill",
            Self::Ontology => "ontology",
            Self::Schema => "schema",
            Self::OutputValidator => "output_validator",
            Self::Predicate => "predicate",
            Self::Shapes => "shapes",
            Self::A2aAgentCard => "a2a_agent_card",
            Self::DecisionRecord => "decision_record",
            Self::DecisionPolicy => "decision_policy",
            Self::DecisionHead => "decision_head",
            Self::FeatureSchema => "feature_schema",
            Self::Rubric => "rubric",
            Self::NlTemplate => "nl_template",
            Self::GuardrailRule => "guardrail_rule",
            Self::RuleInvariant => "rule_invariant",
            Self::RedTeamAttack => "red_team_attack",
            Self::RedTeamTransform => "red_team_transform",
            Self::RedTeamScorer => "red_team_scorer",
            Self::Playbook => "playbook",
            Self::PlannerCostHead => "planner_cost_head",
        }
    }

    /// The authorization action publishing this kind needs.
    ///
    /// Curating the four statistical catalog kinds is a DIFFERENT privilege
    /// from publishing a tool: a rubric or a fitted head decides what the
    /// engine will do, so it is administrative even though it is still a
    /// component. The mapping lives here, next to the kinds, so the capability
    /// ledger and the access classifier read the same answer.
    pub fn publish_authz_action(self) -> &'static str {
        match self {
            Self::DecisionPolicy | Self::PlannerCostHead => "admin:decision-policy",
            Self::DecisionHead => "admin:decision-head",
            Self::FeatureSchema | Self::Rubric | Self::NlTemplate => "admin:decision-catalog",
            Self::ModelProfile
            | Self::SystemPrompt
            | Self::Tool
            | Self::Toolset
            | Self::McpServer
            | Self::McpPrompt
            | Self::McpResource
            | Self::Skill
            | Self::Ontology
            | Self::Schema
            | Self::OutputValidator
            | Self::Predicate
            | Self::Shapes
            | Self::A2aAgentCard
            | Self::DecisionRecord
            | Self::GuardrailRule
            | Self::RuleInvariant
            | Self::RedTeamAttack
            | Self::RedTeamTransform
            | Self::RedTeamScorer
            | Self::Playbook => "agent:component-write",
        }
    }
}

/// Component-id prefixes no caller may publish or retire.
///
/// An `mcp:` id belongs to a connector pack import and a `decision:` id to a
/// committed decision record. Both are minted by the engine from content it
/// validated, so a caller-supplied one could only be a forgery of the
/// provenance the id itself asserts.
pub const RESERVED_COMPONENT_ID_PREFIXES: &[&str] = &["mcp:", "decision:"];

/// Whether `component_id` is engine-owned.
pub fn is_reserved_component_id(component_id: &str) -> bool {
    RESERVED_COMPONENT_ID_PREFIXES
        .iter()
        .any(|prefix| component_id.starts_with(prefix))
}

/// One pinned requirement of a component.
///
/// The `kind` is carried alongside the id so a dependency can be type-checked
/// without resolving it: a [`AgentComponentKind::Tool`] whose input schema
/// points at a [`AgentComponentKind::ModelProfile`] is rejected structurally,
/// not at run time. The `definition_digest` pins the exact revision, so a
/// dependency cannot silently change under a component that was reviewed
/// against it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ComponentDependency {
    pub component_id: String,
    pub kind: AgentComponentKind,
    pub definition_digest: String,
}

/// Which policy decides a request that names one: the engine default, a
/// published `DecisionPolicy` component pinned by revision digest, or the
/// champion of one policy id, read at serve time (MEDULLA-DECISION-ENGINE-R179.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "policy", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DecisionPolicyRef {
    /// The engine default policy.
    Default,
    /// A published `DecisionPolicy` component, pinned by revision digest.
    Pinned { component: ComponentDependency },
    /// The revision the `champion:knob_set:<policy_id>` pointer names at serve
    /// time; the engine default while no revision has been promoted.
    Champion { policy_id: String },
}

/// Where a component was ingested FROM.
///
/// Source packages and MCP servers remain the origin of skills, tools, prompts
/// and resources; EG is where they are recorded so they can be queried. That
/// split only works if the origin travels with the record: without it, "which
/// agents break if this MCP server changes?" cannot be answered, and a
/// re-ingest cannot tell an updated component from a new one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "origin", rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ComponentProvenance {
    /// Declared directly in EG; no upstream system owns it.
    Native,
    /// Ingested from a source package (an `agent-packages/*` distribution).
    SourcePackage {
        package_id: String,
        package_version: String,
    },
    /// Ingested by listing an MCP server's surface.
    ///
    /// `server` PINS the [`AgentComponentKind::McpServer`] record by
    /// `(id, kind, digest)`, so the server is one node every tool/prompt/
    /// resource it serves hangs off AND the server a record claims is the
    /// server that was reviewed. It was a bare `server_component_id: String`
    /// -- the last unpinned cross-record reference in this contract -- and an
    /// id alone is unresolvable in principle: no admission check can tell an
    /// ingest that named the reviewed server from one that named a different
    /// server, or a republished one whose tool surface has since moved.
    ///
    /// A full [`ComponentDependency`] rather than an id+digest pair, because
    /// the kind belongs inside the pin exactly as it does everywhere else
    /// here: resolution is by `(id, kind, digest)`, and carrying the kind is
    /// what lets admission refuse a provenance that names a `Toolset` where
    /// the serving server belongs instead of discovering it at execution.
    McpServer {
        server: ComponentDependency,
        /// The name the server itself uses. Distinct from `component_id`,
        /// which is EG-scoped: two servers may both expose a `search` tool.
        upstream_name: String,
    },
}

impl ComponentProvenance {
    fn validate(&self) -> Result<(), String> {
        match self {
            Self::Native => Ok(()),
            Self::SourcePackage {
                package_id,
                package_version,
            } => {
                validate_text("provenance package_id", package_id)?;
                validate_text("provenance package_version", package_version)
            }
            Self::McpServer {
                server,
                upstream_name,
            } => {
                validate_text("provenance server component_id", &server.component_id)?;
                validate_digest(
                    "provenance server definition_digest",
                    &server.definition_digest,
                )?;
                // The kind half of the pin is checked HERE as well as at
                // resolution: a provenance that names a toolset is malformed
                // whether or not a store is open, and refusing it locally keeps
                // the error legible instead of surfacing as a resolution
                // mismatch against a record that does exist.
                if server.kind != AgentComponentKind::McpServer {
                    return Err(format!(
                        "agent component provenance must pin an mcp_server component, got '{}'",
                        server.kind.as_str()
                    ));
                }
                validate_text("provenance upstream_name", upstream_name)
            }
        }
    }

    /// The component record this provenance PINS, if any.
    ///
    /// The resolver half of the pin: admission has to prove the named server
    /// exists at the pinned revision, in this tenant, under the pinned kind,
    /// exactly as it already proves `requires` does. Exposed as one accessor
    /// so a future provenance variant that pins a record cannot be added
    /// without a caller here noticing.
    pub fn pinned_component(&self) -> Option<&ComponentDependency> {
        match self {
            Self::McpServer { server, .. } => Some(server),
            Self::Native | Self::SourcePackage { .. } => None,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::SourcePackage { .. } => "source_package",
            Self::McpServer { .. } => "mcp_server",
        }
    }
}

/// Caller-supplied inputs for one component revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentComponentDraft {
    pub component_id: String,
    pub kind: AgentComponentKind,
    pub version: String,
    /// Pins the component's actual bytes, wherever they live. The bytes
    /// themselves are deliberately not stored here.
    pub content_digest: String,
    /// How to fetch those bytes. `None` for a component that is fully
    /// described by its facts (a model profile names a provider model; there
    /// is no artifact to fetch).
    #[serde(default)]
    pub content_ref: Option<String>,
    pub facts: AgentComponentFacts,
    /// Where this component came from. See [`ComponentProvenance`].
    pub provenance: ComponentProvenance,
    /// The component's own description of itself, bounded.
    ///
    /// This is INTERFACE, not content, and the distinction is what decides
    /// whether it belongs here. An MCP tool's description is what a model
    /// reads to decide whether to call it, so it is part of the tool's
    /// contract and has to be queryable. A system prompt's *body* is content
    /// and stays out; only its shape (mode, budget, variables) comes in.
    pub summary: String,
    /// Ontology terms this component is classified under -- the terms it
    /// PROVIDES. Matched against a task's required capabilities by
    /// subsumption (`crate::agent_ontology::satisfies`), which is what makes
    /// "what does an agent doing XYZ need?" a traversal rather than a prompt.
    #[serde(default)]
    pub classification: Vec<String>,
    /// What this component needs, each pinned to an exact revision.
    #[serde(default)]
    pub requires: Vec<ComponentDependency>,
    /// Capability IRIs the publisher DECLARES this component provides, as
    /// distinct from the curated `classification` above. A declaration is a
    /// claim and is recorded as one, so a decision that leans on it is
    /// classified by that claim.
    #[serde(default)]
    pub declared_capabilities: Vec<String>,
    /// Capability IRIs this component NEEDS from whatever it is assembled
    /// with. The assembly layer's coverage question is over this list.
    #[serde(default)]
    pub required_capabilities: Vec<String>,
    /// The publisher's own statement of what it requires, kept beside the
    /// curated `required_capabilities` for the same reason
    /// `declared_capabilities` is kept beside `classification`.
    #[serde(default)]
    pub declared_required_capabilities: Vec<String>,
    /// Extension point. New facts belong here until they earn a typed field,
    /// so the vocabulary can grow without a wire break.
    #[serde(default, deserialize_with = "null_as_default")]
    pub attributes: BTreeMap<String, String>,
    pub tenant_id: String,
    pub actor_scope: String,
    pub purpose_id: String,
    pub policy_digest: String,
    pub source_revision: String,
    pub source_revision_digest: String,
}

/// The component a draft names and the bytes it pins.
#[derive(Debug, Clone, Copy)]
pub struct DraftSubject<'a> {
    pub component_id: &'a str,
    pub kind: AgentComponentKind,
    pub version: &'a str,
    pub content_digest: &'a str,
    pub summary: &'a str,
}

/// Who publishes a draft, under which purpose and policy, from which source
/// revision.
#[derive(Debug, Clone, Copy)]
pub struct DraftPublication<'a> {
    pub tenant_id: &'a str,
    pub actor_scope: &'a str,
    pub purpose_id: &'a str,
    pub policy_digest: &'a str,
    pub source_revision: &'a str,
    pub source_revision_digest: &'a str,
}

/// One durable, published component revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentComponentEntry {
    pub schema_version: u16,
    pub component_id: String,
    pub kind: AgentComponentKind,
    pub version: String,
    pub content_digest: String,
    #[serde(default)]
    pub content_ref: Option<String>,
    pub facts: AgentComponentFacts,
    pub provenance: ComponentProvenance,
    pub summary: String,
    #[serde(default)]
    pub classification: Vec<String>,
    #[serde(default)]
    pub requires: Vec<ComponentDependency>,
    #[serde(default)]
    pub declared_capabilities: Vec<String>,
    #[serde(default)]
    pub required_capabilities: Vec<String>,
    #[serde(default)]
    pub declared_required_capabilities: Vec<String>,
    #[serde(default)]
    pub attributes: BTreeMap<String, String>,
    pub tenant_id: String,
    pub actor_scope: String,
    pub purpose_id: String,
    pub policy_digest: String,
    pub source_revision: String,
    pub source_revision_digest: String,
    pub entry_revision: u64,
    pub lifecycle: AgentLibraryLifecycle,
    pub definition_digest: String,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

/// The four boundaries at which an agent lifecycle record is validated, each
/// mapped to the one type that owns it (MEDULLA-DECISION-ENGINE-R168.1).
pub const LIFECYCLE_BOUNDARIES: &[(&str, &str)] = &[
    ("construction", "AgentComponentEntry::create"),
    ("transition", "check_lifecycle_transition"),
    ("persistence", "AgentLibraryStore"),
    ("serialization", "AgentLibraryLifecycle"),
];

/// The allowed lifecycle transitions of one component (MEDULLA-DECISION-ENGINE-R168.2).
///
/// `Published -> Published` is a new revision, `Published -> Retired` a
/// tombstone, `Published -> Withdrawn` a connector pack member no longer
/// served (only an `mcp:` member), `Withdrawn -> Published` its republish.
/// `Retired` is terminal. Exhaustive on purpose: a new lifecycle fails to
/// compile until its row is decided here.
pub fn check_lifecycle_transition(
    component_id: &str,
    prior: AgentLibraryLifecycle,
    next: AgentLibraryLifecycle,
) -> Result<(), String> {
    use crate::agent_library::agent_library_machine::{lifecycle_refusal_text, LifecycleFacts};
    prior
        .apply(
            AgentLibraryLifecycle::event_to(next),
            &LifecycleFacts::of_component(component_id),
        )
        .map(|_| ())
        .map_err(|refused| lifecycle_refusal_text(&refused))
}

/// Refuse a retained revision chain whose lifecycle states are not a legal path
/// (MEDULLA-DECISION-ENGINE-R168.4).
///
/// The first revision is `Published`; each later revision follows the previous
/// one by one and by an allowed transition. The engine reports the malformed
/// state and does not repair or default it.
pub fn check_lifecycle_chain(entries: &[AgentComponentEntry]) -> Result<(), String> {
    use crate::agent_library::lifecycle::LIFECYCLE_STATE_MALFORMED;
    let Some(first) = entries.first() else {
        return Ok(());
    };
    if first.lifecycle != AgentLibraryLifecycle::Published {
        return Err(format!(
            "{LIFECYCLE_STATE_MALFORMED}: revision {} of {} starts as {:?}, not published",
            first.entry_revision, first.component_id, first.lifecycle
        ));
    }
    for pair in entries.windows(2) {
        let (prior, next) = (&pair[0], &pair[1]);
        if next.component_id != prior.component_id
            || next.entry_revision != prior.entry_revision.saturating_add(1)
        {
            return Err(format!(
                "{LIFECYCLE_STATE_MALFORMED}: revision {} of {} does not follow revision {}",
                next.entry_revision, next.component_id, prior.entry_revision
            ));
        }
        check_lifecycle_transition(&next.component_id, prior.lifecycle, next.lifecycle)?;
    }
    Ok(())
}

/// The evidence class of a lifecycle transition entry (MEDULLA-DECISION-ENGINE-R168.5).
pub const LIFECYCLE_EVIDENCE_CLASS: &str = "Observation";

/// One accepted lifecycle transition, as the revision stream retains it
/// (MEDULLA-DECISION-ENGINE-R168.5): the prior lifecycle, the next lifecycle and
/// the component digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct LifecycleTransitionEntry {
    pub component_id: String,
    /// The revision that carries the transition.
    pub entry_revision: u64,
    pub prior: AgentLibraryLifecycle,
    pub next: AgentLibraryLifecycle,
    pub component_digest: String,
    pub evidence_class: String,
}

/// The transition entries of one component's revision stream, oldest first.
///
/// Every revision after the first is one accepted transition. The chain is
/// checked first, so a malformed stream yields its refusal and no entries.
pub fn lifecycle_transition_entries(
    entries: &[AgentComponentEntry],
) -> Result<Vec<LifecycleTransitionEntry>, String> {
    check_lifecycle_chain(entries)?;
    Ok(entries
        .windows(2)
        .map(|pair| LifecycleTransitionEntry {
            component_id: pair[1].component_id.clone(),
            entry_revision: pair[1].entry_revision,
            prior: pair[0].lifecycle,
            next: pair[1].lifecycle,
            component_digest: pair[1].definition_digest.clone(),
            evidence_class: LIFECYCLE_EVIDENCE_CLASS.to_string(),
        })
        .collect())
}

impl AgentComponentEntry {
    pub fn publish(
        draft: AgentComponentDraft,
        entry_revision: u64,
        published_at_ms: u64,
    ) -> Result<Self, String> {
        Self::create(
            draft,
            entry_revision,
            AgentLibraryLifecycle::Published,
            published_at_ms,
            published_at_ms,
        )
    }

    pub fn create(
        draft: AgentComponentDraft,
        entry_revision: u64,
        lifecycle: AgentLibraryLifecycle,
        created_at_ms: u64,
        updated_at_ms: u64,
    ) -> Result<Self, String> {
        draft.validate()?;
        if entry_revision == 0 {
            return Err("agent component entry revision must start at one".to_string());
        }
        if updated_at_ms < created_at_ms {
            return Err("agent component entry update time precedes creation time".to_string());
        }
        let definition_digest = definition_digest(&draft);
        let entry = Self {
            schema_version: AGENT_COMPONENT_SCHEMA_VERSION,
            component_id: draft.component_id,
            kind: draft.kind,
            version: draft.version,
            content_digest: draft.content_digest,
            content_ref: draft.content_ref,
            facts: draft.facts,
            provenance: draft.provenance,
            summary: draft.summary,
            classification: draft.classification,
            requires: draft.requires,
            declared_capabilities: draft.declared_capabilities,
            required_capabilities: draft.required_capabilities,
            declared_required_capabilities: draft.declared_required_capabilities,
            attributes: draft.attributes,
            tenant_id: draft.tenant_id,
            actor_scope: draft.actor_scope,
            purpose_id: draft.purpose_id,
            policy_digest: draft.policy_digest,
            source_revision: draft.source_revision,
            source_revision_digest: draft.source_revision_digest,
            entry_revision,
            lifecycle,
            definition_digest,
            created_at_ms,
            updated_at_ms,
        };
        entry.validate()?;
        Ok(entry)
    }

    pub fn retire(&self, entry_revision: u64, retired_at_ms: u64) -> Result<Self, String> {
        self.validate()?;
        if self.lifecycle == AgentLibraryLifecycle::Retired {
            return Err(format!(
                "{}: agent component entry is already retired",
                crate::agent_library::lifecycle::LIFECYCLE_RETIRED_TERMINAL
            ));
        }
        use crate::agent_library::agent_library_machine::{
            lifecycle_refusal_text, AgentLibraryEvent, LifecycleFacts,
        };
        let lifecycle = self
            .lifecycle
            .apply(
                AgentLibraryEvent::Retire,
                &LifecycleFacts::of_component(&self.component_id),
            )
            .map_err(|refused| lifecycle_refusal_text(&refused))?;
        if entry_revision <= self.entry_revision {
            return Err("agent component tombstone revision must advance".to_string());
        }
        let retired = Self {
            entry_revision,
            lifecycle,
            updated_at_ms: retired_at_ms,
            ..self.clone()
        };
        retired.validate()?;
        Ok(retired)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != AGENT_COMPONENT_SCHEMA_VERSION {
            return Err("agent component entry schema version is unsupported".to_string());
        }
        self.as_draft().validate()?;
        if self.entry_revision == 0 {
            return Err("agent component entry revision must start at one".to_string());
        }
        if !is_digest(&self.definition_digest) {
            return Err("agent component definition_digest is not a sha256 digest".to_string());
        }
        // Only a connector pack's own members can be withdrawn: withdrawal is
        // the pack importer saying "this entry is no longer served", and no
        // other publisher has that authority over a component id.
        if self.lifecycle == AgentLibraryLifecycle::Withdrawn
            && !self.component_id.starts_with("mcp:")
        {
            return Err(
                "WITHDRAWN_NOT_ALLOWED: only a connector pack member may be withdrawn".to_string(),
            );
        }
        let draft = self.as_draft();
        if self.definition_digest != definition_digest(&draft)
            && self.definition_digest != digest_with(&draft, DigestVersion::V3)
        {
            return Err("agent component definition_digest does not match its definition".into());
        }
        Ok(())
    }

    pub fn as_draft(&self) -> AgentComponentDraft {
        AgentComponentDraft {
            component_id: self.component_id.clone(),
            kind: self.kind,
            version: self.version.clone(),
            content_digest: self.content_digest.clone(),
            content_ref: self.content_ref.clone(),
            facts: self.facts.clone(),
            provenance: self.provenance.clone(),
            summary: self.summary.clone(),
            classification: self.classification.clone(),
            requires: self.requires.clone(),
            declared_capabilities: self.declared_capabilities.clone(),
            required_capabilities: self.required_capabilities.clone(),
            declared_required_capabilities: self.declared_required_capabilities.clone(),
            attributes: self.attributes.clone(),
            tenant_id: self.tenant_id.clone(),
            actor_scope: self.actor_scope.clone(),
            purpose_id: self.purpose_id.clone(),
            policy_digest: self.policy_digest.clone(),
            source_revision: self.source_revision.clone(),
            source_revision_digest: self.source_revision_digest.clone(),
        }
    }
}

impl AgentComponentDraft {
    /// A native draft with opaque facts that declares nothing selectable: no
    /// content ref, classification, requirements, capabilities or attributes.
    /// Engine-written records (a committed decision) and fixtures start here
    /// and add what they carry with struct-update syntax, so a new mandatory
    /// draft field is one line here rather than one at every builder.
    pub fn bare(subject: DraftSubject<'_>, publication: DraftPublication<'_>) -> Self {
        Self {
            component_id: subject.component_id.to_string(),
            kind: subject.kind,
            version: subject.version.to_string(),
            content_digest: subject.content_digest.to_string(),
            content_ref: None,
            facts: AgentComponentFacts::Opaque,
            provenance: ComponentProvenance::Native,
            summary: subject.summary.to_string(),
            classification: Vec::new(),
            requires: Vec::new(),
            declared_capabilities: Vec::new(),
            required_capabilities: Vec::new(),
            declared_required_capabilities: Vec::new(),
            attributes: BTreeMap::new(),
            tenant_id: publication.tenant_id.to_string(),
            actor_scope: publication.actor_scope.to_string(),
            purpose_id: publication.purpose_id.to_string(),
            policy_digest: publication.policy_digest.to_string(),
            source_revision: publication.source_revision.to_string(),
            source_revision_digest: publication.source_revision_digest.to_string(),
        }
    }

    /// Every L1 record this component pins: what it `requires`, plus the MCP
    /// server its provenance names.
    ///
    /// One list rather than two call sites, so admission cannot resolve one
    /// pin set and silently miss the other -- which is exactly how the
    /// provenance reference stayed unresolved while `requires` was resolved.
    pub fn pinned_components(&self) -> Vec<&ComponentDependency> {
        let mut all: Vec<&ComponentDependency> = self.requires.iter().collect();
        all.extend(self.provenance.pinned_component());
        all
    }

    pub fn validate(&self) -> Result<(), String> {
        validation::validate_draft(self)
    }
}

/// Which digest input set a definition digest was minted under.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DigestVersion {
    /// Read-compatibility only: includes `SourcePackage.package_version`.
    V3,
    /// Every new write: package version is provenance, not identity.
    V4,
}

/// The digest every new write mints.
fn definition_digest(draft: &AgentComponentDraft) -> String {
    digest_with(draft, DigestVersion::V4)
}

fn digest_with(draft: &AgentComponentDraft, version: DigestVersion) -> String {
    let mut hasher = Sha256::new();
    hasher.update(match version {
        DigestVersion::V3 => AGENT_COMPONENT_DIGEST_DOMAIN_V3,
        DigestVersion::V4 => AGENT_COMPONENT_DIGEST_DOMAIN,
    });
    put_text(&mut hasher, &draft.component_id);
    put_text(&mut hasher, draft.kind.as_str());
    put_text(&mut hasher, &draft.version);
    put_text(&mut hasher, &draft.content_digest);
    put_opt_text(&mut hasher, draft.content_ref.as_deref());
    put_facts(&mut hasher, &draft.facts);
    put_provenance(&mut hasher, &draft.provenance, version);
    put_text(&mut hasher, &draft.summary);
    let mut classification = draft.classification.clone();
    classification.sort();
    put_names(&mut hasher, &classification);
    // Sorted: two callers that declared the same requirements in a different
    // order have declared the SAME component, and a digest that disagreed
    // would make an otherwise identical publish a different revision.
    let mut requires = draft.requires.clone();
    requires.sort();
    hasher.update((requires.len() as u64).to_be_bytes());
    for dependency in &requires {
        put_text(&mut hasher, &dependency.component_id);
        put_text(&mut hasher, dependency.kind.as_str());
        put_text(&mut hasher, &dependency.definition_digest);
    }
    put_capability_lists(&mut hasher, draft);
    hasher.update((draft.attributes.len() as u64).to_be_bytes());
    for (name, value) in &draft.attributes {
        put_text(&mut hasher, name);
        put_text(&mut hasher, value);
    }
    put_text(&mut hasher, &draft.tenant_id);
    put_text(&mut hasher, &draft.actor_scope);
    put_text(&mut hasher, &draft.purpose_id);
    put_text(&mut hasher, &draft.policy_digest);
    put_text(&mut hasher, &draft.source_revision);
    put_text(&mut hasher, &draft.source_revision_digest);
    format!("{DIGEST_PREFIX}{}", hex::encode(hasher.finalize()))
}

// Absent fields emit no bytes, retaining the existing v3/v4 digest vectors.
fn put_measured_fact(hasher: &mut Sha256, field: &str, value: &str, reference: &ObservationRef) {
    put_text(hasher, field);
    put_text(hasher, value);
    put_text(hasher, &reference.evaluation_id);
    put_text(hasher, &reference.digest);
}

/// Absent declarations add no bytes to either legacy component digest version.
fn put_input_capabilities(hasher: &mut Sha256, capabilities: Option<&ModelInputCapabilities>) {
    let Some(capabilities) = capabilities else {
        return;
    };
    put_text(hasher, "input_capabilities");
    let mut media_types = capabilities.media_types.clone();
    media_types.sort();
    hasher.update((media_types.len() as u64).to_be_bytes());
    for media_type in media_types {
        put_text(hasher, media_type.as_str());
    }
    hasher.update(capabilities.max_aggregate_bytes.to_be_bytes());
    hasher.update(capabilities.max_parts.to_be_bytes());
}

/// Absent controls add no bytes to either component digest version.
fn put_reasoning_controls(
    hasher: &mut Sha256,
    controls: Option<&medulla_method_contract::reasoning::ReasoningControls>,
) {
    let Some(controls) = controls else {
        return;
    };
    put_text(hasher, "reasoning_controls");
    put_text(hasher, controls.form.as_str());
    hasher.update((controls.values.len() as u64).to_be_bytes());
    for value in &controls.values {
        put_text(hasher, value);
    }
    hasher.update([u8::from(controls.can_switch_off)]);
    put_opt_text(hasher, controls.default_value.as_deref());
    hasher.update((controls.strengths.len() as u64).to_be_bytes());
    for strength in &controls.strengths {
        put_text(hasher, strength);
    }
}

fn put_facts(hasher: &mut Sha256, facts: &AgentComponentFacts) {
    put_text(hasher, facts.label());
    match facts {
        AgentComponentFacts::ModelProfile {
            provider,
            model_identity,
            context_window_tokens,
            max_output_tokens,
            supports_tools,
            supports_structured_output,
            supports_vision,
            modalities,
            cost,
            latency_declared,
            latency_observed_ref,
            shell_proficiency,
            stopping_behaviour,
            input_capabilities,
            reasoning_controls,
        } => {
            put_text(hasher, provider);
            put_text(hasher, model_identity);
            hasher.update(context_window_tokens.to_be_bytes());
            hasher.update(max_output_tokens.to_be_bytes());
            hasher.update([
                u8::from(*supports_tools),
                u8::from(*supports_structured_output),
                u8::from(*supports_vision),
            ]);
            put_selection_facts(hasher, modalities, cost.as_ref(), latency_declared.as_ref());
            put_opt_text(
                hasher,
                latency_observed_ref
                    .as_ref()
                    .map(|r| r.evaluation_id.as_str()),
            );
            put_opt_text(
                hasher,
                latency_observed_ref.as_ref().map(|r| r.digest.as_str()),
            );
            put_input_capabilities(hasher, input_capabilities.as_ref());
            put_reasoning_controls(hasher, reasoning_controls.as_deref());
            if let Some(fact) = shell_proficiency {
                put_measured_fact(
                    hasher,
                    "shell_proficiency",
                    fact.value.as_str(),
                    &fact.evaluation_run_ref,
                );
            }
            if let Some(fact) = stopping_behaviour {
                put_measured_fact(
                    hasher,
                    "stopping_behaviour",
                    fact.value.as_str(),
                    &fact.evaluation_run_ref,
                );
            }
        }
        AgentComponentFacts::SystemPrompt {
            prompt_mode,
            token_estimate,
            variables,
            body_sha256,
            schema_revision,
        } => {
            put_text(
                hasher,
                match prompt_mode {
                    PromptMode::Static => "static",
                    PromptMode::Dynamic => "dynamic",
                },
            );
            hasher.update(token_estimate.to_be_bytes());
            put_names(hasher, variables);
            // Pins hash only when set, so an unpinned prompt keeps its digest.
            if let (Some(body), Some(revision)) = (body_sha256, schema_revision) {
                put_text(hasher, "blueprint_pins");
                put_text(hasher, body);
                hasher.update(revision.to_be_bytes());
            }
        }
        AgentComponentFacts::Tool {
            effect,
            required_scopes,
            input_schema_digest,
            output_schema_digest,
            read_only_hint,
            destructive_hint,
            idempotent_hint,
            open_world_hint,
            modalities,
            cost,
            latency_declared,
            side_effects,
            declared_by,
            schema_tokens,
            read_only_unproven,
        } => {
            put_text(
                hasher,
                match effect {
                    ToolEffect::Read => "read",
                    ToolEffect::Write => "write",
                },
            );
            put_names(hasher, required_scopes);
            put_opt_text(hasher, input_schema_digest.as_deref());
            put_opt_text(hasher, output_schema_digest.as_deref());
            put_tristate(hasher, *read_only_hint);
            put_tristate(hasher, *destructive_hint);
            put_tristate(hasher, *idempotent_hint);
            put_tristate(hasher, *open_world_hint);
            put_selection_facts(hasher, modalities, cost.as_ref(), latency_declared.as_ref());
            put_tool_harness_facts(
                hasher,
                *side_effects,
                *declared_by,
                *schema_tokens,
                *read_only_unproven,
            );
        }
        AgentComponentFacts::Toolset { transport } => put_text(
            hasher,
            match transport {
                ToolsetTransport::Mcp => "mcp",
                ToolsetTransport::Function => "function",
                ToolsetTransport::Skill => "skill",
            },
        ),
        AgentComponentFacts::Opaque => {}
    }
}

fn put_provenance(hasher: &mut Sha256, provenance: &ComponentProvenance, version: DigestVersion) {
    put_text(hasher, provenance.label());
    match provenance {
        ComponentProvenance::Native => {}
        ComponentProvenance::SourcePackage {
            package_id,
            package_version,
        } => {
            put_text(hasher, package_id);
            if version == DigestVersion::V3 {
                put_text(hasher, package_version);
            }
        }
        ComponentProvenance::McpServer {
            server,
            upstream_name,
        } => {
            put_text(hasher, &server.component_id);
            put_text(hasher, server.kind.as_str());
            put_text(hasher, &server.definition_digest);
            put_text(hasher, upstream_name);
        }
    }
}

/// The three capability lists, each sorted, so two callers that declared the
/// same capabilities in a different order have declared the SAME component.
fn put_capability_lists(hasher: &mut Sha256, draft: &AgentComponentDraft) {
    for names in [
        &draft.declared_capabilities,
        &draft.required_capabilities,
        &draft.declared_required_capabilities,
    ] {
        let mut sorted = names.clone();
        sorted.sort();
        put_names(hasher, &sorted);
    }
}

/// Absent, false and true are three distinct values in the digest, so an
/// unknown hint can never hash the same as a declared `false`.
fn put_tristate(hasher: &mut Sha256, value: Option<bool>) {
    hasher.update([match value {
        None => 0u8,
        Some(false) => 1,
        Some(true) => 2,
    }]);
}

/// The three selection facts BOTH selectable kinds carry. One writer, so a
/// model profile and a tool cannot digest the same declared cost differently.
fn put_selection_facts(
    hasher: &mut Sha256,
    modalities: &ModalityFacts,
    cost: Option<&CostFacts>,
    latency: Option<&DeclaredLatency>,
) {
    put_names(hasher, &modalities.input);
    put_names(hasher, &modalities.output);
    match cost {
        None => hasher.update([0u8]),
        Some(cost) => {
            hasher.update([1u8]);
            put_text(hasher, &cost.declared.currency);
            for price in [
                cost.declared.per_call_micros,
                cost.declared.input_per_mtok_micros,
                cost.declared.output_per_mtok_micros,
            ] {
                hasher.update(price.unwrap_or_default().to_be_bytes());
                hasher.update([u8::from(price.is_some())]);
            }
            put_price_source(hasher, &cost.price_source);
            put_text(hasher, quality_token(cost.quality));
        }
    }
    match latency {
        None => hasher.update([0u8]),
        Some(latency) => {
            hasher.update([1u8]);
            hasher.update(latency.p50_ms.to_be_bytes());
            hasher.update(latency.p95_ms.to_be_bytes());
        }
    }
}

fn put_price_source(hasher: &mut Sha256, source: &PriceSource) {
    match source {
        PriceSource::Publisher => put_text(hasher, "publisher"),
        PriceSource::ConnectorPack {
            connector,
            entry_digest,
        } => {
            put_text(hasher, "connector_pack");
            put_text(hasher, connector);
            put_text(hasher, entry_digest);
        }
        PriceSource::Operator { reference } => {
            put_text(hasher, "operator");
            put_text(hasher, reference);
        }
    }
}

fn quality_token(quality: FactQuality) -> &'static str {
    match quality {
        FactQuality::Measured => "measured",
        FactQuality::Estimated => "estimated",
        FactQuality::Declared => "declared",
        FactQuality::Unavailable => "unavailable",
    }
}

/// The harness tool facts, each framed by name and written only when present,
/// so a tool that declares none keeps its existing digest.
fn put_tool_harness_facts(
    hasher: &mut Sha256,
    side_effects: Option<ToolSideEffects>,
    declared_by: Option<ToolFactDeclarer>,
    schema_tokens: Option<u32>,
    read_only_unproven: bool,
) {
    if let Some(side_effects) = side_effects {
        put_text(hasher, "side_effects");
        put_text(hasher, side_effects.as_str());
    }
    if let Some(declared_by) = declared_by {
        put_text(hasher, "declared_by");
        put_text(hasher, declared_by.as_str());
    }
    if let Some(tokens) = schema_tokens {
        put_text(hasher, "schema_tokens");
        hasher.update(tokens.to_be_bytes());
    }
    if read_only_unproven {
        put_text(hasher, "read_only_unproven");
    }
}

fn put_text(hasher: &mut Sha256, value: &str) {
    hasher.update((value.len() as u64).to_be_bytes());
    hasher.update(value.as_bytes());
}

fn put_opt_text(hasher: &mut Sha256, value: Option<&str>) {
    match value {
        None => hasher.update([0u8]),
        Some(text) => {
            hasher.update([1u8]);
            put_text(hasher, text);
        }
    }
}

fn put_names(hasher: &mut Sha256, names: &[String]) {
    hasher.update((names.len() as u64).to_be_bytes());
    for name in names {
        put_text(hasher, name);
    }
}

fn validate_names(field: &str, names: &[String], limit: usize) -> Result<(), String> {
    if names.len() > limit {
        return Err(format!("agent component {field} exceeds its item limit"));
    }
    let mut unique = BTreeSet::new();
    for name in names {
        validate_text(field, name)?;
        if !unique.insert(name) {
            return Err(format!("agent component {field} contains a duplicate"));
        }
    }
    Ok(())
}

fn is_digest(value: &str) -> bool {
    let Some(encoded) = value.strip_prefix(DIGEST_PREFIX) else {
        return false;
    };
    encoded.len() == 64
        && encoded
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn validate_digest(field: &str, value: &str) -> Result<(), String> {
    if !is_digest(value) {
        return Err(format!("agent component {field} is not a sha256 digest"));
    }
    Ok(())
}

fn validate_text(field: &str, value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > MAX_TEXT_BYTES
        || value.trim() != value
        || value.chars().any(char::is_control)
    {
        return Err(format!("agent component {field} is invalid"));
    }
    Ok(())
}

/// Which durable mutation a component operation performs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AgentComponentMutationKind {
    Publish,
    Retire,
    /// A pack entry that vanished from its connector's current pack. Unlike
    /// `Retire` this is REVERSIBLE: the entry coming back republishes it.
    Withdraw,
    /// A withdrawn pack entry returning in a later import.
    Republish,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentComponentPublishRequest {
    /// Shared with the other two layers: components are published into the
    /// same owner as the agents and graphs that reference them, so they share
    /// its mutation context rather than growing a parallel copy of it.
    pub context: crate::agent_library::AgentLibraryMutationContext,
    pub component: AgentComponentDraft,
    /// `sha256:<hex>` of the evaluation receipt that qualified this revision.
    /// REQUIRED for [`AgentComponentKind::DecisionHead`]: a head decides what
    /// the engine does, so publishing one without the receipt that measured it
    /// is the one case where "we can evaluate it later" is not recoverable.
    #[serde(default)]
    pub evaluation_receipt_digest: Option<String>,
    /// The engine-owned body this revision commits with (MEDULLA-TYPED-PACKS-R002.7,
    /// MEDULLA-TYPED-PACKS-R100.100). Present only with a body kind the draft names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<ComponentBody>,
}

/// The one body a publish stages in the engine body store. Its SHA-256 is the draft's
/// `content_digest`, so the revision, the head and the body holder commit together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "text", rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ComponentBody {
    /// The blueprint of a pinned system prompt as canonical JSON text: the exact bytes
    /// `body_sha256` pins.
    PromptBlueprint(String),
    /// The SKILL.md source of a skill component, byte for byte.
    SkillSource(String),
}

impl ComponentBody {
    /// The body's bytes.
    pub fn text(&self) -> &str {
        match self {
            Self::PromptBlueprint(text) | Self::SkillSource(text) => text,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentComponentRetireRequest {
    pub context: crate::agent_library::AgentLibraryMutationContext,
    pub component_id: String,
}

/// Typed component wire operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AgentComponentOp {
    /// Boxed for the same reason as the other two layers: a publish request
    /// carries a whole draft and would otherwise set the size of every
    /// `Method`.
    Publish {
        request: Box<AgentComponentPublishRequest>,
    },
    Retire {
        request: AgentComponentRetireRequest,
    },
    Current {
        tenant_id: String,
        component_id: String,
    },
    History {
        tenant_id: String,
        component_id: String,
    },
    Status {
        request: AgentComponentStatusRequest,
    },
    /// Capability search -- the query this layer exists for.
    Search {
        request: AgentComponentSearchRequest,
    },
    /// Read one revision's engine-owned bytes back, digest-verified.
    Content {
        request: AgentComponentContentRequest,
    },
    /// Admit one skill upgrade against the contracts its consumers declared, or re-check a
    /// held admission (MEDULLA-TYPED-PACKS-R100.101).
    AdmitSkillUpgrade { request: SkillAdmissionRequest },
    /// Edit one skill's SKILL.md by byte-range patches over its original bytes and publish
    /// the result as the next revision (MEDULLA-TYPED-PACKS-R100.100). Boxed like the import
    /// carrier.
    EditSkillSource {
        request: Box<SkillSourceEditRequest>,
    },
    /// Export one pinned revision as a native blueprint (MEDULLA-TYPED-PACKS-R094.2).
    ExportBlueprint {
        request: AgentComponentBlueprintExportRequest,
    },
    /// Import one edited blueprint as the next revision of a native prompt
    /// (MEDULLA-TYPED-PACKS-R094.3). Boxed: the envelope carries a whole entry and a body.
    ImportBlueprint {
        request: Box<BlueprintImportRequest>,
    },
    /// Store one optimization proposal against a component, with no authority
    /// (MEDULLA-TYPED-PACKS-R094.6). Boxed like the import carrier.
    StoreProposal {
        request: Box<BlueprintProposalRequest>,
    },
    /// Render one pinned prompt revision with its variables and return the bytes with a
    /// receipt (MEDULLA-TYPED-PACKS-R002.9).
    Render { request: PromptRenderRequest },
    /// Check a render receipt against its pins, the live head and the verified scope
    /// (MEDULLA-TYPED-PACKS-R002.13).
    VerifyRender { receipt: PromptRenderReceipt },
    /// Record the receipt of an approved repository-source effect on the component
    /// revision it exported (MEDULLA-TYPED-PACKS-R094.8).
    RecordSourceEffect {
        tenant_id: String,
        component_id: String,
        revision: u64,
        repository: String,
        path: String,
        effect_revision: String,
        request_digest: String,
        receipt_digest: String,
    },
}

impl AgentComponentOp {
    pub fn is_mutation(&self) -> bool {
        matches!(
            self,
            Self::Publish { .. }
                | Self::Retire { .. }
                | Self::AdmitSkillUpgrade { .. }
                | Self::RecordSourceEffect { .. }
                | Self::ImportBlueprint { .. }
                | Self::EditSkillSource { .. }
                | Self::StoreProposal { .. }
        )
    }

    /// The authorization action this operation needs.
    ///
    /// Publishing is kind-dependent: the four statistical catalog kinds are
    /// administrative (see [`AgentComponentKind::publish_authz_action`]), the
    /// rest are ordinary component writes. Everything else here is a read.
    pub fn authz_action(&self) -> &'static str {
        match self {
            Self::Publish { request } => request.component.kind.publish_authz_action(),
            Self::ImportBlueprint { request } => request.envelope.entry.kind.publish_authz_action(),
            Self::EditSkillSource { .. } => AgentComponentKind::Skill.publish_authz_action(),
            Self::Retire { .. }
            | Self::AdmitSkillUpgrade { .. }
            | Self::StoreProposal { .. }
            | Self::RecordSourceEffect { .. } => "agent:component-write",
            Self::Current { .. }
            | Self::History { .. }
            | Self::Status { .. }
            | Self::Search { .. }
            | Self::Content { .. }
            | Self::Render { .. }
            | Self::VerifyRender { .. }
            | Self::ExportBlueprint { .. } => "agent:component-read",
        }
    }

    pub fn tenant_id(&self) -> &str {
        component_op_tenant_id(self)
    }

    /// The receipt a `RecordSourceEffect` carries, as the one stored shape.
    pub fn source_effect_receipt(&self) -> Option<SourceEffectReceipt> {
        match self {
            Self::RecordSourceEffect {
                tenant_id,
                component_id,
                revision,
                repository,
                path,
                effect_revision,
                request_digest,
                receipt_digest,
            } => Some(SourceEffectReceipt {
                tenant_id: tenant_id.clone(),
                component_id: component_id.clone(),
                revision: *revision,
                repository: repository.clone(),
                path: path.clone(),
                effect_revision: effect_revision.clone(),
                request_digest: request_digest.clone(),
                receipt_digest: receipt_digest.clone(),
            }),
            _ => None,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Publish { request } => validate_publish(request),
            Self::Retire { request } => {
                request.context.validate()?;
                validate_text("component_id", &request.component_id)?;
                refuse_reserved_id(&request.component_id)
            }
            Self::Status { request } => {
                request.context.validate()?;
                validate_text("component_id", &request.component_id)
            }
            Self::Search { request } => request.validate(),
            Self::AdmitSkillUpgrade { request } => request.validate(),
            Self::EditSkillSource { request } => {
                request.validate()?;
                refuse_reserved_id(&request.component_id)
            }
            Self::Content { request } => {
                validate_text("tenant_id", &request.tenant_id)?;
                validate_text("component_id", &request.component_id)
            }
            Self::RecordSourceEffect { .. } => match self.source_effect_receipt() {
                Some(receipt) => receipt.validate(),
                None => Ok(()),
            },
            Self::ExportBlueprint { request } => {
                validate_text("tenant_id", &request.tenant_id)?;
                validate_text("component_id", &request.component_id)?;
                if request.entry_revision == 0 {
                    return Err(
                        "INVALID_ARGUMENT: a blueprint export is pinned to a revision of at least 1"
                            .to_string(),
                    );
                }
                Ok(())
            }
            Self::ImportBlueprint { request } => {
                request.context.validate()?;
                validate_text("component_id", &request.envelope.entry.component_id)?;
                refuse_reserved_id(&request.envelope.entry.component_id)?;
                if request
                    .context
                    .expected_revision
                    .is_none_or(|base| base == 0)
                {
                    return Err(
                        "INVALID_ARGUMENT: a blueprint import names its base revision (\
                         expected_revision of at least 1)"
                            .to_string(),
                    );
                }
                Ok(())
            }
            Self::StoreProposal { request } => request.validate(),
            Self::VerifyRender { receipt } => {
                validate_text("tenant_id", &receipt.identity.tenant_id)?;
                validate_text("component_id", &receipt.identity.component_id)
            }
            Self::Render { request } => {
                validate_text("tenant_id", &request.tenant_id)?;
                validate_text("component_id", &request.component_id)?;
                if request.revision == 0 {
                    return Err(
                        "INVALID_ARGUMENT: a prompt render is pinned to a revision of at least 1"
                            .to_string(),
                    );
                }
                Ok(())
            }
            Self::Current {
                tenant_id,
                component_id,
            }
            | Self::History {
                tenant_id,
                component_id,
            } => {
                validate_text("tenant_id", tenant_id)?;
                validate_text("component_id", component_id)
            }
        }
    }
}

/// Where each operation carries the tenant it names.
///
/// A free resolver rather than a method body, so the op's classifiers
/// ([`AgentComponentOp::is_mutation`], [`AgentComponentOp::authz_action`],
/// [`AgentComponentOp::tenant_id`]) each stay a one-line statement of WHICH
/// walk they are -- the same shape the digest and validation walks in this file
/// already have.
fn component_op_tenant_id(op: &AgentComponentOp) -> &str {
    match op {
        AgentComponentOp::Publish { request } => &request.context.tenant_id,
        AgentComponentOp::Retire { request } => &request.context.tenant_id,
        AgentComponentOp::Status { request } => &request.context.tenant_id,
        AgentComponentOp::Search { request } => &request.tenant_id,
        AgentComponentOp::Content { request } => &request.tenant_id,
        AgentComponentOp::ExportBlueprint { request } => &request.tenant_id,
        AgentComponentOp::ImportBlueprint { request } => &request.context.tenant_id,
        AgentComponentOp::StoreProposal { request } => &request.context.tenant_id,
        AgentComponentOp::EditSkillSource { request } => &request.context.tenant_id,
        AgentComponentOp::Render { request } => &request.tenant_id,
        AgentComponentOp::VerifyRender { receipt } => &receipt.identity.tenant_id,
        AgentComponentOp::RecordSourceEffect { tenant_id, .. } => tenant_id,
        AgentComponentOp::AdmitSkillUpgrade { request } => &request.tenant_id,
        AgentComponentOp::Current { tenant_id, .. }
        | AgentComponentOp::History { tenant_id, .. } => tenant_id,
    }
}

/// Refuse an engine-owned component id by name.
///
/// `RESERVED_COMPONENT_ID` rather than a generic validation error, because the
/// caller's mistake is a category error about who owns the id, and a message
/// about "invalid characters" would send them looking in the wrong place.
fn refuse_reserved_id(component_id: &str) -> Result<(), String> {
    if is_reserved_component_id(component_id) {
        return Err(format!(
            "RESERVED_COMPONENT_ID: '{component_id}' is minted by the engine and cannot be \
             published or retired by a caller"
        ));
    }
    Ok(())
}

fn validate_publish(request: &AgentComponentPublishRequest) -> Result<(), String> {
    request.context.validate()?;
    request.component.validate()?;
    if request.context.tenant_id != request.component.tenant_id {
        return Err(
            "agent component publish context tenant does not match the component's".to_string(),
        );
    }
    refuse_reserved_id(&request.component.component_id)?;
    if request.component.kind == AgentComponentKind::DecisionRecord {
        return Err(
            "FORBIDDEN_COMPONENT_KIND: a decision record is committed by DecisionCommit, never \
             published directly"
                .to_string(),
        );
    }
    validate_receipt_digest(request)
}

fn validate_receipt_digest(request: &AgentComponentPublishRequest) -> Result<(), String> {
    let head = request.component.kind == AgentComponentKind::DecisionHead;
    match (&request.evaluation_receipt_digest, head) {
        (None, true) => Err(
            "EVALUATION_RECEIPT_REQUIRED: publishing a decision head needs the digest of the \
             evaluation receipt that qualified it"
                .to_string(),
        ),
        (Some(digest), _) => validate_digest("evaluation_receipt_digest", digest),
        (None, false) => Ok(()),
    }
}

/// The versioned graph identity of one blueprint prompt revision.
///
/// Derived, never stored: publish assigns `entry_revision`, then
/// [`PromptBlueprintIdentity::derive`] reads the pins off the facts. Changing
/// either pin changes the identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PromptBlueprintIdentity {
    pub tenant_id: String,
    pub component_id: String,
    pub entry_revision: u64,
    pub schema_revision: u32,
    /// 64 lowercase hex characters.
    pub body_sha256: String,
    pub provenance: ComponentProvenance,
}

impl PromptBlueprintIdentity {
    /// Derive the identity of a blueprint prompt. Refuses with
    /// `PROMPT_IDENTITY_INVALID` for non-prompt facts, missing or unpaired
    /// pins, an unsupported schema revision or invalid ids.
    pub fn derive(
        tenant_id: &str,
        component_id: &str,
        entry_revision: u64,
        facts: &AgentComponentFacts,
        provenance: &ComponentProvenance,
    ) -> Result<Self, String> {
        let invalid = |why: &str| format!("{PROMPT_IDENTITY_INVALID}: {why}");
        let AgentComponentFacts::SystemPrompt {
            body_sha256,
            schema_revision,
            ..
        } = facts
        else {
            return Err(invalid("only a system prompt has a blueprint identity"));
        };
        facts::validate_prompt_pins(body_sha256.as_deref(), *schema_revision)?;
        let (Some(body_sha256), Some(schema_revision)) = (body_sha256, schema_revision) else {
            return Err(invalid(
                "a blueprint prompt carries body_sha256 and schema_revision",
            ));
        };
        validate_text("tenant_id", tenant_id).map_err(|e| invalid(&e))?;
        validate_text("component_id", component_id).map_err(|e| invalid(&e))?;
        if entry_revision == 0 {
            return Err(invalid("entry_revision must be assigned by publish"));
        }
        provenance.validate().map_err(|e| invalid(&e))?;
        Ok(Self {
            tenant_id: tenant_id.to_string(),
            component_id: component_id.to_string(),
            entry_revision,
            schema_revision: *schema_revision,
            body_sha256: body_sha256.clone(),
            provenance: provenance.clone(),
        })
    }

    /// The identity of a published entry, when it is a pinned blueprint prompt.
    pub fn of_entry(entry: &AgentComponentEntry) -> Option<Self> {
        match &entry.facts {
            AgentComponentFacts::SystemPrompt {
                body_sha256: Some(_),
                schema_revision: Some(_),
                ..
            } => Self::derive(
                &entry.tenant_id,
                &entry.component_id,
                entry.entry_revision,
                &entry.facts,
                &entry.provenance,
            )
            .ok(),
            _ => None,
        }
    }
}

/// Frame the pins of one prompt revision as unambiguous bytes.
///
/// Each field is a big-endian `u32` length then its bytes, in a fixed order:
/// tenant, component, entry revision, schema revision, body hash. Rendering
/// binds these bytes into its digest and receipt verification recomputes
/// them, so both sides share this one function.
pub fn frame_pins(identity: &PromptBlueprintIdentity) -> Vec<u8> {
    let entry_revision = identity.entry_revision.to_be_bytes();
    let schema_revision = identity.schema_revision.to_be_bytes();
    let fields: [&[u8]; 5] = [
        identity.tenant_id.as_bytes(),
        identity.component_id.as_bytes(),
        &entry_revision,
        &schema_revision,
        identity.body_sha256.as_bytes(),
    ];
    let mut framed = Vec::with_capacity(fields.iter().map(|f| f.len() + 4).sum());
    for field in fields {
        let len = u32::try_from(field.len()).unwrap_or(u32::MAX);
        framed.extend_from_slice(&len.to_be_bytes());
        framed.extend_from_slice(field);
    }
    framed
}

/// Format identity (RF-ADR-006) of [`PromptRenderResult`].
pub const PROMPT_RENDER_SCHEMA_VERSION: u16 = 1;

/// Render one pinned prompt revision (MEDULLA-TYPED-PACKS-R002.9). The request
/// pins the tenant, the prompt revision, the schema revision and the variables.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PromptRenderRequest {
    pub tenant_id: String,
    pub component_id: String,
    pub revision: u64,
    pub schema_revision: u32,
    #[serde(default)]
    pub variables: BTreeMap<String, serde_json::Value>,
}

/// The receipt one render returns: the pins it rendered under, the digest of
/// the variables, the verified tenant scope, and the digest over all three.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PromptRenderReceipt {
    pub identity: PromptBlueprintIdentity,
    /// 64 lowercase hex characters: SHA-256 of the canonical variables JSON.
    pub variables_digest: String,
    pub scope: String,
    /// 64 lowercase hex characters, from [`receipt_digest`].
    pub receipt_digest: String,
}

/// One render: the bytes, their digest and the receipt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PromptRenderResult {
    pub schema_version: u16,
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "contract-schema", schemars(with = "Vec<u8>"))]
    pub bytes: Vec<u8>,
    /// 64 lowercase hex characters: SHA-256 of `bytes`.
    pub render_digest: String,
    pub receipt: PromptRenderReceipt,
}

/// Refusal when a render receipt does not match its pins, the live head or the
/// verified scope (MEDULLA-TYPED-PACKS-R002.13).
pub const PROMPT_RECEIPT_INVALID: &str = "PROMPT_RECEIPT_INVALID";

/// The served prompt-family refusal codes the payload table (`facts::PROMPT_REFUSALS`,
/// R001.7) does not hold: the render refusals of R001.8 and R002.9, the receipt
/// refusal of R002.10 and R002.13, and the proposal refusal of R094.6.
/// `error_registry::declared_error_code` and the `AgentComponent` method error
/// set consume it, so a served refusal reaches the caller with its own code
/// instead of an unclassified INTERNAL. The three render codes mirror
/// `medulla_compute_assemble::assemble::prompt::RefusalCode` (PROMPT_OUTPUT_TOO_LARGE
/// already rides the payload table).
pub const PROMPT_SERVED_REFUSALS: &[&str] = &[
    "PROMPT_VARIABLE_MISSING",
    "PROMPT_VARIABLE_UNKNOWN",
    "PROMPT_PIN_UNRESOLVED",
    PROMPT_RECEIPT_INVALID,
    PROPOSAL_SELF_APPROVED,
];

/// No new work for an agent whose system prompt was retired (MEDULLA-TYPED-PACKS-R106.14).
pub const AGENT_PROMPT_RETIRED: &str = "AGENT_PROMPT_RETIRED";
/// No new work for an agent that a pack's template made when its prompt said less than it does now
/// (MEDULLA-TYPED-PACKS-R106.14).
pub const AGENT_LIMITS_TIGHTENED: &str = "AGENT_LIMITS_TIGHTENED";

/// The answer to a receipt check that passed. A receipt that fails is refused
/// with [`PROMPT_RECEIPT_INVALID`] instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PromptReceiptVerdict {
    pub ok: bool,
}

/// The digest a render receipt carries: SHA-256 over the framed pins
/// ([`frame_pins`]), then the variables digest and the scope, each as a
/// big-endian `u32` length and its bytes. One pure function, so the renderer
/// that issues a receipt and the check that verifies it agree
/// (MEDULLA-TYPED-PACKS-R002.9, R002.13).
pub fn receipt_digest(
    identity: &PromptBlueprintIdentity,
    variables_digest: &str,
    scope: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(frame_pins(identity));
    for field in [variables_digest.as_bytes(), scope.as_bytes()] {
        let len = u32::try_from(field.len()).unwrap_or(u32::MAX);
        hasher.update(len.to_be_bytes());
        hasher.update(field);
    }
    hex::encode(hasher.finalize())
}

/// What a committed component mutation returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentComponentCommittedResult {
    pub schema_version: u16,
    pub component: AgentComponentEntry,
    pub batch_id: String,
    pub committed_version: u64,
    /// The derived blueprint identity when the component is a pinned prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_identity: Option<PromptBlueprintIdentity>,
}

/// Most revisions one outbox event names; a commit of more emits several events.
pub const MAX_EVENT_REVISIONS: usize = 256;

/// One committed component revision, as an outbox event names it. The revision itself is a row of
/// the library, which never changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentComponentRevisionRef {
    pub change: AgentComponentMutationKind,
    pub component_id: String,
    pub kind: AgentComponentKind,
    pub entry_revision: u64,
    pub definition_digest: String,
}

impl AgentComponentRevisionRef {
    /// The reference to `component`, which `change` brought to where it is.
    pub fn of(
        change: AgentComponentMutationKind,
        component: &AgentComponentEntry,
    ) -> Result<Self, String> {
        component.validate()?;
        // Exhaustive, and deliberately not a `_` arm: a new lifecycle must be
        // given an outbox kind here rather than silently inheriting one.
        let allowed: &[AgentComponentMutationKind] = match component.lifecycle {
            AgentLibraryLifecycle::Published => &[
                AgentComponentMutationKind::Publish,
                AgentComponentMutationKind::Republish,
            ],
            AgentLibraryLifecycle::Retired => &[AgentComponentMutationKind::Retire],
            AgentLibraryLifecycle::Withdrawn => &[AgentComponentMutationKind::Withdraw],
        };
        if !allowed.contains(&change) {
            return Err(
                "agent component outbox kind does not match the entry's lifecycle".to_string(),
            );
        }
        Ok(Self {
            change,
            component_id: component.component_id.clone(),
            kind: component.kind,
            entry_revision: component.entry_revision,
            definition_digest: component.definition_digest.clone(),
        })
    }
}

/// The outbox event of the component revisions one commit wrote, in their order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentComponentOutboxEvent {
    pub schema_version: u16,
    pub tenant_id: String,
    pub revisions: Vec<AgentComponentRevisionRef>,
    pub performing_actor: String,
    pub action_actor_scope: String,
}

impl AgentComponentOutboxEvent {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != AGENT_COMPONENT_SCHEMA_VERSION {
            return Err("agent component outbox schema version is unsupported".to_string());
        }
        if self.revisions.is_empty() || self.revisions.len() > MAX_EVENT_REVISIONS {
            return Err(format!(
                "an agent component outbox event names 1..={MAX_EVENT_REVISIONS} revisions"
            ));
        }
        for revision in &self.revisions {
            validate_text("component_id", &revision.component_id)?;
            validate_digest("definition_digest", &revision.definition_digest)?;
            if revision.entry_revision == 0 {
                return Err("agent component entry revision must start at one".to_string());
            }
        }
        validate_text("tenant_id", &self.tenant_id)?;
        validate_text("performing_actor", &self.performing_actor)?;
        validate_text("action_actor_scope", &self.action_actor_scope)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R001.3: the `AgentComponent` operation and result shapes stay stable.
    /// Every op is pinned to its committed wire tag, mutation flag and
    /// authorization action — publish per component kind, because that
    /// action is kind-dependent — and round-trips through both wire formats.
    /// An op tag the wire does not define is refused at decode, a result
    /// carrying a field the wire does not define is refused by name, and the
    /// request validators still refuse the malformed shapes. A missing op
    /// fails here at compile time; a missing `Method::AgentComponent` fails
    /// the capability-ledger contract-registry bijection instead.
    // spec: MEDULLA-TYPED-PACKS-R001.3
    #[test]
    fn agent_component_operation_and_result_shapes_are_stable() {
        /// The committed descriptors for the non-publish ops: wire tag,
        /// whether it commits durable state, and the authorization action.
        const OPERATION_DESCRIPTORS: [(&str, bool, &str); 6] = [
            ("content", false, "agent:component-read"),
            ("current", false, "agent:component-read"),
            ("history", false, "agent:component-read"),
            ("retire", true, "agent:component-write"),
            ("search", false, "agent:component-read"),
            ("status", false, "agent:component-read"),
        ];
        /// The committed publish descriptors: every component kind and the
        /// authorization action publishing it needs.
        const PUBLISH_DESCRIPTORS: [(AgentComponentKind, &str); 27] = [
            (AgentComponentKind::ModelProfile, "agent:component-write"),
            (AgentComponentKind::SystemPrompt, "agent:component-write"),
            (AgentComponentKind::Tool, "agent:component-write"),
            (AgentComponentKind::Toolset, "agent:component-write"),
            (AgentComponentKind::McpServer, "agent:component-write"),
            (AgentComponentKind::McpPrompt, "agent:component-write"),
            (AgentComponentKind::McpResource, "agent:component-write"),
            (AgentComponentKind::Skill, "agent:component-write"),
            (AgentComponentKind::Ontology, "agent:component-write"),
            (AgentComponentKind::Schema, "agent:component-write"),
            (AgentComponentKind::OutputValidator, "agent:component-write"),
            (AgentComponentKind::Predicate, "agent:component-write"),
            (AgentComponentKind::Shapes, "agent:component-write"),
            (AgentComponentKind::A2aAgentCard, "agent:component-write"),
            (AgentComponentKind::DecisionRecord, "agent:component-write"),
            (AgentComponentKind::GuardrailRule, "agent:component-write"),
            (AgentComponentKind::RuleInvariant, "agent:component-write"),
            (AgentComponentKind::RedTeamAttack, "agent:component-write"),
            (
                AgentComponentKind::RedTeamTransform,
                "agent:component-write",
            ),
            (AgentComponentKind::RedTeamScorer, "agent:component-write"),
            (AgentComponentKind::Playbook, "agent:component-write"),
            (AgentComponentKind::PlannerCostHead, "admin:decision-policy"),
            (AgentComponentKind::DecisionPolicy, "admin:decision-policy"),
            (AgentComponentKind::DecisionHead, "admin:decision-head"),
            (AgentComponentKind::FeatureSchema, "admin:decision-catalog"),
            (AgentComponentKind::Rubric, "admin:decision-catalog"),
            (AgentComponentKind::NlTemplate, "admin:decision-catalog"),
        ];

        let ops = [
            AgentComponentOp::Current {
                tenant_id: "tenant-a".into(),
                component_id: "shape-current".into(),
            },
            AgentComponentOp::History {
                tenant_id: "tenant-a".into(),
                component_id: "shape-history".into(),
            },
            AgentComponentOp::Status {
                request: AgentComponentStatusRequest {
                    context: mutation_context(),
                    component_id: "shape-status".into(),
                    kind: AgentComponentMutationKind::Republish,
                },
            },
            AgentComponentOp::Search {
                request: AgentComponentSearchRequest {
                    tenant_id: "tenant-a".into(),
                    task: None,
                    capabilities: Vec::new(),
                    kinds: vec![AgentComponentKind::Tool],
                    read_only: false,
                    limit: Some(10),
                    cursor: None,
                    server_name: None,
                    upstream_name: None,
                },
            },
            AgentComponentOp::Content {
                request: AgentComponentContentRequest {
                    tenant_id: "tenant-a".into(),
                    component_id: "shape-content".into(),
                    entry_revision: Some(1),
                },
            },
            AgentComponentOp::Retire {
                request: AgentComponentRetireRequest {
                    context: mutation_context(),
                    component_id: "shape-retire".into(),
                },
            },
        ];

        let mut observed: Vec<(String, bool, String)> = Vec::new();
        for op in &ops {
            op.validate().expect("the pinned sample is a valid request");
            let wire = serde_json::to_value(op).unwrap();
            let tag = wire["op"]
                .as_str()
                .expect("every op carries its tag")
                .to_string();
            assert_eq!(
                serde_json::from_value::<AgentComponentOp>(wire).unwrap(),
                *op
            );
            let packed = rmp_serde::to_vec_named(op).unwrap();
            assert_eq!(
                rmp_serde::from_slice::<AgentComponentOp>(&packed).unwrap(),
                *op
            );
            observed.push((tag, op.is_mutation(), op.authz_action().to_string()));
        }
        observed.sort();
        let mut committed: Vec<_> = OPERATION_DESCRIPTORS
            .iter()
            .map(|(tag, mutation, action)| (tag.to_string(), *mutation, action.to_string()))
            .collect();
        committed.sort();
        assert_eq!(
            observed, committed,
            "an AgentComponent operation was added, removed or reshaped"
        );

        for (kind, action) in PUBLISH_DESCRIPTORS {
            let op = AgentComponentOp::Publish {
                request: Box::new(AgentComponentPublishRequest {
                    context: mutation_context(),
                    component: draft(&format!("shape-{kind:?}"), kind),
                    evaluation_receipt_digest: None,
                    body: None,
                }),
            };
            let wire = serde_json::to_value(&op).unwrap();
            assert_eq!(wire["op"].as_str().unwrap(), "publish");
            assert!(op.is_mutation(), "{kind:?}: publish commits a revision");
            assert_eq!(
                op.authz_action(),
                action,
                "{kind:?}: the publish action moved off its committed descriptor"
            );
            assert_eq!(
                serde_json::from_value::<AgentComponentOp>(wire).unwrap(),
                op
            );
        }

        let result = super::content::AgentComponentContentResult {
            schema_version: super::content::COMPONENT_CONTENT_SCHEMA_VERSION,
            component_id: "shape-content".into(),
            entry_revision: 1,
            definition_digest: digest('d'),
            content_digest: digest('c'),
            media_type: "application/json".into(),
            body: vec![1, 2, 3],
        };
        let mut wire = serde_json::to_value(&result).unwrap();
        assert_eq!(
            serde_json::from_value::<super::content::AgentComponentContentResult>(wire.clone())
                .unwrap(),
            result
        );
        wire["not_a_field"] = serde_json::json!(1);
        assert!(
            serde_json::from_value::<super::content::AgentComponentContentResult>(wire).is_err(),
            "a field the wire does not define must be refused"
        );

        for unknown in ["prepare", "commit", "abort", "body_read"] {
            let error =
                serde_json::from_value::<AgentComponentOp>(serde_json::json!({ "op": unknown }))
                    .expect_err("no such op variant exists");
            assert!(
                error.to_string().contains("unknown variant"),
                "op {unknown:?} must be refused as an unknown variant, got: {error}"
            );
        }

        let empty_tenant = AgentComponentOp::Current {
            tenant_id: String::new(),
            component_id: "shape-current".into(),
        };
        assert!(
            empty_tenant.validate().is_err(),
            "an empty tenant must refuse"
        );
        let empty_component = AgentComponentOp::Content {
            request: AgentComponentContentRequest {
                tenant_id: "tenant-a".into(),
                component_id: String::new(),
                entry_revision: None,
            },
        };
        assert!(
            empty_component.validate().is_err(),
            "an empty component id must refuse"
        );
        let reserved = AgentComponentOp::Retire {
            request: AgentComponentRetireRequest {
                context: mutation_context(),
                component_id: "mcp:forged".into(),
            },
        };
        assert!(
            reserved.validate().is_err(),
            "a reserved id prefix must refuse"
        );
    }

    // spec: MEDULLA-DECISION-ENGINE-R168.1
    #[test]
    fn lifecycle_boundaries_are_listed() {
        let names: Vec<&str> = LIFECYCLE_BOUNDARIES.iter().map(|(b, _)| *b).collect();
        assert_eq!(
            names,
            ["construction", "transition", "persistence", "serialization"]
        );
        let owners: BTreeSet<&str> = LIFECYCLE_BOUNDARIES.iter().map(|(_, t)| *t).collect();
        assert_eq!(
            owners.len(),
            LIFECYCLE_BOUNDARIES.len(),
            "one type per boundary"
        );
        // Construction and serialization keep the lifecycle field.
        let entry =
            AgentComponentEntry::publish(draft("server-a", AgentComponentKind::Toolset), 1, 10)
                .unwrap();
        let encoded = serde_json::to_string(&entry).unwrap();
        let restored: AgentComponentEntry = serde_json::from_str(&encoded).unwrap();
        assert_eq!(restored, entry);
        restored.validate().unwrap();
    }

    // spec: MEDULLA-DECISION-ENGINE-R168.2
    #[test]
    fn lifecycle_transition_table() {
        use crate::agent_library::lifecycle::{
            LIFECYCLE_RETIRED_TERMINAL, LIFECYCLE_TRANSITION_INVALID, WITHDRAWN_NOT_ALLOWED,
        };
        use AgentLibraryLifecycle::{Published, Retired, Withdrawn};
        let all = [Published, Retired, Withdrawn];
        for prior in all {
            for next in all {
                let pack = check_lifecycle_transition("mcp:pack/tool", prior, next);
                let native = check_lifecycle_transition("server-a", prior, next);
                let expected_pack: Result<(), &str> = match (prior, next) {
                    (Published, Published) | (Published, Retired) | (Published, Withdrawn) => {
                        Ok(())
                    }
                    (Withdrawn, Published) => Ok(()),
                    (Retired, _) => Err(LIFECYCLE_RETIRED_TERMINAL),
                    (Withdrawn, Withdrawn) | (Withdrawn, Retired) => {
                        Err(LIFECYCLE_TRANSITION_INVALID)
                    }
                };
                match expected_pack {
                    Ok(()) => assert!(pack.is_ok(), "{prior:?} -> {next:?} allowed"),
                    Err(code) => assert!(
                        pack.as_ref().unwrap_err().starts_with(code),
                        "{prior:?} -> {next:?} refuses {code}: {pack:?}"
                    ),
                }
                if (prior, next) == (Published, Withdrawn) {
                    assert!(native.unwrap_err().starts_with(WITHDRAWN_NOT_ALLOWED));
                } else {
                    assert_eq!(native.is_ok(), pack.is_ok(), "{prior:?} -> {next:?}");
                }
            }
        }
        // The check runs on mutation: retire refuses a retired entry by code.
        let entry =
            AgentComponentEntry::publish(draft("server-a", AgentComponentKind::Toolset), 1, 10)
                .unwrap();
        let retired = entry.retire(2, 20).unwrap();
        assert!(retired
            .retire(3, 30)
            .unwrap_err()
            .starts_with(LIFECYCLE_RETIRED_TERMINAL));
    }

    /// Verifies MEDULLA-DECISION-ENGINE-R168.4: Lifecycle refusals
    // spec: MEDULLA-DECISION-ENGINE-R168.4
    #[test]
    fn malformed_lifecycle_chains_refuse_by_code() {
        use crate::agent_library::lifecycle::{
            LIFECYCLE_RETIRED_TERMINAL, LIFECYCLE_STATE_MALFORMED,
        };
        let first =
            AgentComponentEntry::publish(draft("server-a", AgentComponentKind::Toolset), 1, 10)
                .unwrap();
        let retired = first.retire(2, 20).unwrap();
        assert!(check_lifecycle_chain(&[first.clone(), retired.clone()]).is_ok());
        // A stream cannot start retired.
        let mut headless = retired.clone();
        headless.entry_revision = 1;
        assert!(check_lifecycle_chain(&[headless])
            .unwrap_err()
            .starts_with(LIFECYCLE_STATE_MALFORMED));
        // A gap in the revision numbers.
        let mut gap = retired.clone();
        gap.entry_revision = 3;
        assert!(check_lifecycle_chain(&[first.clone(), gap])
            .unwrap_err()
            .starts_with(LIFECYCLE_STATE_MALFORMED));
        // A revision after the terminal state.
        let mut resurrected = first.clone();
        resurrected.entry_revision = 3;
        assert!(
            check_lifecycle_chain(&[first.clone(), retired.clone(), resurrected])
                .unwrap_err()
                .starts_with(LIFECYCLE_RETIRED_TERMINAL)
        );
    }

    /// Verifies MEDULLA-DECISION-ENGINE-R168.5: Lifecycle evidence
    // spec: MEDULLA-DECISION-ENGINE-R168.5
    #[test]
    fn transition_entries_name_both_states_and_the_digest() {
        let first =
            AgentComponentEntry::publish(draft("server-a", AgentComponentKind::Toolset), 1, 10)
                .unwrap();
        let retired = first.retire(2, 20).unwrap();
        let entries = lifecycle_transition_entries(&[first.clone(), retired.clone()]).unwrap();
        assert_eq!(
            entries,
            vec![LifecycleTransitionEntry {
                component_id: "server-a".into(),
                entry_revision: 2,
                prior: AgentLibraryLifecycle::Published,
                next: AgentLibraryLifecycle::Retired,
                component_digest: retired.definition_digest.clone(),
                evidence_class: "Observation".into(),
            }]
        );
        // One entry per accepted transition, none for the first revision.
        assert!(lifecycle_transition_entries(&[first]).unwrap().is_empty());
    }

    /// One named edit to a definition, for the digest-binding table below.
    type NamedMutation<T> = (&'static str, fn(&mut T));

    // spec: MEDULLA-TYPED-PACKS-R001.6
    #[test]
    fn prompt_blueprint_identity() {
        let pinned = |body: char, revision: u32| AgentComponentFacts::SystemPrompt {
            prompt_mode: PromptMode::Static,
            token_estimate: 64,
            variables: Vec::new(),
            body_sha256: Some(body.to_string().repeat(64)),
            schema_revision: Some(revision),
        };
        let provenance = ComponentProvenance::SourcePackage {
            package_id: "pkg-a".into(),
            package_version: "1.0.0".into(),
        };
        let identity = PromptBlueprintIdentity::derive(
            "tenant-a",
            "prompt:a",
            3,
            &pinned('a', 1),
            &provenance,
        )
        .unwrap();
        assert_eq!(identity.entry_revision, 3);
        assert_eq!(identity.schema_revision, PROMPT_SCHEMA_REVISION);
        assert_eq!(identity.body_sha256, "a".repeat(64));
        let wire = serde_json::to_value(&identity).unwrap();
        assert_eq!(
            serde_json::from_value::<PromptBlueprintIdentity>(wire).unwrap(),
            identity
        );

        // A pin change changes the identity and the definition digest.
        let changed = PromptBlueprintIdentity::derive(
            "tenant-a",
            "prompt:a",
            3,
            &pinned('b', 1),
            &provenance,
        )
        .unwrap();
        assert_ne!(changed, identity);
        let mut a = draft("prompt:a", AgentComponentKind::SystemPrompt);
        a.facts = pinned('a', 1);
        let mut b = a.clone();
        b.facts = pinned('b', 1);
        assert_ne!(
            AgentComponentEntry::publish(a.clone(), 1, 1)
                .unwrap()
                .definition_digest,
            AgentComponentEntry::publish(b, 1, 1)
                .unwrap()
                .definition_digest
        );
        let entry = AgentComponentEntry::publish(a, 2, 1).unwrap();
        assert_eq!(
            PromptBlueprintIdentity::of_entry(&entry).map(|i| i.entry_revision),
            Some(2)
        );

        let refuse = |facts: AgentComponentFacts, id: &str| {
            let error = PromptBlueprintIdentity::derive("tenant-a", id, 3, &facts, &provenance)
                .expect_err("must refuse");
            assert!(error.starts_with(PROMPT_IDENTITY_INVALID), "{error}");
        };
        refuse(pinned('a', 2), "prompt:a");
        refuse(pinned('A', 1), "prompt:a");
        refuse(pinned('a', 1), "");
        let mut half = pinned('a', 1);
        if let AgentComponentFacts::SystemPrompt {
            schema_revision, ..
        } = &mut half
        {
            *schema_revision = None;
        }
        refuse(half.clone(), "prompt:a");
        let mut unpaired = draft("prompt:a", AgentComponentKind::SystemPrompt);
        unpaired.facts = half;
        assert!(unpaired
            .validate()
            .unwrap_err()
            .contains(PROMPT_IDENTITY_INVALID));
        refuse(
            AgentComponentFacts::SystemPrompt {
                prompt_mode: PromptMode::Static,
                token_estimate: 64,
                variables: Vec::new(),
                body_sha256: None,
                schema_revision: None,
            },
            "prompt:a",
        );
    }

    /// MEDULLA-TYPED-PACKS-R016: package version is provenance, not identity.
    /// New writes mint v4, which ignores it; a stored v3 row still validates.
    // spec: MEDULLA-TYPED-PACKS-R016
    #[test]
    fn package_version_leaves_the_v4_digest_and_v3_rows_still_validate() {
        let packaged = |package_version: &str| AgentComponentDraft {
            provenance: ComponentProvenance::SourcePackage {
                package_id: "connector-a".to_string(),
                package_version: package_version.to_string(),
            },
            ..draft("server-a", AgentComponentKind::Toolset)
        };
        let original = AgentComponentEntry::publish(packaged("1.0.0"), 1, 10).unwrap();
        let release = AgentComponentEntry::publish(packaged("9.9.9"), 1, 10).unwrap();
        assert_eq!(original.definition_digest, release.definition_digest);

        let stored_legacy = AgentComponentEntry {
            definition_digest: digest_with(&original.as_draft(), DigestVersion::V3),
            ..original.clone()
        };
        assert_ne!(stored_legacy.definition_digest, original.definition_digest);
        stored_legacy
            .validate()
            .expect("a stored v3 row validates without migration");
        stored_legacy
            .retire(2, 20)
            .expect("a v3 row keeps its digest through retire");

        let tampered = AgentComponentEntry {
            summary: "changed".to_string(),
            ..stored_legacy
        };
        assert!(
            tampered.validate().is_err(),
            "v3 read-compat still binds content"
        );
    }

    /// MEDULLA-TYPED-PACKS-R037: `AgentComponentDraft::validate` is exercised
    /// directly (not through a full pack import) across a valid draft and
    /// several invalid field combinations, each refused with an error.
    // spec: MEDULLA-TYPED-PACKS-R037
    #[test]
    fn agent_component_draft_validate_accepts_valid_and_refuses_invalid_fields() {
        let valid = draft("server-a", AgentComponentKind::Toolset);
        assert!(valid.validate().is_ok(), "a well-formed draft validates");

        let mut kind_facts_mismatch = draft("server-a", AgentComponentKind::Toolset);
        kind_facts_mismatch.facts = model_facts(1024, 256);
        assert!(
            kind_facts_mismatch.validate().is_err(),
            "a Toolset carrying ModelProfile facts must be refused"
        );

        let mut bad_digest = draft("server-a", AgentComponentKind::Toolset);
        bad_digest.content_digest = "not-a-digest".to_string();
        assert!(
            bad_digest.validate().is_err(),
            "a malformed content_digest must be refused"
        );

        let mut empty_component_id = draft("server-a", AgentComponentKind::Toolset);
        empty_component_id.component_id = String::new();
        assert!(
            empty_component_id.validate().is_err(),
            "an empty component_id must be refused"
        );
    }

    fn digest(seed: char) -> String {
        format!("sha256:{}", seed.to_string().repeat(64))
    }

    /// A request frame flattens its method body, so serde buffers the frame
    /// before the body decodes: the shape a wire `null` was refused in.
    #[derive(Debug, Deserialize)]
    struct Framed<T> {
        id: u64,
        #[serde(flatten)]
        body: T,
    }

    // spec: MEDULLA-ORCH-VOCAB-R800
    #[test]
    fn a_draft_with_null_attributes_decodes_as_the_default_through_a_buffered_frame() {
        let draft = draft("prompt:null-attributes", AgentComponentKind::SystemPrompt);
        let mut wire = serde_json::to_value(&draft).unwrap();
        wire["attributes"] = serde_json::Value::Null;
        wire["id"] = serde_json::json!(7);
        let decoded: Framed<AgentComponentDraft> = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(decoded.id, 7);
        assert!(decoded.body.attributes.is_empty());
        assert_eq!(decoded.body, draft);
        // The same frame as MessagePack, the engine's own transport encoding.
        let packed = rmp_serde::to_vec_named(&wire).unwrap();
        let unpacked: Framed<AgentComponentDraft> = rmp_serde::from_slice(&packed).unwrap();
        assert_eq!(unpacked.body, draft);
        // An omitted key and an empty map decode to the same draft.
        wire.as_object_mut().unwrap().remove("attributes");
        let omitted: Framed<AgentComponentDraft> = serde_json::from_value(wire).unwrap();
        assert_eq!(omitted.body, draft);
    }

    fn draft(component_id: &str, kind: AgentComponentKind) -> AgentComponentDraft {
        AgentComponentDraft::bare(
            DraftSubject {
                component_id,
                kind,
                version: "1.0.0",
                content_digest: &digest('1'),
                summary: &format!("test component {component_id}"),
            },
            DraftPublication {
                tenant_id: "tenant-a",
                actor_scope: "agent-builder",
                purpose_id: "agent-construction",
                policy_digest: &digest('7'),
                source_revision: "rev-1",
                source_revision_digest: &digest('8'),
            },
        )
    }

    /// Model facts with every selection field at its neutral value, so a test
    /// states only the numbers it is about.
    fn model_facts(window: u32, output: u32) -> AgentComponentFacts {
        AgentComponentFacts::ModelProfile {
            provider: "anthropic".into(),
            model_identity: "claude-opus-5".into(),
            context_window_tokens: window,
            max_output_tokens: output,
            supports_tools: true,
            supports_structured_output: true,
            supports_vision: true,
            input_capabilities: None,
            reasoning_controls: None,
            modalities: ModalityFacts::default(),
            cost: None,
            latency_declared: None,
            latency_observed_ref: None,
            shell_proficiency: None,
            stopping_behaviour: None,
        }
    }

    /// The selection facts a digest-coverage mutator overrides, one at a time.
    #[derive(Default)]
    struct ToolFactOverrides {
        input_schema_digest: Option<String>,
        read_only_hint: Option<bool>,
        modalities: ModalityFacts,
        cost: Option<CostFacts>,
        latency_declared: Option<DeclaredLatency>,
    }

    /// The baseline tool facts with `overrides` applied.
    fn tool_facts_with(overrides: ToolFactOverrides) -> AgentComponentFacts {
        AgentComponentFacts::Tool {
            effect: ToolEffect::Read,
            required_scopes: vec!["scope:read".into()],
            input_schema_digest: overrides.input_schema_digest,
            output_schema_digest: None,
            read_only_hint: overrides.read_only_hint,
            destructive_hint: None,
            idempotent_hint: None,
            open_world_hint: None,
            modalities: overrides.modalities,
            cost: overrides.cost,
            latency_declared: overrides.latency_declared,
            side_effects: None,
            declared_by: None,
            schema_tokens: None,
            read_only_unproven: false,
        }
    }

    /// Tool facts with every selection field at its neutral value.
    fn tool_facts(effect: ToolEffect, required_scopes: Vec<String>) -> AgentComponentFacts {
        AgentComponentFacts::Tool {
            effect,
            required_scopes,
            input_schema_digest: None,
            output_schema_digest: None,
            read_only_hint: None,
            destructive_hint: None,
            idempotent_hint: None,
            open_world_hint: None,
            modalities: ModalityFacts::default(),
            cost: None,
            latency_declared: None,
            side_effects: None,
            declared_by: None,
            schema_tokens: None,
            read_only_unproven: false,
        }
    }

    fn model() -> AgentComponentDraft {
        let mut source = draft("model:opus", AgentComponentKind::ModelProfile);
        source.facts = model_facts(200_000, 64_000);
        source
    }

    // spec: MEDULLA-TYPED-PACKS-R048.3
    // spec: MEDULLA-TYPED-PACKS-R048.4
    #[test]
    fn absent_shell_proficiency_keeps_digest() {
        let source = model();
        // Literal v3/v4 vectors from the pre-extension canonical encoding.
        assert_eq!(
            digest_with(&source, DigestVersion::V3),
            "sha256:352d92993b78d950b04561413119bd5784d494c5b864f073ed45b6e6c660e20a"
        );
        assert_eq!(
            definition_digest(&source),
            "sha256:2eb3573421dd9f68a5fda2551fe733fd79d3309020a608b2bc268c1d5bfc5bdc"
        );
        let mut wire = serde_json::to_value(&source).unwrap();
        assert!(wire["facts"].get("shell_proficiency").is_none());
        assert!(wire["facts"].get("stopping_behaviour").is_none());
        let absent: AgentComponentDraft = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(absent, source);
        wire["facts"]["shell_proficiency"] = serde_json::Value::Null;
        wire["facts"]["stopping_behaviour"] = serde_json::Value::Null;
        let explicit_null: AgentComponentDraft = serde_json::from_value(wire).unwrap();
        assert_eq!(explicit_null, source);
        explicit_null.validate().unwrap();
    }

    fn measured_model() -> AgentComponentDraft {
        let mut source = model();
        let AgentComponentFacts::ModelProfile {
            shell_proficiency,
            stopping_behaviour,
            ..
        } = &mut source.facts
        else {
            unreachable!()
        };
        let reference = ObservationRef {
            evaluation_id: "eval:42".into(),
            digest: "opaque-run-digest".into(),
        };
        *shell_proficiency = Some(MeasuredFact {
            value: ShellProficiency::High,
            evaluation_run_ref: reference.clone(),
        });
        *stopping_behaviour = Some(MeasuredFact {
            value: StoppingBehaviour::Balanced,
            evaluation_run_ref: reference,
        });
        source
    }

    // spec: MEDULLA-TYPED-PACKS-R048.3
    // spec: MEDULLA-TYPED-PACKS-R048.4
    #[test]
    fn measured_model_facts_change_digest() {
        let source = measured_model();
        source.validate().unwrap();
        let expected = definition_digest(&source);
        assert_ne!(expected, definition_digest(&model()));
        let wire = serde_json::to_value(&source).unwrap();
        let round_trip: AgentComponentDraft = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(round_trip, source);
        for (field, values) in [
            ("shell_proficiency", ["low", "medium"]),
            ("stopping_behaviour", ["stops_early", "over_verifies"]),
        ] {
            for value in values {
                let mut changed = wire.clone();
                changed["facts"][field]["value"] = value.into();
                let changed: AgentComponentDraft = serde_json::from_value(changed).unwrap();
                assert_ne!(definition_digest(&changed), expected, "{field}: {value}");
            }
            for reference_field in ["evaluation_id", "digest"] {
                let mut changed = wire.clone();
                changed["facts"][field]["evaluation_run_ref"][reference_field] =
                    "different-reference".into();
                let changed: AgentComponentDraft = serde_json::from_value(changed).unwrap();
                assert_ne!(
                    definition_digest(&changed),
                    expected,
                    "{field}: {reference_field}"
                );
            }
            let mut changed = wire.clone();
            changed["facts"].as_object_mut().unwrap().remove(field);
            let changed: AgentComponentDraft = serde_json::from_value(changed).unwrap();
            assert_ne!(definition_digest(&changed), expected, "absent {field}");
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R048.3
    // spec: MEDULLA-TYPED-PACKS-R048.4
    #[test]
    fn measured_model_facts_refuse_malformed_references() {
        let wire = serde_json::to_value(measured_model()).unwrap();
        for field in ["shell_proficiency", "stopping_behaviour"] {
            for bad in [
                serde_json::Value::Null,
                serde_json::json!({}),
                serde_json::json!({"evaluation_id": "eval:42", "digest": ""}),
                serde_json::json!({"evaluation_id": " padded", "digest": "opaque"}),
                serde_json::json!({"evaluation_id": "bad\nref", "digest": "opaque"}),
            ] {
                let mut changed = wire.clone();
                changed["facts"][field]["evaluation_run_ref"] = bad;
                assert!(serde_json::from_value::<AgentComponentDraft>(changed).is_err());
            }
            let mut missing = wire.clone();
            missing["facts"][field]
                .as_object_mut()
                .unwrap()
                .remove("evaluation_run_ref");
            assert!(serde_json::from_value::<AgentComponentDraft>(missing).is_err());
            let mut unknown = wire.clone();
            unknown["facts"][field]["value"] = "unknown".into();
            assert!(serde_json::from_value::<AgentComponentDraft>(unknown).is_err());
        }
        for corrupt_shell in [true, false] {
            let mut source = measured_model();
            let AgentComponentFacts::ModelProfile {
                shell_proficiency,
                stopping_behaviour,
                ..
            } = &mut source.facts
            else {
                unreachable!()
            };
            let reference = if corrupt_shell {
                &mut shell_proficiency.as_mut().unwrap().evaluation_run_ref
            } else {
                &mut stopping_behaviour.as_mut().unwrap().evaluation_run_ref
            };
            reference.digest.clear();
            assert!(source.validate().is_err());
            assert!(AgentComponentEntry::publish(source, 1, 1_000).is_err());
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R050.1
    #[test]
    fn model_input_capabilities_publish_round_trip_and_bind_every_limit() {
        let baseline = model();
        let legacy_digest = definition_digest(&baseline);
        let mut wire = serde_json::to_value(&baseline).unwrap();
        assert!(wire["facts"].get("input_capabilities").is_none());
        wire["facts"]["input_capabilities"] = serde_json::json!({
            "media_types": ["text/plain", "image/png"],
            "max_aggregate_bytes": 1024,
            "max_parts": 2
        });
        let declared: AgentComponentDraft = serde_json::from_value(wire.clone()).unwrap();
        let entry = AgentComponentEntry::publish(declared.clone(), 1, 1_000).unwrap();
        let reread: AgentComponentEntry =
            serde_json::from_value(serde_json::to_value(&entry).unwrap()).unwrap();
        reread.validate().unwrap();
        assert_eq!(reread.as_draft(), declared);
        let digest = definition_digest(&declared);
        assert_ne!(digest, legacy_digest);
        for (field, value) in [
            (
                "media_types",
                serde_json::json!(["text/plain", "image/jpeg"]),
            ),
            ("max_aggregate_bytes", serde_json::json!(1025)),
            ("max_parts", serde_json::json!(3)),
        ] {
            let mut changed = wire.clone();
            changed["facts"]["input_capabilities"][field] = value;
            let changed: AgentComponentDraft = serde_json::from_value(changed).unwrap();
            assert_ne!(definition_digest(&changed), digest);
        }
        wire["facts"]["input_capabilities"]["media_types"] =
            serde_json::json!(["image/png", "text/plain"]);
        let reordered: AgentComponentDraft = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(definition_digest(&reordered), digest);
        wire["facts"]["input_capabilities"] = serde_json::Value::Null;
        let unknown: AgentComponentDraft = serde_json::from_value(wire).unwrap();
        assert_eq!(definition_digest(&unknown), legacy_digest);
    }

    // spec: MEDULLA-DECISION-ENGINE-R815.1
    #[test]
    fn reasoning_controls_round_trip_and_bind_every_part() {
        let mut wire = serde_json::to_value(model()).unwrap();
        let bare = definition_digest(&model());
        assert!(wire["facts"].get("reasoning_controls").is_none());
        wire["facts"]["reasoning_controls"] = serde_json::json!({
            "form": "named_levels",
            "values": ["low", "high"],
            "can_switch_off": true,
            "default_value": "low",
            "strengths": ["planning"]
        });
        let declared: AgentComponentDraft = serde_json::from_value(wire.clone()).unwrap();
        let entry = AgentComponentEntry::publish(declared.clone(), 1, 1_000).unwrap();
        let reread: AgentComponentEntry =
            serde_json::from_value(serde_json::to_value(&entry).unwrap()).unwrap();
        reread.validate().unwrap();
        assert_eq!(reread.as_draft(), declared);
        let digest = definition_digest(&declared);
        assert_ne!(digest, bare, "the digest covers the controls");
        for (field, value) in [
            ("values", serde_json::json!(["high", "low"])),
            ("can_switch_off", serde_json::json!(false)),
            ("default_value", serde_json::json!("high")),
            ("strengths", serde_json::json!([])),
        ] {
            let mut changed = wire.clone();
            changed["facts"]["reasoning_controls"][field] = value;
            let changed: AgentComponentDraft = serde_json::from_value(changed).unwrap();
            assert_ne!(definition_digest(&changed), digest, "{field}");
        }
        wire["facts"]["reasoning_controls"]["default_value"] = "extreme".into();
        let invalid: AgentComponentDraft = serde_json::from_value(wire).unwrap();
        let refused = AgentComponentEntry::publish(invalid, 1, 1_000).unwrap_err();
        assert!(refused.to_string().contains("REASONING_CONTROLS_INVALID"));
    }

    // spec: MEDULLA-DECISION-ENGINE-R050.1
    #[test]
    fn invalid_model_media_declarations_never_publish() {
        let baseline = serde_json::to_value(model()).unwrap();
        for (vision, media, bytes, parts) in [
            (false, serde_json::json!(["image/png"]), 1024_u64, 2),
            (true, serde_json::json!(["image/png", "image/png"]), 1024, 2),
            (true, serde_json::json!([]), 1024, 2),
            (true, serde_json::json!(["text/plain"]), 0, 2),
            (true, serde_json::json!(["text/plain"]), 1024, 0),
            (true, serde_json::json!(["text/plain"]), 1024, 129),
            (true, serde_json::json!(["text/plain"]), 67_108_865, 2),
        ] {
            let mut wire = baseline.clone();
            wire["facts"]["supports_vision"] = vision.into();
            wire["facts"]["input_capabilities"] = serde_json::json!({
                "media_types": media, "max_aggregate_bytes": bytes, "max_parts": parts
            });
            let invalid: AgentComponentDraft = serde_json::from_value(wire).unwrap();
            assert!(AgentComponentEntry::publish(invalid, 1, 1_000).is_err());
        }
    }

    #[test]
    fn a_component_publishes_and_round_trips() {
        let entry = AgentComponentEntry::publish(model(), 1, 1_000).expect("publishes");
        entry.validate().expect("valid");
        assert_eq!(entry.as_draft(), model());
        assert_eq!(entry.kind, AgentComponentKind::ModelProfile);
    }

    #[test]
    fn facts_must_match_the_kind() {
        // Otherwise a Tool could carry model facts, and every query that reads
        // facts by kind is wrong in a way nothing else detects.
        let mut mismatched = draft("tool:search", AgentComponentKind::Tool);
        mismatched.facts = model_facts(1_000, 100);
        let error = mismatched.validate().expect_err("must be refused");
        assert!(error.contains("cannot carry"), "got: {error}");
    }

    #[test]
    fn opaque_facts_are_legal_for_every_kind() {
        for kind in [
            AgentComponentKind::Schema,
            AgentComponentKind::Ontology,
            AgentComponentKind::Skill,
            AgentComponentKind::OutputValidator,
            AgentComponentKind::Predicate,
            AgentComponentKind::Tool,
        ] {
            draft("component:x", kind)
                .validate()
                .unwrap_or_else(|error| panic!("{kind:?} with opaque facts: {error}"));
        }
    }

    #[test]
    fn a_model_that_cannot_emit_its_own_window_is_refused() {
        let mut broken = model();
        broken.facts = model_facts(1_000, 2_000);
        let error = broken.validate().expect_err("must be refused");
        assert!(error.contains("exceeds its context window"), "got: {error}");
    }

    #[test]
    fn a_static_prompt_cannot_declare_variables() {
        let mut broken = draft("prompt:research", AgentComponentKind::SystemPrompt);
        broken.facts = AgentComponentFacts::SystemPrompt {
            prompt_mode: PromptMode::Static,
            token_estimate: 500,
            variables: vec!["topic".into()],
            body_sha256: None,
            schema_revision: None,
        };
        let error = broken.validate().expect_err("must be refused");
        assert!(
            error.contains("nothing \\\n                         resolves them")
                || error.contains("resolves them"),
            "got: {error}"
        );
    }

    #[test]
    fn a_component_cannot_require_itself() {
        let mut broken = draft("tool:search", AgentComponentKind::Tool);
        broken.requires.push(ComponentDependency {
            component_id: "tool:search".into(),
            kind: AgentComponentKind::Schema,
            definition_digest: digest('a'),
        });
        let error = broken.validate().expect_err("must be refused");
        assert!(error.contains("cannot require itself"), "got: {error}");
    }

    #[test]
    fn duplicate_dependencies_are_refused() {
        let mut broken = draft("tool:search", AgentComponentKind::Tool);
        for _ in 0..2 {
            broken.requires.push(ComponentDependency {
                component_id: "schema:search-input".into(),
                kind: AgentComponentKind::Schema,
                definition_digest: digest('a'),
            });
        }
        let error = broken.validate().expect_err("must be refused");
        assert!(error.contains("twice"), "got: {error}");
    }

    #[test]
    fn dependency_order_does_not_change_the_digest() {
        // Two callers declaring the same requirements in a different order have
        // declared the SAME component; a digest that disagreed would make an
        // otherwise identical publish a distinct revision.
        let mut a = draft("tool:search", AgentComponentKind::Tool);
        a.requires = vec![
            ComponentDependency {
                component_id: "schema:in".into(),
                kind: AgentComponentKind::Schema,
                definition_digest: digest('a'),
            },
            ComponentDependency {
                component_id: "schema:out".into(),
                kind: AgentComponentKind::Schema,
                definition_digest: digest('b'),
            },
        ];
        let mut b = a.clone();
        b.requires.reverse();
        assert_eq!(
            AgentComponentEntry::publish(a, 1, 1)
                .unwrap()
                .definition_digest,
            AgentComponentEntry::publish(b, 1, 1)
                .unwrap()
                .definition_digest
        );
    }

    #[test]
    fn every_field_that_selection_turns_on_is_bound_into_the_digest() {
        // A stored-but-unhashed fact could be changed after review: an operator
        // who approved a read-only tool could find it writing, or a model
        // silently swapped for a cheaper one.
        let baseline = AgentComponentEntry::publish(model(), 1, 1_000)
            .unwrap()
            .definition_digest;

        let mutations: Vec<NamedMutation<AgentComponentDraft>> = vec![
            ("version", |d| d.version = "2.0.0".into()),
            ("content_digest", |d| d.content_digest = digest('2')),
            ("content_ref", |d| d.content_ref = Some("artifact:x".into())),
            ("summary", |d| d.summary = "something else".into()),
            ("classification", |d| {
                d.classification = vec!["eg:capability/generation/text".into()]
            }),
            ("provenance", |d| {
                d.provenance = ComponentProvenance::SourcePackage {
                    package_id: "pkg:models".into(),
                    package_version: "1.0.0".into(),
                }
            }),
            ("attributes", |d| {
                d.attributes.insert("tier".into(), "premium".into());
            }),
            ("requires", |d| {
                d.requires.push(ComponentDependency {
                    component_id: "schema:in".into(),
                    kind: AgentComponentKind::Schema,
                    definition_digest: digest('a'),
                })
            }),
            ("facts.provider", |d| {
                if let AgentComponentFacts::ModelProfile { provider, .. } = &mut d.facts {
                    *provider = "openai".into();
                }
            }),
            ("facts.context_window", |d| {
                if let AgentComponentFacts::ModelProfile {
                    context_window_tokens,
                    ..
                } = &mut d.facts
                {
                    *context_window_tokens = 128_000;
                }
            }),
            ("facts.supports_tools", |d| {
                if let AgentComponentFacts::ModelProfile { supports_tools, .. } = &mut d.facts {
                    *supports_tools = false;
                }
            }),
        ];
        for (field, mutate) in mutations {
            let mut altered = model();
            mutate(&mut altered);
            let digest = AgentComponentEntry::publish(altered, 1, 1_000)
                .unwrap_or_else(|error| panic!("{field}: {error}"))
                .definition_digest;
            assert_ne!(digest, baseline, "{field} is stored but not bound");
        }
    }

    // ---- ingestion provenance ----

    /// The pinned MCP server every served component's provenance names.
    fn mcp_server_pin(seed: char) -> ComponentDependency {
        ComponentDependency {
            component_id: "mcp:search-server".into(),
            kind: AgentComponentKind::McpServer,
            definition_digest: digest(seed),
        }
    }

    fn mcp_tool(component_id: &str, capability: &str, effect: ToolEffect) -> AgentComponentDraft {
        let mut source = draft(component_id, AgentComponentKind::Tool);
        source.facts = tool_facts(effect, Vec::new());
        source.provenance = ComponentProvenance::McpServer {
            server: mcp_server_pin('a'),
            upstream_name: "search".into(),
        };
        source.classification = vec![capability.into()];
        source
    }

    #[test]
    fn an_mcp_served_component_must_name_its_server() {
        // Without this, a re-ingest cannot tell which records belong to a
        // server, and "which agents break if this server changes?" degrades to
        // a scan over free text.
        let mut orphan = draft("mcp:prompt:summarize", AgentComponentKind::McpPrompt);
        orphan.provenance = ComponentProvenance::Native;
        let error = orphan.validate().expect_err("must be refused");
        assert!(error.contains("must be provenanced"), "got: {error}");

        let mut bound = orphan.clone();
        bound.provenance = ComponentProvenance::McpServer {
            server: mcp_server_pin('a'),
            upstream_name: "summarize".into(),
        };
        bound.validate().expect("a served prompt names its server");

        // The server half of the provenance is a PIN, not a bare id: it
        // carries the kind, and a provenance that names something which is not
        // an MCP server is refused before any store is opened.
        let mut mis_kinded = bound.clone();
        mis_kinded.provenance = ComponentProvenance::McpServer {
            server: ComponentDependency {
                component_id: "toolset:search".into(),
                kind: AgentComponentKind::Toolset,
                definition_digest: digest('a'),
            },
            upstream_name: "summarize".into(),
        };
        let error = mis_kinded.validate().expect_err("must be refused");
        assert!(
            error.contains("must pin an mcp_server component"),
            "got: {error}"
        );
    }

    #[test]
    fn an_mcp_server_is_not_provenanced_to_itself() {
        let mut recursive = draft("mcp:search-server", AgentComponentKind::McpServer);
        recursive.provenance = ComponentProvenance::McpServer {
            server: mcp_server_pin('a'),
            upstream_name: "self".into(),
        };
        let error = recursive.validate().expect_err("must be refused");
        assert!(
            error.contains("cannot itself be provenanced"),
            "got: {error}"
        );
    }

    #[test]
    fn a_source_package_component_records_the_package_it_came_from() {
        let mut skill = draft("skill:research", AgentComponentKind::Skill);
        skill.provenance = ComponentProvenance::SourcePackage {
            package_id: "agent-packages/research".into(),
            package_version: "2.1.0".into(),
        };
        let entry = AgentComponentEntry::publish(skill, 1, 1_000).expect("publishes");
        let ComponentProvenance::SourcePackage { package_id, .. } = &entry.provenance else {
            panic!("provenance must survive the round trip");
        };
        assert_eq!(package_id, "agent-packages/research");
    }

    // ---- the query that motivates the whole layer ----

    #[test]
    fn a_task_resolves_to_the_components_an_agent_would_need() {
        // "What does an agent trying to do research need?" answered by
        // traversal: task -> required capabilities -> components, with
        // subsumption doing the generalizing.
        let web = AgentComponentEntry::publish(
            mcp_tool(
                "tool:web-search",
                "eg:capability/retrieval/web-search",
                ToolEffect::Read,
            ),
            1,
            1_000,
        )
        .unwrap();
        let summarize = AgentComponentEntry::publish(
            mcp_tool(
                "tool:summarize",
                "eg:capability/analysis/summarize",
                ToolEffect::Read,
            ),
            1,
            1_000,
        )
        .unwrap();
        let deployer = AgentComponentEntry::publish(
            mcp_tool(
                "tool:deploy",
                "eg:capability/action/process-exec",
                ToolEffect::Write,
            ),
            1,
            1_000,
        )
        .unwrap();

        assert!(web.is_applicable_to_task("eg:task/research"));
        assert!(summarize.is_applicable_to_task("eg:task/research"));
        assert!(
            !deployer.is_applicable_to_task("eg:task/research"),
            "a deploy tool is not what a research agent needs"
        );
        assert!(deployer.is_applicable_to_task("eg:task/operate"));

        // The specific satisfies the general, and not the other way round.
        assert!(web.satisfies_capability("eg:capability/retrieval"));
        assert!(!summarize.satisfies_capability("eg:capability/retrieval"));
    }

    #[test]
    fn side_effect_is_true_when_either_source_says_so() {
        // The typed effect comes from the ingest, the classification from
        // whoever curated it. They can disagree, and "safe" is the wrong
        // default for the one property you cannot take back.
        let declared_only = AgentComponentEntry::publish(
            mcp_tool("tool:a", "eg:capability/generation/text", ToolEffect::Write),
            1,
            1_000,
        )
        .unwrap();
        assert!(declared_only.is_side_effecting(), "declared write");

        let classified_only = AgentComponentEntry::publish(
            mcp_tool(
                "tool:b",
                "eg:capability/action/message-send",
                ToolEffect::Read,
            ),
            1,
            1_000,
        )
        .unwrap();
        assert!(
            classified_only.is_side_effecting(),
            "classified under action"
        );

        let neither = AgentComponentEntry::publish(
            mcp_tool(
                "tool:c",
                "eg:capability/retrieval/web-search",
                ToolEffect::Read,
            ),
            1,
            1_000,
        )
        .unwrap();
        assert!(!neither.is_side_effecting());
    }

    #[test]
    fn a_retired_component_keeps_its_definition_and_digest() {
        let entry = AgentComponentEntry::publish(model(), 1, 1_000).expect("publishes");
        let tombstone = entry.retire(2, 2_000).expect("retires");
        assert_eq!(tombstone.lifecycle, AgentLibraryLifecycle::Retired);
        assert_eq!(tombstone.definition_digest, entry.definition_digest);
        assert_eq!(tombstone.facts, entry.facts);
        assert!(
            tombstone.retire(3, 3_000).is_err(),
            "retiring twice must fail"
        );
    }

    // ---- stored-row compatibility ----

    /// A model profile stored before its selection facts existed decodes with
    /// every optional fact absent -- never as zero -- and a row still carrying
    /// the deleted `provides` list is refused by name rather than read.
    // spec: MEDULLA-DECISION-ENGINE-R050
    #[test]
    fn a_stored_row_without_optional_facts_decodes_and_provides_is_refused() {
        let mut model = draft("model:a", AgentComponentKind::ModelProfile);
        model.facts = model_facts(8_000, 1_000);
        let entry = AgentComponentEntry::publish(model, 1, 1_000).expect("publishes");
        let mut row = serde_json::to_value(&entry).expect("encodes");
        let facts = row["facts"].as_object_mut().expect("tagged facts object");
        for optional in [
            "modalities",
            "cost",
            "latency_declared",
            "latency_observed_ref",
        ] {
            facts.remove(optional);
        }
        let decoded: AgentComponentEntry =
            serde_json::from_value(row.clone()).expect("a row without optional facts decodes");
        let AgentComponentFacts::ModelProfile {
            cost,
            latency_declared,
            latency_observed_ref,
            modalities,
            ..
        } = &decoded.facts
        else {
            panic!("model facts decode as model facts");
        };
        assert!(cost.is_none() && latency_declared.is_none() && latency_observed_ref.is_none());
        assert_eq!(modalities, &ModalityFacts::default());
        decoded
            .validate()
            .expect("the decoded row still re-derives its digest");

        row["provides"] = serde_json::json!(["eg:capability/retrieval"]);
        let refused = serde_json::from_value::<AgentComponentEntry>(row)
            .expect_err("a row carrying the deleted field is refused");
        assert!(refused.to_string().contains("provides"), "{refused}");
    }

    // ---- digest coverage ----

    /// A tool component with every optional slot populated, so no mutator below
    /// is vacuous. `draft()` leaves `content_ref`, `classification`,
    /// `requires` and `attributes` empty and its facts `Opaque`.
    fn full_draft() -> AgentComponentDraft {
        let mut full = draft("tool:search", AgentComponentKind::Tool);
        full.content_ref = Some("cas:tool:search".into());
        full.facts = tool_facts(ToolEffect::Read, vec!["scope:read".into()]);
        full.provenance = ComponentProvenance::McpServer {
            server: mcp_server_pin('a'),
            upstream_name: "search".into(),
        };
        full.classification = vec!["eg:capability/retrieval/web-search".into()];
        full.requires = vec![ComponentDependency {
            component_id: "mcp:search-server".into(),
            kind: AgentComponentKind::McpServer,
            definition_digest: digest('a'),
        }];
        full.attributes = BTreeMap::from([("vendor".to_string(), "acme".to_string())]);
        full
    }

    #[test]
    fn every_stored_definition_field_moves_the_digest() {
        // A stored-but-UNHASHED field is how a reviewed component gets
        // silently altered: the digest an approver signed off on still matches
        // after the change. The destructuring is the tripwire -- a field added
        // to `AgentComponentDraft` stops this test compiling until it is
        // covered below.
        let AgentComponentDraft {
            component_id: _,
            kind: _,
            version: _,
            content_digest: _,
            content_ref: _,
            facts: _,
            provenance: _,
            summary: _,
            classification: _,
            requires: _,
            declared_capabilities: _,
            required_capabilities: _,
            declared_required_capabilities: _,
            attributes: _,
            tenant_id: _,
            actor_scope: _,
            purpose_id: _,
            policy_digest: _,
            source_revision: _,
            source_revision_digest: _,
        } = full_draft();

        type Mutator = (&'static str, fn(&mut AgentComponentDraft));
        let mutators: &[Mutator] = &[
            ("component_id", |d| d.component_id = "tool:other".into()),
            ("kind", |d| {
                // Tool facts belong to a Tool, so the facts move with the kind
                // or publish refuses the draft for an unrelated reason.
                d.kind = AgentComponentKind::Skill;
                d.facts = AgentComponentFacts::Opaque;
            }),
            ("version", |d| d.version = "2.0.0".into()),
            ("content_digest", |d| d.content_digest = digest('c')),
            ("content_ref", |d| d.content_ref = None),
            ("facts", |d| {
                d.facts = tool_facts(ToolEffect::Write, vec!["scope:read".into()])
            }),
            // The wave's new selection facts are digest inputs too: a cost or a
            // hint that moved without moving the digest would let an approved
            // revision be re-costed under the signature that approved it.
            ("facts.input_schema_digest", |d| {
                d.facts = tool_facts_with(ToolFactOverrides {
                    input_schema_digest: Some(digest('d')),
                    ..ToolFactOverrides::default()
                })
            }),
            ("facts.read_only_hint", |d| {
                d.facts = tool_facts_with(ToolFactOverrides {
                    read_only_hint: Some(false),
                    ..ToolFactOverrides::default()
                })
            }),
            ("facts.modalities", |d| {
                d.facts = tool_facts_with(ToolFactOverrides {
                    modalities: ModalityFacts {
                        input: vec!["eg:modality/text".into()],
                        output: Vec::new(),
                    },
                    ..ToolFactOverrides::default()
                })
            }),
            ("facts.cost", |d| {
                d.facts = tool_facts_with(ToolFactOverrides {
                    cost: Some(CostFacts {
                        declared: DeclaredCost {
                            currency: "USD".into(),
                            per_call_micros: Some(10),
                            input_per_mtok_micros: None,
                            output_per_mtok_micros: None,
                        },
                        price_source: PriceSource::Publisher,
                        quality: FactQuality::Declared,
                    }),
                    ..ToolFactOverrides::default()
                })
            }),
            ("facts.latency_declared", |d| {
                d.facts = tool_facts_with(ToolFactOverrides {
                    latency_declared: Some(DeclaredLatency {
                        p50_ms: 10,
                        p95_ms: 20,
                    }),
                    ..ToolFactOverrides::default()
                })
            }),
            ("provenance", |d| d.provenance = ComponentProvenance::Native),
            // The variant's OWN fields, not just the choice of variant: an
            // `McpServer` provenance carries a pin, and a pin whose digest is
            // stored but unhashed is a reference that can be repointed at a
            // different revision of the server without moving the digest an
            // approver signed off on.
            ("provenance.server.component_id", |d| {
                d.provenance = ComponentProvenance::McpServer {
                    server: ComponentDependency {
                        component_id: "mcp:other-server".into(),
                        kind: AgentComponentKind::McpServer,
                        definition_digest: digest('a'),
                    },
                    upstream_name: "search".into(),
                }
            }),
            ("provenance.server.definition_digest", |d| {
                d.provenance = ComponentProvenance::McpServer {
                    server: mcp_server_pin('b'),
                    upstream_name: "search".into(),
                }
            }),
            // `provenance.server.kind` has no mutator: validation pins it to
            // exactly `McpServer`, so there is no PUBLISHABLE draft that
            // differs in it alone. It is hashed anyway, so the field stays
            // covered if that constraint is ever relaxed.
            ("provenance.upstream_name", |d| {
                d.provenance = ComponentProvenance::McpServer {
                    server: mcp_server_pin('a'),
                    upstream_name: "find".into(),
                }
            }),
            ("summary", |d| d.summary = "a different tool".into()),
            ("classification", |d| {
                d.classification = vec!["eg:capability/analysis/summarize".into()]
            }),
            ("requires", |d| {
                d.requires = vec![ComponentDependency {
                    component_id: "mcp:other-server".into(),
                    kind: AgentComponentKind::McpServer,
                    definition_digest: digest('b'),
                }]
            }),
            ("declared_capabilities", |d| {
                d.declared_capabilities = vec!["urn:vendor:summarize".into()]
            }),
            ("required_capabilities", |d| {
                d.required_capabilities = vec!["eg:capability/action".into()]
            }),
            ("declared_required_capabilities", |d| {
                d.declared_required_capabilities = vec!["urn:vendor:act".into()]
            }),
            ("attributes", |d| {
                d.attributes = BTreeMap::from([("vendor".to_string(), "other".to_string())])
            }),
            ("tenant_id", |d| d.tenant_id = "tenant-b".into()),
            ("actor_scope", |d| d.actor_scope = "operator".into()),
            ("purpose_id", |d| d.purpose_id = "agent-rebuild".into()),
            ("policy_digest", |d| d.policy_digest = digest('c')),
            ("source_revision", |d| d.source_revision = "rev-2".into()),
            ("source_revision_digest", |d| {
                d.source_revision_digest = digest('c')
            }),
        ];

        let baseline = AgentComponentEntry::publish(full_draft(), 1, 1_000)
            .expect("baseline publishes")
            .definition_digest;
        for (field, mutate) in mutators {
            let mut altered = full_draft();
            mutate(&mut altered);
            assert_ne!(
                altered,
                full_draft(),
                "{field}: the mutator changed nothing, so the test proves nothing"
            );
            let moved = AgentComponentEntry::publish(altered, 1, 1_000)
                .unwrap_or_else(|error| panic!("{field} must still publish: {error}"))
                .definition_digest;
            assert_ne!(
                moved, baseline,
                "{field} is stored but not covered by the definition digest"
            );
        }
    }

    #[test]
    fn declaring_a_set_in_another_order_is_the_same_component() {
        // `classification`, `requires` and `declared_capabilities` are SETS -- duplicates are
        // refused -- so declaration order carries no meaning and must not make
        // an otherwise identical publish a different revision. The sorts in
        // `definition_digest` are what makes that true; nothing else permutes
        // these lists.
        let mut base = full_draft();
        base.classification = vec![
            "eg:capability/retrieval/web-search".into(),
            "eg:capability/analysis/summarize".into(),
        ];
        base.declared_capabilities = vec![
            "eg:capability/retrieval/web-search".into(),
            "eg:capability/analysis/summarize".into(),
        ];
        base.requires = vec![
            ComponentDependency {
                component_id: "mcp:search-server".into(),
                kind: AgentComponentKind::McpServer,
                definition_digest: digest('a'),
            },
            ComponentDependency {
                component_id: "mcp:other-server".into(),
                kind: AgentComponentKind::McpServer,
                definition_digest: digest('b'),
            },
        ];
        let mut permuted = base.clone();
        permuted.classification.reverse();
        permuted.declared_capabilities.reverse();
        permuted.requires.reverse();
        assert_ne!(permuted, base, "the permutation must actually permute");

        assert_eq!(
            AgentComponentEntry::publish(base, 1, 1_000)
                .expect("publishes")
                .definition_digest,
            AgentComponentEntry::publish(permuted, 1, 1_000)
                .expect("publishes")
                .definition_digest
        );
    }

    fn mutation_context() -> crate::agent_library::AgentLibraryMutationContext {
        crate::agent_library::AgentLibraryMutationContext {
            request_id: 1,
            principal: format!("principal:sha256:{}", "a".repeat(64)),
            caller_principal: format!("principal:sha256:{}", "b".repeat(64)),
            attempt_nonce: medulla_method_contract::contract::Nonce::from_bytes([9; 32]),
            tenant_id: "tenant-a".into(),
            actor_scope: "agent-builder".into(),
            purpose_id: "agent-construction".into(),
            policy_revision: "policy-v1".into(),
            policy_digest: digest('7'),
            policy_decision_id: "decision:1".into(),
            idempotency_key: "request:1".into(),
            expected_revision: Some(0),
            trace_id: Some("trace:1".into()),
            created_at_ms: 10,
        }
    }

    /// MEDULLA-DECISION-ENGINE-R017: `DecisionCommit` is the sole write authority
    /// for decision records. A direct publish of the kind must be refused,
    /// never silently accepted as an ordinary component write.
    // spec: MEDULLA-DECISION-ENGINE-R017
    #[test]
    fn a_decision_record_cannot_be_published_directly() {
        let request = AgentComponentPublishRequest {
            context: mutation_context(),
            // Not under a reserved id prefix (`decision:`/`mcp:`): this test is
            // about the KIND check, not the separate reserved-id refusal.
            component: draft(
                "catalog:bypass-decision-record",
                AgentComponentKind::DecisionRecord,
            ),
            evaluation_receipt_digest: None,
            body: None,
        };
        let error = validate_publish(&request).expect_err("must be refused");
        assert!(error.contains("FORBIDDEN_COMPONENT_KIND"), "got: {error}");

        // The same refusal holds through the public operation surface, the
        // one path a caller actually drives.
        let op = AgentComponentOp::Publish {
            request: Box::new(request),
        };
        let error = op.validate().expect_err("must be refused");
        assert!(error.contains("FORBIDDEN_COMPONENT_KIND"), "got: {error}");
    }

    /// MEDULLA-DECISION-ENGINE-R060: a fitted head is promoted only through the
    /// component-publish-plus-receipt path. Publishing a `DecisionHead`
    /// without the evaluation receipt digest that qualified it is refused,
    /// never silently accepted as an ordinary component write.
    // spec: MEDULLA-DECISION-ENGINE-R060
    #[test]
    fn promoting_a_decision_head_without_its_evaluation_receipt_is_refused() {
        let request = AgentComponentPublishRequest {
            context: mutation_context(),
            component: draft("decision-head-a", AgentComponentKind::DecisionHead),
            evaluation_receipt_digest: None,
            body: None,
        };
        let error = validate_publish(&request).expect_err("must be refused");
        assert!(
            error.contains("EVALUATION_RECEIPT_REQUIRED"),
            "got: {error}"
        );

        // With a well-formed receipt digest present, the same kind check
        // passes: the gate is the missing receipt, not the kind itself.
        let gated = AgentComponentPublishRequest {
            evaluation_receipt_digest: Some(digest('3')),
            ..request
        };
        validate_publish(&gated).expect("a present receipt digest clears the gate");
    }

    /// MEDULLA-DECISION-ENGINE-R077: the component schema bump to version 3 is
    /// agreed by every writer, and the two things the bump actually added --
    /// a decision-engine component kind and the `Withdrawn` lifecycle -- must
    /// decode unchanged through the bumped schema, not merely construct
    /// without error.
    // spec: MEDULLA-DECISION-ENGINE-R077
    #[test]
    fn the_schema_bump_is_agreed_and_new_kinds_and_withdrawn_round_trip() {
        let policy_entry = AgentComponentEntry::publish(
            draft(
                "decision-policy:default",
                AgentComponentKind::DecisionPolicy,
            ),
            1,
            10,
        )
        .expect("a decision-engine component kind publishes under the bumped schema");
        assert_eq!(policy_entry.schema_version, AGENT_COMPONENT_SCHEMA_VERSION);
        let encoded = serde_json::to_string(&policy_entry).expect("encodes");
        let decoded: AgentComponentEntry =
            serde_json::from_str(&encoded).expect("a new decision kind decodes");
        assert_eq!(
            decoded, policy_entry,
            "a decision-kind entry must decode unchanged from the bumped schema"
        );
        decoded
            .validate()
            .expect("the decoded entry still agrees it is schema version 3");

        let withdrawn = AgentComponentEntry::create(
            draft("mcp:connector-a/tool/search", AgentComponentKind::Tool),
            2,
            AgentLibraryLifecycle::Withdrawn,
            10,
            20,
        )
        .expect("a connector pack member may be withdrawn");
        assert_eq!(withdrawn.schema_version, AGENT_COMPONENT_SCHEMA_VERSION);
        let encoded = serde_json::to_string(&withdrawn).expect("encodes");
        let decoded: AgentComponentEntry =
            serde_json::from_str(&encoded).expect("a withdrawn entry decodes");
        assert_eq!(
            decoded, withdrawn,
            "a withdrawn entry must decode unchanged from the bumped schema"
        );
        decoded
            .validate()
            .expect("the decoded withdrawn entry still agrees it is schema version 3");
    }

    // spec: MEDULLA-DECISION-ENGINE-R704.1
    #[test]
    fn playbook_body_names_a_trigger_from_the_closed_set() {
        let playbook = |attributes: &[(&str, &str)]| {
            let mut d = draft("playbook:restart-flapping", AgentComponentKind::Playbook);
            d.attributes = attributes
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            d.validate()
        };
        for trigger in ["service_down", "service_flapping", "resource_pressure"] {
            playbook(&[("trigger", trigger)]).expect(trigger);
        }
        playbook(&[
            ("trigger", "ticket_class"),
            ("ticket_class", "access-request"),
        ])
        .expect("a ticket-class playbook names its class");

        for bad in [
            playbook(&[]),
            playbook(&[("trigger", "  ")]),
            playbook(&[("trigger", "meltdown")]),
            playbook(&[("trigger", "ticket_class")]),
            playbook(&[("trigger", "service_down"), ("ticket_class", "x")]),
        ] {
            assert!(bad.unwrap_err().starts_with("MALFORMED_PLAYBOOK"));
        }
        assert_eq!(AgentComponentKind::Playbook.as_str(), "playbook");
        assert_eq!(
            AgentComponentKind::Playbook.publish_authz_action(),
            "agent:component-write"
        );
    }
}
