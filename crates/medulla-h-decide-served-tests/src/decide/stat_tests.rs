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

mod tool_subset_tests;
// MEDULLA-DECISION-ENGINE-R711.3, R711.4, R711.5: the skill evaluation job.
mod skill_eval_tests;
// MEDULLA-DECISION-ENGINE-R712.3, R712.4, R712.5: ablation, canary and compile staleness.
mod skill_ablation_tests;
mod skill_tier_tests;
// MEDULLA-DECISION-ENGINE-R133.3: the served runtime quota.
mod runtime_quota_tests;
// MEDULLA-DECISION-ENGINE-R135.17.1: the replay row of a stored program.
mod program_match_tests;
// MEDULLA-DECISION-ENGINE-R134.13: cited analyst synthesis, served.
mod synthesis_tests;
mod tool_necessity_tests;
mod tool_relevance_tests;
// MEDULLA-DECISION-ENGINE-R137.15: the served sub-call admission check.
mod scope_bound_tests;
mod sub_call_admission_tests;
// MEDULLA-DECISION-ENGINE-R817: the revision proposal list, tenant scoped and paged.
mod process_plan_tests;
mod prompt_candidate_tests;
#[cfg(feature = "query")]
mod retrieval_plan_tests;
mod revision_proposal_tests;
mod run_credit_tests;
mod session_note_tests;
#[cfg(test)]
mod transfer_tests;
// MEDULLA-DECISION-ENGINE-R174.7.3.1: serve the scoped adapter.
#[cfg(feature = "query")]
mod scoped_adapter_tests;
// EH-528: replay evaluation (its validation kernels are finance's).
mod planning_admission_tests;
#[cfg(feature = "finance")]
mod replay_tests;
mod schema_mapping_tests;
mod skill_upgrade_tests;
mod team_coordination_tests;
mod telemetry_tests;
mod trajectory_tests;
// MEDULLA-DECISION-ENGINE-R750: bounded multi-step reasoning search, served.
mod thought_search_tests;
// MEDULLA-DECISION-ENGINE-R100.100.2: served pinned ranking evaluation.
mod population_tests;
mod research_voi_tests;
mod safety_bound_tests;
