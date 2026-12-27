//! EH-012: assembly-level slate crediting (DECIDE-LAYER-DESIGN §6.4).
//!
//! An assembly is combinatorial, so an outcome is credited to the WHOLE
//! assembled graph -- the slate -- never split across its components (a
//! per-component utility would need a declared additive-reward assumption and
//! would be advisory at most). A committed v1 assembly record lives in the
//! Agent Library's `decision_records` table, not in the statistical log; an
//! independent evaluation of it joins by record id exactly like one of a
//! statistical record, and the outcome aggregate reports it under the
//! `assembly` question as option `slate:<graph digest>`.
//!
//! Visibility: a v1 record is library-sourced, so it is tenant-wide (§4.3),
//! which is the visibility of the inputs it was decided on.

use super::stat_log::evaluations_of;
use medulla_decision_run_types::decision::statistical::log::StoredEvaluation;
use {
    medulla_decision_types::decision::record::DecisionOutcome,
    medulla_decision_types::decision::record::DecisionRecord,
};

use medulla_persistence_catalog_ledgers::decision_record::DecisionRecordExt;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::decision_jobs::decode_artifact;
use medulla_persistence_records::decision_jobs::record_key;

/// The question id slate rows are aggregated under.
pub const SLATE_QUESTION: &str = "assembly";

/// One committed, solved assembly: the slate an outcome is credited to.
pub struct Slate {
    pub option_id: String,
    pub(super) policy_digest: String,
    pub decider: String,
    pub(super) created_at_ms: u64,
    /// `(slot, component id)` per slot, in slot order (EH-523 slate attribution).
    pub(super) slots: Vec<(String, String)>,
}

/// The slate of committed v1 record `record_id`, if it is a solved assembly.
pub fn slate_of(
    store: &AgentLibraryStore,
    tenant_id: &str,
    record_id: &str,
) -> Result<Option<Slate>, String> {
    let Some(body) = store.decision_record_body(tenant_id, record_id)? else {
        return Ok(None);
    };
    let record: DecisionRecord =
        medulla_persistence_records::previous_decision_form::decode_decision_body(&body)
            .map_err(|error| format!("COMPONENT_BODY_UNAVAILABLE: {error}"))?;
    let DecisionOutcome::Solved {
        graph_digest,
        slots,
        ..
    } = &record.outcome
    else {
        return Ok(None);
    };
    Ok(Some(Slate {
        option_id: format!("slate:{graph_digest}"),
        policy_digest: record.inputs.policy_digest.clone(),
        decider: record.caller_principal.clone(),
        created_at_ms: record.created_at_ms,
        slots: slots
            .iter()
            .map(|s| (s.slot.clone(), s.component.component_id.clone()))
            .collect(),
    }))
}

/// Every evaluated slate inside `window` with its evaluations, when the aggregate covers the
/// `assembly` question (or every question), read as they are walked. Evaluations of records
/// that ARE in the statistical log are not of a slate: the log itself joins those.
pub fn evaluated_slates<'a>(
    store: &'a AgentLibraryStore,
    tenant_id: &'a str,
    question_id: Option<&str>,
    window: (u64, u64),
) -> impl Iterator<Item = Result<(Slate, Vec<StoredEvaluation>), String>> + 'a {
    let asked = question_id.is_none_or(|q| q == SLATE_QUESTION);
    let mut last = String::new();
    asked
        .then(|| store.decision_rows(tenant_id, "evaluation:"))
        .into_iter()
        .flatten()
        .filter_map(move |row| {
            slate_at(store, tenant_id, row, &mut last)
                .map(|found| {
                    found.filter(|(s, _)| (window.0..=window.1).contains(&s.created_at_ms))
                })
                .transpose()
        })
}

/// The slate whose first evaluation `row` is; none for any other row.
fn slate_at(
    store: &AgentLibraryStore,
    tenant_id: &str,
    row: Result<(String, Vec<u8>), String>,
    last: &mut String,
) -> Result<Option<(Slate, Vec<StoredEvaluation>)>, String> {
    let stored: StoredEvaluation = decode_artifact(&row?.1, "decision outcome evaluation")?;
    let evaluation = &stored.evaluation;
    if *last == evaluation.record_id {
        return Ok(None);
    }
    last.clone_from(&evaluation.record_id);
    if store
        .decision_artifact(tenant_id, &record_key(&evaluation.record_id))?
        .is_some()
    {
        return Ok(None);
    }
    let Some(slate) = slate_of(store, tenant_id, &evaluation.record_id)? else {
        return Ok(None);
    };
    let evaluations = evaluations_of(store, tenant_id, &evaluation.record_id)?;
    let first = evaluations.first().map(|e| &e.evaluation.evaluation_id);
    Ok((first == Some(&evaluation.evaluation_id)).then_some((slate, evaluations)))
}
