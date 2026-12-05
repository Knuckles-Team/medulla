//! Modules moved here from `medulla-h-decide-served-tests` (hard cutover, no re-exports).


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
mod process_decision_tests;
mod process_remediation_tests;
#[cfg(feature = "query")]
mod reputation_tests;
mod serving_technique_tests;
mod writeback_queue_tests;
mod probe_selection_tests;
mod probe_verdict_tests;
mod revert_family_tests;
// MEDULLA-DECISION-ENGINE-R072.100: one span per pipeline stage.
mod run_observation_tests;
// MEDULLA-DECISION-ENGINE-R146.3: temporal basis, served.
mod temporal_basis_tests;
mod retrieval_eval_tests;
mod reward_decomposition_tests;
mod step_verification_tests;
// MEDULLA-DECISION-ENGINE-R703.3: skill gaps, neologisms and merges, served.
mod skill_evolution_tests;
// MEDULLA-DECISION-ENGINE-R704.3: playbook triage, served.
mod playbook_triage_tests;
// MEDULLA-DECISION-ENGINE-R177.3 to R177.5: usage guidance served through Decide.
#[cfg(feature = "redb")]
mod usage_guidance_tests;
