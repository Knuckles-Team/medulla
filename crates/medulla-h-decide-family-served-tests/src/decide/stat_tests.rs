//! Modules moved here from `medulla-h-decide-family-tests` (hard cutover, no re-exports).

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

mod commit_tests;
// MEDULLA-DECISION-ENGINE-R100.1.1: feedback events recorded through DecisionLog learn.
mod feedback_tests;
// MEDULLA-DECISION-ENGINE-R132.3: retrieved entries admitted by trust tier.
mod entry_trust_tests;
// MEDULLA-DECISION-ENGINE-R701.4, R701.5: failure refusals and gap evidence.
mod failure_patterns_tests;
// MEDULLA-DECISION-ENGINE-R710.3, R710.4, R710.5: friction reports.
mod friction_report_tests;
// MEDULLA-DECISION-ENGINE-R138.100.2: served generated-code admission.
mod generated_code_admission_tests;
// MEDULLA-DECISION-ENGINE-R137.14: the served held-out replacement gate.
mod context_replacement_tests;
// MEDULLA-DECISION-ENGINE-R137.100: relevance-triggered instruction disclosure.
mod instruction_disclosure_tests;
// MEDULLA-DECISION-ENGINE-R106.1: council coordination, served.
mod council_tests;
// MEDULLA-DECISION-ENGINE-R135.12 to R135.14: insight submission and selection, served.
mod insight_tests;
// MEDULLA-DECISION-ENGINE-R134.100: the served fan-out aggregation.
mod fanout_tests;
// MEDULLA-DECISION-ENGINE-R803.8: adoption, contrast and lesson stored in one write, served.
mod harness_adoption_tests;
// MEDULLA-DECISION-ENGINE-R805.15: an operator reviews an evaluated revision, served.
mod connector_triage_tests;
#[cfg(feature = "query")]
mod evaluator_tests;
mod knob_tests;
mod lifecycle_record_tests;
mod nl_tests;
mod review_tests;
// MEDULLA-DECISION-ENGINE-R031.100: paper relevance admission.
#[cfg(feature = "query")]
mod paper_admission_tests;
// MEDULLA-DECISION-ENGINE-R038.3: the served held-item admission gate.
mod held_item_admission_tests;
mod item_recommendation_tests;
// MEDULLA-DECISION-ENGINE-R020.1.1: context digest and matched history.
mod comparative_analysis_tests;
mod memory_change_tests;
// MEDULLA-DECISION-ENGINE-R818: probe selection, served.
mod feedback_loop_tests;
// MEDULLA-DECISION-ENGINE-R174.8: drift monitors select the shards a refresh covers.
mod drift_refresh_tests;
// MEDULLA-DECISION-ENGINE-R174.9: fresh data through the search source.
mod freshness_refresh_tests;
// MEDULLA-DECISION-ENGINE-R162.3: field shielding, served.
mod field_shielding_tests;
mod limit_guard_tests;
#[cfg(feature = "statechart")]
mod org_runtime_tests;
