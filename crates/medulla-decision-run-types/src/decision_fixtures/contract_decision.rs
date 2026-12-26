//! Valid sample values for the Decide layer's wire types.
//!
//! Built by construction rather than decoded from a fixture, so a field added
//! to a record makes this file fail to compile instead of making a test pass
//! against a value that no longer has the shape it claims.

use medulla_agent_graph_types::agent_fixtures::agent_library::mutation_context;
use medulla_agent_types::agent_component::DecisionPolicyRef;
use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_agent_types::{
    agent_component::AgentComponentFacts, agent_component::AgentComponentKind,
    agent_component::ComponentDependency,
};
use medulla_decision_policy_types::solve::Algorithm;
use medulla_decision_statistical_types::solve::objective::ObjectiveValue;
use medulla_query_types::solve_scalar::Scalar;
use medulla_types::evidence_class::EvidenceClass;
use {
    medulla_decision_statistical_types::decision::record::premise::CoverageDerivation,
    medulla_decision_statistical_types::decision::record::premise::DerivationEdge,
    medulla_decision_statistical_types::decision::record::premise::EdgeSource,
    medulla_decision_statistical_types::decision::record::premise::Elimination,
    medulla_decision_statistical_types::decision::record::premise::PremiseClass,
    medulla_decision_statistical_types::decision::record::premise::PremiseProvenance,
    medulla_decision_statistical_types::decision::record::premise::PremiseRef,
    medulla_decision_statistical_types::decision::record::premise::Violation,
    medulla_decision_statistical_types::decision::ColdStart,
    medulla_decision_statistical_types::decision::DecisionPolicy,
    medulla_decision_statistical_types::decision::ObjectiveLevelKind,
    medulla_decision_statistical_types::decision::ObjectiveOrder,
    medulla_decision_statistical_types::decision::UnitRationalWire,
    medulla_decision_statistical_types::decision::UnknownCostRule,
    medulla_decision_statistical_types::decision::DECISION_POLICY_SCHEMA_VERSION,
    medulla_decision_statistical_types::decision::DECISION_RECORD_SCHEMA_VERSION,
    medulla_decision_types::decision::record::AbstainReason,
    medulla_decision_types::decision::record::CandidateFacts,
    medulla_decision_types::decision::record::CandidateSourceRecord,
    medulla_decision_types::decision::record::DecisionInputs,
    medulla_decision_types::decision::record::DecisionOutcome,
    medulla_decision_types::decision::record::DecisionQuestion,
    medulla_decision_types::decision::record::DecisionRecord,
    medulla_decision_types::decision::record::DerivationClass,
    medulla_decision_types::decision::record::ResolutionKind,
    medulla_decision_types::decision::record::SlotAssignment,
    medulla_decision_types::decision::record::SolverIdentity,
    medulla_decision_types::decision::record::TraceFidelity,
    medulla_decision_types::decision::record::WhyNot,
    medulla_decision_types::decision::request::AssemblyConstraints,
    medulla_decision_types::decision::request::AssemblyRequest,
    medulla_decision_types::decision::request::AssemblyRequirements,
    medulla_decision_types::decision::request::DecisionCommitRequest,
    medulla_decision_types::decision::request::LibraryCandidateScope,
    medulla_decision_types::decision::statistical::DecideRequest,
};

use medulla_decision_policy_types::decision_fixtures::contract_solver as solver;
use medulla_method_contract::{test_support::wave::bounded, test_support::wave::digest_text};

/// A pinned component reference.
pub fn dependency(component_id: &str, kind: AgentComponentKind) -> ComponentDependency {
    ComponentDependency {
        component_id: component_id.to_string(),
        kind,
        definition_digest: digest_text(0x11),
    }
}

/// The engine-default-shaped policy.
pub fn policy() -> DecisionPolicy {
    DecisionPolicy {
        schema_version: DECISION_POLICY_SCHEMA_VERSION,
        objective: ObjectiveOrder::Lexicographic {
            levels: bounded(vec![
                ObjectiveLevelKind::Uncovered,
                ObjectiveLevelKind::Components,
                ObjectiveLevelKind::DeclaredCost,
                ObjectiveLevelKind::DeclaredP95Latency,
            ]),
        },
        unknown_cost: UnknownCostRule::ExcludeWhenStrict,
        accepted_gap: Scalar::new(0),
        node_budget: 100_000,
        max_templates: 8,
        max_slots: 6,
        max_nogood_rounds: 8,
        max_why_not_per_slot: 4,
        a2a_requires_observation: true,
        cold_start: ColdStart::DeterministicOnly,
        statistical: None,
        topology: None,
        reasoning: std::collections::BTreeMap::new(),
        knobs: Default::default(),
        safety_bounds: Default::default(),
        limits: Default::default(),
        entry_trust: Default::default(),
        approval_required: false,
    }
}

/// One assembly question.
pub fn assembly_request() -> AssemblyRequest {
    AssemblyRequest {
        tenant_id: "tenant-a".to_string(),
        requirements: AssemblyRequirements {
            tasks: bounded(vec!["eg:task/research".to_string()]),
            capabilities: bounded(vec!["eg:capability/retrieval".to_string()]),
            task_mappings: bounded(Vec::new()),
            unmapped_task_digests: bounded(Vec::new()),
            constraints: AssemblyConstraints::default(),
            pins: bounded(Vec::new()),
            denies: bounded(vec!["component-denied".to_string()]),
            topology: None,
            required_input_media: bounded(Vec::new()),
        },
        candidates: LibraryCandidateScope {
            kinds: bounded(vec![AgentComponentKind::Tool]),
            classification_under: Some("eg:capability".to_string()),
        },
        templates: bounded(Vec::new()),
        policy: DecisionPolicyRef::Default,
        solver: None,
        primitive_edges: bounded(Vec::new()),
        replacements: bounded(Vec::new()),
        assistant_profile_ref: None,
        coding_agent: None,
        evidence_streams: Default::default(),
        patterns: Default::default(),
        prompts: Default::default(),
        step_contracts: Default::default(),
        template_key: None,
        tool_set: None,
    }
}

/// One premise of every class the record vocabulary has.
pub fn premises() -> Vec<PremiseRef> {
    [
        (
            PremiseClass::Definition,
            PremiseProvenance::NativeOntology {
                ontology_digest: digest_text(0x31),
            },
        ),
        (
            PremiseClass::Proof,
            PremiseProvenance::Policy {
                policy_digest: digest_text(0x32),
            },
        ),
        (
            PremiseClass::Claim,
            PremiseProvenance::Publisher {
                component_id: "component-a".to_string(),
                definition_digest: digest_text(0x33),
            },
        ),
        (
            PremiseClass::Claim,
            PremiseProvenance::ConnectorPack {
                connector: "connector-a".to_string(),
                binding_revision: 3,
                pack_digest: digest_text(0x34),
                entry_digest: digest_text(0x35),
            },
        ),
        (
            PremiseClass::Claim,
            PremiseProvenance::ClaimedMapping {
                text_digest: digest_text(0x36),
                producer: "mapper-a".to_string(),
            },
        ),
        (
            PremiseClass::Observation,
            PremiseProvenance::Observation {
                evaluation_id: "evaluation-a".to_string(),
            },
        ),
        (
            PremiseClass::Definition,
            PremiseProvenance::Request {
                field: "requirements.capabilities".to_string(),
            },
        ),
    ]
    .into_iter()
    .map(|(class, provenance)| PremiseRef {
        subject: "component-a".to_string(),
        fact: "classification".to_string(),
        class,
        provenance,
        trust_tier: None,
    })
    .collect()
}

/// Every elimination rule the record vocabulary has.
pub fn every_violation() -> Vec<Violation> {
    vec![
        Violation::Denied,
        Violation::Withdrawn,
        Violation::Retired,
        Violation::IneligibleExternalAgent,
        Violation::ContextWindowTooSmall {
            required: 64_000,
            available: 8_000,
        },
        Violation::MissingToolSupport,
        Violation::MissingStructuredOutput,
        Violation::MissingModality {
            iri: "eg:modality/image".to_string(),
        },
        Violation::UnknownCostUnderStrictBudget,
        Violation::OverBudget {
            level: ObjectiveLevelKind::DeclaredCost,
        },
        Violation::TemplateValidation {
            code: "SLOT_KIND_MISMATCH".to_string(),
        },
        Violation::UnknownLatencyUnderBudget,
        Violation::InfeasibleWhenForced,
        Violation::PrimitiveContract {
            code: "PRIMITIVE_EDGE_MISMATCH".to_string(),
        },
        Violation::Inadequate,
        Violation::UnknownAdequacy,
    ]
}

/// Every abstention reason the decision vocabulary has.
pub fn every_abstain_reason() -> Vec<AbstainReason> {
    vec![
        AbstainReason::UncoveredCapability {
            capability: "eg:capability/retrieval".to_string(),
        },
        AbstainReason::UnresolvedCapabilityIri {
            iri: "urn:vendor:thing".to_string(),
        },
        AbstainReason::UnmappedTask {
            text_digest: digest_text(0x41),
        },
        AbstainReason::Infeasible {
            constraints: bounded(vec!["cover:eg:capability/retrieval".to_string()]),
        },
        AbstainReason::BudgetExhausted {
            incumbent: Some("component-a".to_string()),
            lower_bound: Scalar::new(12),
        },
        AbstainReason::UnknownFact {
            component_id: "component-a".to_string(),
            field: "cost".to_string(),
        },
        AbstainReason::IneligibleExternalAgent {
            component_id: "component-b".to_string(),
        },
        AbstainReason::RecordTooLarge { bytes: 65_537 },
        AbstainReason::PolicyLoosening {
            field: "node_budget".to_string(),
        },
        AbstainReason::InsufficientConfidence,
    ]
}

/// Both conclusions an assembly can reach.
pub fn every_decision_outcome() -> Vec<DecisionOutcome> {
    vec![
        DecisionOutcome::Solved {
            graph_digest: digest_text(0x51),
            slots: bounded(vec![SlotAssignment {
                slot: "tool".to_string(),
                component: dependency("component-a", AgentComponentKind::Tool),
            }]),
            certificate: Box::new(solver::certificate()),
            topology: None,
        },
        DecisionOutcome::Abstained {
            reasons: bounded(every_abstain_reason()),
        },
    ]
}

fn candidate_facts() -> CandidateFacts {
    CandidateFacts {
        component_id: "component-a".to_string(),
        kind: AgentComponentKind::Tool,
        entry_revision: 4,
        definition_digest: digest_text(0x61),
        lifecycle: AgentLibraryLifecycle::Published,
        classification: bounded(vec!["eg:capability/retrieval".to_string()]),
        required_capabilities: bounded(vec!["eg:capability/action".to_string()]),
        declared_capabilities: bounded(vec!["urn:vendor:search".to_string()]),
        requires: bounded(vec![dependency(
            "component-b",
            AgentComponentKind::ModelProfile,
        )]),
        facts: AgentComponentFacts::Opaque,
        fact_premises: bounded(premises()),
        primitive: None,
        size: None,
        adequacy: None,
        observed_run_cost: None,
    }
}

fn inputs() -> DecisionInputs {
    DecisionInputs {
        request: assembly_request(),
        candidates: bounded(vec![candidate_facts()]),
        ontology_digest: digest_text(0x71),
        policy: policy(),
        policy_digest: digest_text(0x72),
        catalog_digest: digest_text(0x73),
        solver: SolverIdentity {
            algorithm: Algorithm::DepthFirstDualAscent,
            node_budget: 100_000,
        },
        templates: bounded(Vec::new()),
        topology: None,
        profile: None,
        receipt_age_limit_s: None,
        steps: Default::default(),
        prompt_selection: None,
        candidate_cut: None,
        narrowed_from: None,
    }
}

/// One complete assembly record, carrying `outcome`.
pub fn record(outcome: DecisionOutcome) -> DecisionRecord {
    DecisionRecord {
        schema_version: DECISION_RECORD_SCHEMA_VERSION,
        record_id: "decision:0011".to_string(),
        tenant_id: "tenant-a".to_string(),
        caller_principal: "caller-a".to_string(),
        created_at_ms: 1_700_000_000_000,
        question: DecisionQuestion::Assemble,
        candidate_source: CandidateSourceRecord::AgentLibrary {
            kinds: bounded(vec![AgentComponentKind::Tool]),
            classification_under: Some("eg:capability".to_string()),
        },
        inputs: inputs(),
        inputs_digest: digest_text(0x81),
        resolution_kind: ResolutionKind::Optimization,
        evidence_class: EvidenceClass::Claim,
        derivation_class: DerivationClass::Proof,
        trace_fidelity: TraceFidelity::Truncated {
            dropped: bounded(vec!["why_not".to_string()]),
        },
        premises: bounded(premises()),
        eliminated: bounded(
            every_violation()
                .into_iter()
                .map(|violation| Elimination {
                    component_id: "component-c".to_string(),
                    violation,
                })
                .collect(),
        ),
        derivations: bounded(vec![CoverageDerivation {
            required: "eg:capability/retrieval".to_string(),
            covered_by: Some("component-a".to_string()),
            chain: bounded(vec![
                DerivationEdge {
                    narrower: "eg:capability/retrieval/web-search".to_string(),
                    broader: "eg:capability/retrieval".to_string(),
                    source: EdgeSource::NativeOntology,
                    class: PremiseClass::Definition,
                },
                DerivationEdge {
                    narrower: "urn:vendor:search".to_string(),
                    broader: "eg:capability/retrieval".to_string(),
                    source: EdgeSource::ComponentClassification {
                        component_id: "component-a".to_string(),
                    },
                    class: PremiseClass::Claim,
                },
            ]),
        }]),
        outcome,
        why_not: bounded(vec![WhyNot {
            component_id: "component-c".to_string(),
            slot: "tool".to_string(),
            forced_objective: Some(ObjectiveValue {
                levels: Vec::new(),
                scalar: Scalar::new(9),
            }),
            violation: Some(Violation::Denied),
        }]),
        uniqueness: bounded(Vec::new()),
        record_digest: digest_text(0x91),
    }
}

/// One commit of the solved record.
pub fn commit_request() -> DecisionCommitRequest {
    let solved = every_decision_outcome()
        .into_iter()
        .next()
        .expect("the solved outcome is first");
    DecisionCommitRequest {
        context: mutation_context(),
        record: record(solved),
        expected_catalog_digest: digest_text(0x73),
        topology: None,
        retry_of: None,
        approval: None,
    }
}

/// A unit rational that is inside every bound.
pub fn unit_rational(numerator: u64, denominator: u64) -> UnitRationalWire {
    UnitRationalWire::new(numerator, denominator).expect("sample rational is inside its bounds")
}

/// One evaluate-only statistical question.
pub fn decide_request() -> DecideRequest {
    super::contract_statistical::decide_request()
}
