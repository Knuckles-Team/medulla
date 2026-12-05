//! Modules moved here from `medulla-h-decide-family-tests` (hard cutover, no re-exports).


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
mod review_tests;
mod connector_triage_tests;
#[cfg(feature = "query")]
mod evaluator_tests;
mod knob_tests;
mod lifecycle_record_tests;
mod nl_tests;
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
