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

mod er_proposals_tests;
// MEDULLA-DECISION-ENGINE-R157.3, R157.4: the served delegation quality gate.
mod delegation_quality_tests;
mod distilled_rank_tests;
// MEDULLA-DECISION-ENGINE-R160.3: package runs recorded through DecisionLog learn.
mod package_run_tests;
// MEDULLA-DECISION-ENGINE-R823, R825: reasoning paradigm and model capacity questions.
mod model_capacity_tests;
// MEDULLA-DECISION-ENGINE-R163.3, R163.4: graph intake served through Decide.
mod graph_intake_tests;
// MEDULLA-DECISION-ENGINE-R702.3 to R702.5: human corrections planned by CorrectionRecord.
mod correction_tests;
// MEDULLA-DECISION-ENGINE-R708.3, R708.4, R708.5: knowledge flags.
mod knowledge_flag_tests;
// MEDULLA-DECISION-ENGINE-R709.3 to R709.7: the knowledge curation cycle.
mod knowledge_curation_tests;
// MEDULLA-DECISION-ENGINE-R029.2.2: the served context budget partition.
mod context_budget_tests;
// MEDULLA-DECISION-ENGINE-R137.8: the served package selection journey.
mod context_package_tests;
// MEDULLA-DECISION-ENGINE-R136.4: served round verdict and stage allocation.
mod evolution_round_tests;
// MEDULLA-DECISION-ENGINE-R832: served credential reuse.
mod credential_reuse_tests;
// MEDULLA-DECISION-ENGINE-R137.3: the served over-window plan.
mod over_window_plan_tests;
// MEDULLA-SDLC-R013, R019.4: scenario runs and would-dispatch decisions in the one log.
mod connector_toolchoice_tests;
mod connector_writeback_tests;
mod ingest_shortfall_tests;
// MEDULLA-DECISION-ENGINE-R151.1: feature-importance model on the fit request.
mod concentration_tests;
mod defect_triage_tests;
mod exploration_pool_tests;
mod importance_penalty_tests;
#[cfg(feature = "statechart")]
mod loops_tests;
mod merge_arming_tests;
// MEDULLA-DECISION-ENGINE-R100.101.3: served grounded evaluation.
mod grounded_eval_tests;
// MEDULLA-DECISION-ENGINE-R161.3: correction admission, served.
mod correction_admission_tests;
// MEDULLA-DECISION-ENGINE-R148.3: command config, served.
mod command_config_tests;
mod curriculum_promotion_tests;
#[cfg(feature = "statechart")]
mod feature_match_tests;
// MEDULLA-DECISION-ENGINE-R176.3 to R176.5: the served load_set family.
mod load_set_tests;
