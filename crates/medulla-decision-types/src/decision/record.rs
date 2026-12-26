//! `DecisionRecord` v1: the durable, re-checkable account of one assembly.
//!
//! The record carries its inputs, not a reference to them, because the point
//! is that a reader can re-derive the conclusion without the library it was
//! decided against still holding the same revisions. `created_at_ms` is
//! recorded and never read by the math, so replaying a record on another host
//! at another time produces the same digest.

#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod outcome;

use serde::{Deserialize, Serialize};

use super::primitive::PrimitiveContract;
use super::request::AssemblyRequest;
use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_agent_types::{
    agent_component::AgentComponentEntry, agent_component::AgentComponentFacts,
    agent_component::AgentComponentKind, agent_component::ComponentDependency,
};
use medulla_decision_statistical_types::decision::errors::DecisionErrorCode;
use medulla_decision_statistical_types::decision::policy::DecisionPolicy;
use medulla_method_contract::contract::BoundedVec;
use {
    medulla_decision_policy_types::solve::Algorithm,
    medulla_decision_policy_types::solve::Certificate,
};
use {
    medulla_decision_statistical_types::decision::size::Adequacy,
    medulla_decision_statistical_types::decision::size::ObservedRunCost,
    medulla_decision_statistical_types::decision::size::SourceSize,
};

pub use outcome::{AbstainReason, DecisionOutcome, SlotAssignment, WhyNot};
pub use {
    medulla_decision_statistical_types::decision::record::premise::CoverageDerivation,
    medulla_decision_statistical_types::decision::record::premise::DerivationEdge,
    medulla_decision_statistical_types::decision::record::premise::EdgeSource,
    medulla_decision_statistical_types::decision::record::premise::Elimination,
    medulla_decision_statistical_types::decision::record::premise::PremiseClass,
    medulla_decision_statistical_types::decision::record::premise::PremiseProvenance,
    medulla_decision_statistical_types::decision::record::premise::PremiseRef,
    medulla_decision_statistical_types::decision::record::premise::Violation,
};

/// The question a record answers. One variant in this wave; the tag exists so
/// a later question does not have to break the record shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DecisionQuestion {
    Assemble,
}

/// Where the candidates came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum CandidateSourceRecord {
    /// One tenant-bound agent library snapshot.
    AgentLibrary {
        kinds: BoundedVec<AgentComponentKind, 16>,
        #[serde(default)]
        classification_under: Option<String>,
    },
    /// An RLS-filtered graph plan, pinned by its plan digest.
    Graph { plan_digest: String },
    /// Options the caller declared, pinned by the digest of the declaration.
    Declared { options_digest: String },
}

/// How the conclusion was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ResolutionKind {
    Constraint,
    Entailment,
    Optimization,
    Statistical,
    Abstention,
}

/// The weakest class of evidence the conclusion rests on; defined in
/// `medulla-types` so the `ContextFacts` wire facts can cite it too.
use medulla_types::evidence_class::EvidenceClass;

/// How the derivation itself was produced. Only checkable derivations are
/// admitted in this wave, so the enum has one arm and a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DerivationClass {
    Proof,
}

/// How complete the recorded trace is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "fidelity", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum TraceFidelity {
    /// Every step is present.
    FullStep,
    /// Steps were dropped to stay inside the record bound; each is named.
    Truncated { dropped: BoundedVec<String, 16> },
}

/// The solver identity a record was decided under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SolverIdentity {
    pub algorithm: Algorithm,
    pub node_budget: u64,
}

/// Everything known about one candidate at decision time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CandidateFacts {
    pub component_id: String,
    pub kind: AgentComponentKind,
    pub entry_revision: u64,
    pub definition_digest: String,
    pub lifecycle: AgentLibraryLifecycle,
    pub classification: BoundedVec<String, 64>,
    pub required_capabilities: BoundedVec<String, 64>,
    pub declared_capabilities: BoundedVec<String, 64>,
    pub requires: BoundedVec<ComponentDependency, 256>,
    pub facts: AgentComponentFacts,
    /// The premises the facts above rest on.
    pub fact_premises: BoundedVec<PremiseRef, 32>,
    /// The typed primitive contract the component publishes, when its kind is
    /// a primitive and it declares schema digests
    /// (MEDULLA-DECISION-ENGINE-R036.100.1). Absent bytes stay unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primitive: Option<PrimitiveContract>,
    /// How large the component's source artifact is, when it declares a size
    /// (MEDULLA-DECISION-ENGINE-R014.100.1). Absent bytes stay unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<SourceSize>,
    /// Whether a recorded evaluation found the component adequate, when one
    /// did. Absent bytes stay unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adequacy: Option<Adequacy>,
    /// What one run cost, as the usage ledger recorded it, when the component
    /// declares it (MEDULLA-DECISION-ENGINE-R014.100.2). Absent bytes stay
    /// unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_run_cost: Option<ObservedRunCost>,
}

impl CandidateFacts {
    /// The facts a decision reads from one published component revision.
    ///
    /// The ONE constructor both sides of a decision use: `AgentAssemble`
    /// builds its candidates with it and `DecisionCommit` rebuilds them from
    /// the pinned revisions and compares, so "the stored facts equal the
    /// published facts" is an equality of two values this function produced,
    /// not a field-by-field comparison that could miss a field.
    ///
    /// Every fact a component carries is its publisher's assertion, so every
    /// premise here is a CLAIM pinned to the exact revision that asserted it.
    pub fn from_entry(entry: &AgentComponentEntry) -> Result<Self, DecisionErrorCode> {
        let bounded = |_| DecisionErrorCode::RecordTooLarge;
        let size = medulla_decision_statistical_types::decision::size::size_from_entry(entry)
            .map_err(|_| DecisionErrorCode::AssemblyInputsInvalid)?;
        let adequacy =
            medulla_decision_statistical_types::decision::size::adequacy_from_entry(entry)
                .map_err(|_| DecisionErrorCode::AssemblyInputsInvalid)?;
        let observed_run_cost =
            medulla_decision_statistical_types::decision::size::run_cost_from_entry(entry)
                .map_err(|_| DecisionErrorCode::AssemblyInputsInvalid)?;
        Ok(Self {
            component_id: entry.component_id.clone(),
            kind: entry.kind,
            entry_revision: entry.entry_revision,
            definition_digest: entry.definition_digest.clone(),
            lifecycle: entry.lifecycle,
            classification: BoundedVec::new(sorted(&entry.classification)).map_err(bounded)?,
            required_capabilities: BoundedVec::new(sorted(&entry.required_capabilities))
                .map_err(bounded)?,
            declared_capabilities: BoundedVec::new(sorted(&entry.declared_capabilities))
                .map_err(bounded)?,
            requires: BoundedVec::new(sorted(&entry.requires)).map_err(bounded)?,
            facts: entry.facts.clone(),
            fact_premises: BoundedVec::new(fact_premises(
                entry,
                &size,
                &adequacy,
                &observed_run_cost,
            ))
            .map_err(bounded)?,
            primitive: PrimitiveContract::from_entry(entry)
                .map_err(|_| DecisionErrorCode::AssemblyInputsInvalid)?,
            size,
            adequacy,
            observed_run_cost,
        })
    }

    /// Whether a declared classification term of this candidate is `iri` or
    /// is subsumed by it -- the relation coverage uses.
    pub fn classified_under(&self, iri: &str) -> bool {
        self.classification
            .iter()
            .any(|term| medulla_agent_types::agent_ontology::satisfies(term, iri))
    }
}

fn sorted<T: Clone + Ord>(values: &[T]) -> Vec<T> {
    let mut values = values.to_vec();
    values.sort();
    values.dedup();
    values
}

/// The claims a component revision makes, each pinned to that revision.
/// The publisher claims plus the two observations a size or adequacy
/// declaration rests on (MEDULLA-DECISION-ENGINE-R014.100.1): `source_size` and
/// `adequacy`, class `Observation`, each naming what measured it.
fn fact_premises(
    entry: &AgentComponentEntry,
    size: &Option<SourceSize>,
    adequacy: &Option<Adequacy>,
    observed_run_cost: &Option<ObservedRunCost>,
) -> Vec<PremiseRef> {
    let mut premises = publisher_premises(entry);
    let observation = |fact: &str, evaluation_id: String| PremiseRef {
        subject: entry.component_id.clone(),
        fact: fact.to_string(),
        class: PremiseClass::Observation,
        provenance: PremiseProvenance::Observation { evaluation_id },
        trust_tier: None,
    };
    if let Some(size) = size {
        premises.push(observation(
            "source_size",
            format!("revision:{}", size.measured_revision),
        ));
    }
    if let Some(adequacy) = adequacy {
        premises.push(observation("adequacy", adequacy.evaluation_id.clone()));
    }
    if let Some(cost) = observed_run_cost {
        premises.push(observation(
            "observed_run_cost",
            format!("ledger:{}", cost.measured_revision),
        ));
    }
    premises
}

fn publisher_premises(entry: &AgentComponentEntry) -> Vec<PremiseRef> {
    let asserted = [
        ("classification", !entry.classification.is_empty()),
        (
            "required_capabilities",
            !entry.required_capabilities.is_empty(),
        ),
        ("facts", !matches!(entry.facts, AgentComponentFacts::Opaque)),
    ];
    asserted
        .into_iter()
        .filter(|(_, present)| *present)
        .map(|(fact, _)| PremiseRef {
            subject: entry.component_id.clone(),
            fact: fact.to_string(),
            class: PremiseClass::Claim,
            provenance: PremiseProvenance::Publisher {
                component_id: entry.component_id.clone(),
                definition_digest: entry.definition_digest.clone(),
            },
            trust_tier: None,
        })
        .collect()
}

/// One operator-published graph template an assembly may fill, pinned to the
/// exact revision it was read at. Its `Agent` nodes are the slots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TemplateFacts {
    pub graph_id: String,
    pub entry_revision: u64,
    pub definition_digest: String,
    pub shape: medulla_agent_graph_types::agent_graph::AgentGraphShape,
    /// The template's published topology facts, when it declares them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topology: Option<medulla_agent_graph_types::agent_topology::TopologyFacts>,
}

impl TemplateFacts {
    /// The slot nodes: every `Agent` node, in shape order.
    pub fn slot_nodes(&self) -> Vec<&medulla_agent_graph_types::agent_graph::AgentGraphNode> {
        self.shape
            .nodes
            .iter()
            .filter(|node| node.kind.agent_pin().is_some())
            .collect()
    }
}

/// One step of a task, read from the request graph by `:hasStep`
/// (MEDULLA-ORCH-VOCAB-R007.1): the task it belongs to, its place in the one
/// step order, and the capability IRIs it requires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AssemblyStep {
    pub task: String,
    pub step: String,
    pub position: u16,
    pub capabilities: BoundedVec<String, 16>,
}

/// The complete input set, digested as `inputs_digest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionInputs {
    pub request: AssemblyRequest,
    /// Sorted by `component_id`, so the digest does not depend on read order.
    pub candidates: BoundedVec<CandidateFacts, 64>,
    pub ontology_digest: String,
    pub policy: DecisionPolicy,
    pub policy_digest: String,
    pub catalog_digest: String,
    pub solver: SolverIdentity,
    /// The graph templates the request named, read at their pinned revisions.
    /// Empty asks for a one-agent graph.
    #[serde(default)]
    pub templates: BoundedVec<TemplateFacts, 8>,
    /// What a topology question read beside the library: the composed schema
    /// digest, the entailed admissibility facts and the capacity headroom.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topology: Option<medulla_agent_graph_types::agent_topology::TopologyInputs>,
    /// The assistant-profile constraint the candidates were narrowed under
    /// (MEDULLA-DECISION-ENGINE-R036.107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<medulla_decision_program_types::decision::coding_agent::ProfileConstraint>,
    /// The resolved `coding_agent.max_receipt_age` the plan was checked with
    /// (MEDULLA-DECISION-ENGINE-R036.101); present exactly when the request
    /// carries a coding-agent question, so a replay reads the same limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt_age_limit_s: Option<u64>,
    /// The steps of the request's tasks, read by `:hasStep` and recorded so a
    /// replay reads the same steps (MEDULLA-ORCH-VOCAB-R007.1).
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub steps: BoundedVec<AssemblyStep, 64>,
    /// The system-prompt narrowing the candidates went through before the solve
    /// (MEDULLA-DECISION-ENGINE-R814.3 to R814.5), recorded so a replay lists the same
    /// prompt premises; absent when no connector system prompt was in scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_selection: Option<PromptSelection>,
    /// How many components matched when more did than one record holds
    /// (MEDULLA-DECISION-ENGINE-R065.1); absent when every match is a candidate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_cut: Option<CandidateCut>,
    /// What matched the scope before a profile, the system prompt or the agent kind of a slot
    /// narrowed it; absent when nothing was narrowed away. The commit holds it against the
    /// library, because it can not narrow again (MEDULLA-DECISION-ENGINE-R065.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narrowed_from: Option<NarrowedScope>,
}

/// Every component that matched the scope of a question, by number and by catalog digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct NarrowedScope {
    pub matched: u64,
    pub catalog_digest: String,
}

/// A candidate set that is the best part of what matched: every match was ranked, the best were
/// decided over, and this says what was left out (MEDULLA-DECISION-ENGINE-R065.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CandidateCut {
    /// How many matched the scope of the question.
    pub matched: u64,
    /// The rank of the last one that was decided over, counted from 1.
    pub last_rank: u64,
}

/// What the one system-prompt slot was narrowed to, and which prompts a failed connector
/// hid from the scope (MEDULLA-DECISION-ENGINE-R814.4, R814.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PromptSelection {
    /// The selected prompt, `None` when no candidate was legal and the solve decided over
    /// the full set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<SelectedPromptFacts>,
    /// Component ids of system prompts whose connector failed ontology admission; they
    /// were never candidates. Sorted.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub excluded: BoundedVec<String, 64>,
}

/// The chosen system prompt and why it was chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SelectedPromptFacts {
    pub prompt_component_id: String,
    /// The connector that supplied the prompt, empty for a non-pack component.
    pub connector: String,
    /// The prompt's content digest without its `sha256:` prefix.
    pub digest: String,
    /// The required capabilities the prompt serves, sorted.
    pub covered_capabilities: BoundedVec<String, 32>,
    /// `match_ratio * confidence`, Q32 (`1.0` is `1 << 32`).
    pub score_q32: i64,
}

/// The scope a uniqueness proof covers: the model the no-good re-solve
/// ran over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum UniquenessScope {
    /// The solved model, after step 1b removed its candidates.
    AfterElimination,
    /// The model rebuilt over every candidate, before any removal.
    AllCandidates,
}

/// One no-good re-solve that proved the solved selection unique in a scope:
/// its certificate, whose model digest covers the cut model, so a reader can
/// re-derive and verify the proof from the record's inputs alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct UniquenessProof {
    pub scope: UniquenessScope,
    pub certificate: Certificate,
}

/// One assembly decision, in full.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionRecord {
    pub schema_version: u16,
    pub record_id: String,
    pub tenant_id: String,
    /// Privacy-safe persistence id of the caller, never a display name.
    pub caller_principal: String,
    /// Recorded, and never read by the math.
    pub created_at_ms: u64,
    pub question: DecisionQuestion,
    pub candidate_source: CandidateSourceRecord,
    pub inputs: DecisionInputs,
    pub inputs_digest: String,
    pub resolution_kind: ResolutionKind,
    pub evidence_class: EvidenceClass,
    pub derivation_class: DerivationClass,
    pub trace_fidelity: TraceFidelity,
    pub premises: BoundedVec<PremiseRef, 1024>,
    pub eliminated: BoundedVec<Elimination, 64>,
    pub derivations: BoundedVec<CoverageDerivation, 32>,
    pub outcome: DecisionOutcome,
    pub why_not: BoundedVec<WhyNot, 64>,
    /// No-good re-solves that proved the solved selection unique; empty --
    /// and omitted from the wire -- when nothing was proven, so records
    /// without proofs keep their bytes.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub uniqueness: BoundedVec<UniquenessProof, 2>,
    pub record_digest: String,
}

impl DecisionRecord {
    /// The validating constructor. A decoded record becomes usable only after
    /// this returns it, so an unsupported version is a typed refusal instead
    /// of a digest mismatch nothing explains.
    pub fn checked(self) -> Result<Self, DecisionErrorCode> {
        if self.schema_version != schema_version_for(&self.inputs.request) {
            return Err(DecisionErrorCode::DecisionRecordVersionUnsupported);
        }
        if !matches!(self.question, DecisionQuestion::Assemble) {
            return Err(DecisionErrorCode::DecisionReplayMismatch);
        }
        Ok(self)
    }

    /// The topology plan a solved topology record carries.
    pub fn topology_plan(
        &self,
    ) -> Option<&medulla_agent_graph_types::agent_topology::TopologyPlan> {
        match &self.outcome {
            DecisionOutcome::Solved { topology, .. } => topology.as_deref(),
            DecisionOutcome::Abstained { .. } => None,
        }
    }

    /// Whether the outcome names an assembly.
    pub fn is_solved(&self) -> bool {
        matches!(self.outcome, DecisionOutcome::Solved { .. })
    }
}

/// The record version an assembly over `request` is sealed with: v1 for a plain
/// assembly, the topology version when the request asked a topology question.
pub fn schema_version_for(request: &AssemblyRequest) -> u16 {
    match request.requirements.topology {
        Some(_) => {
            medulla_decision_statistical_types::decision::TOPOLOGY_DECISION_RECORD_SCHEMA_VERSION
        }
        None => medulla_decision_statistical_types::decision::DECISION_RECORD_SCHEMA_VERSION,
    }
}

#[cfg(test)]
mod resolution_kind_tests {
    use super::ResolutionKind;

    // spec: MEDULLA-DECISION-ENGINE-R001.1
    #[test]
    fn resolution_kind_serialises_all_five_variants_with_stable_wire_names() {
        let kinds = [
            (ResolutionKind::Constraint, "constraint"),
            (ResolutionKind::Entailment, "entailment"),
            (ResolutionKind::Optimization, "optimization"),
            (ResolutionKind::Statistical, "statistical"),
            (ResolutionKind::Abstention, "abstention"),
        ];
        for (kind, wire) in kinds {
            let serialized = serde_json::to_string(&kind).unwrap();
            assert_eq!(serialized, format!("\"{wire}\""), "wire name {wire}");
            assert_eq!(
                serde_json::from_str::<ResolutionKind>(&serialized).unwrap(),
                kind
            );
        }
        // An unknown kind is refused, never guessed.
        assert!(serde_json::from_str::<ResolutionKind>("\"heuristic\"").is_err());
    }
}
