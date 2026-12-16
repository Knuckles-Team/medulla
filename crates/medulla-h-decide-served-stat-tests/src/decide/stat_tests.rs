//! Modules moved here from `medulla-h-decide-served-tests` (hard cutover, no re-exports).

// The shared test prelude, each item named from its owning crate
// (MEDULLA-SDLC-R021.8): the statistical-release types from their owners, the
// shared harness from medulla-h-decide, the log journey's modules from the
// execution-answer partition, and the stat-tests crate's public helpers and
// modules from that crate — the test modules below resolve them all through
// `use super::*`, and no module re-exports another crate's items.
use medulla_agent_types::agent_component::DecisionPolicyRef;
use medulla_agent_types::{
    agent_component::AgentComponentKind, agent_component::AgentComponentPublishRequest,
    agent_component::ComponentDependency,
};
use medulla_decision_policy_types::decision::statistical::dataset::{
    ItemLabel, LabelSource, LabelledDataset, LabelledItem, OutcomeFidelity,
    LABELLED_DATASET_SCHEMA_VERSION,
};
use medulla_decision_program_types::decision::statistical::body::encode_body;
use medulla_decision_program_types::decision::statistical::features::{
    FeatureKind, FeatureSchemaBody, FeatureSpec, MissingValue, FEATURE_SCHEMA_VERSION,
};
use medulla_decision_run_types::decision::jobs::{
    DatasetSource, DecisionEvalOp, DecisionEvalRequest, DecisionFitOp, DecisionFitRequest,
    DecisionJobOutcome, DecisionJobOutput, DecisionJobRecord, EvalCandidate, LabelRegime,
    OpeEstimatorKind, OptimiserSpec, RecordWindow,
};
use medulla_decision_run_types::{
    decision::statistical::log::DecisionLogCommitted, decision::statistical::log::DecisionLogEntry,
    decision::statistical::log::DecisionLogOp,
    decision::statistical::log::DecisionOutcomeEvaluation, decision::statistical::log::EntryInputs,
    decision::statistical::log::OutcomeAggregate,
    decision::statistical::log::OutcomeAggregateRequest,
    decision::statistical::log::StoredEvaluation,
};
use medulla_decision_statistical_types::decision::numeric::{
    QuantScaleTag, QuantisedValue, UnitRationalWire,
};
use medulla_decision_statistical_types::decision::policy::{ColdStart, ExplorationBudget};
use medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind;
use medulla_decision_types::decision::request::LibraryCandidateScope;
use medulla_decision_types::decision::statistical::head::HeadKind;
use medulla_decision_types::decision::statistical::outcome::StatisticalOutcome;
use medulla_decision_types::decision::statistical::{
    CandidateSource, DecideRequest, DecisionBatch, FeatureMatrixRef, QuestionSafety,
    StatisticalDecisionRecord, StatisticalQuestion, TypedParam, TypedValue,
};
use medulla_types::evidence_class::EvidenceClass;
use medulla_types_contract::contract::BoundedVec;

use super::*;
use medulla_h_decide::decide::stat_test_support::*;
use medulla_h_decide_execution_answer_tests::decide::stat_tests::{delegation_tests, log_tests};
use medulla_persistence_records::agent_component::test_component_draft;
use medulla_persistence_records::agent_fixtures::mutation_context;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

mod reasoning_paradigm_tests;
mod retention_tests;
mod route_tests;
// MEDULLA-DECISION-ENGINE-R713.3 to R713.7: skill telemetry.
mod skill_telemetry_tests;
// MEDULLA-DECISION-ENGINE-R833: served scale intents.
mod scale_intent_tests;
// MEDULLA-DECISION-ENGINE-R038.2: the served tool-action admission gate.
mod tool_action_admission_tests;
// MEDULLA-DECISION-ENGINE-R134.12 and R134.12.1: the rung choice and the paired verdicts, served.
mod trajectory_ladder_tests;
// MEDULLA-DECISION-ENGINE-R828: the branch-merge conflict winner, served.
mod policy_activation_tests;
mod resolve_conflict_tests;
// MEDULLA-DECISION-ENGINE-R156.3 to R156.5: skill documents compile to programs, served.
mod skill_workflow_tests;
// MEDULLA-DECISION-ENGINE-R137.13: the served recursion-mode decision.
mod recursion_mode_tests;
#[cfg(feature = "redb")]
mod topology_tests;
// MEDULLA-PLACEMENT-R700.3: the served placement plan question.
#[cfg(all(feature = "decide", feature = "redb"))]
mod placement_plan_tests;
// MEDULLA-DECISION-ENGINE-R821: per-source trust and retrieval strategy adoption.
#[cfg(feature = "query")]
mod retrieval_adoption_tests;
#[cfg(feature = "query")]
mod run_adjustment_tests;
// EH-525: the learned reputation relation and SOURCE RELIABILITY.
mod pretool_risk_tests;
mod probe_selection_tests;
mod probe_verdict_tests;
mod process_decision_tests;
mod process_remediation_tests;
#[cfg(feature = "query")]
mod reputation_tests;
mod revert_family_tests;
mod serving_technique_tests;
mod writeback_queue_tests;
// MEDULLA-DECISION-ENGINE-R072.100: one span per pipeline stage.
mod run_observation_tests;
// MEDULLA-DECISION-ENGINE-R146.3: temporal basis, served.
mod retrieval_eval_tests;
mod reward_decomposition_tests;
mod step_verification_tests;
mod temporal_basis_tests;
// MEDULLA-DECISION-ENGINE-R703.3: skill gaps, neologisms and merges, served.
mod skill_evolution_tests;
// MEDULLA-DECISION-ENGINE-R704.3: playbook triage, served.
mod playbook_triage_tests;
// MEDULLA-DECISION-ENGINE-R177.3 to R177.5: usage guidance served through Decide.
#[cfg(feature = "redb")]
mod usage_guidance_tests;
