//! Retrieval outcomes on the decision log (EH-394, EH-395): the outcome join
//! (the one write a retrieval run makes) and the judged reading every
//! learned artefact is derived from. The read-only relations that serve what
//! was learned are [`super::stat_retrieval_views`].
//!
//! An outcome is stored under its record (`retrieval:<record>`) and read only
//! THROUGH that record: a reader that cannot see the record sees neither the
//! outcome nor anything learned from it.

use medulla_decision_run_types::decision::jobs::RecordWindow;
use medulla_decision_run_types::decision::statistical::log::DecisionLogEntry;
use medulla_decision_run_types::{
    decision::statistical::retrieval::RetrievalOutcome,
    decision::statistical::retrieval::StoredRetrievalOutcome,
};
use {
    medulla_decision_statistical_types::decision::statistical::errors::StatisticalErrorCode,
    medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind,
};
use {
    medulla_decision_stats_records::decision::retrieval::verdict,
    medulla_decision_stats_records::decision::retrieval::Verdict,
};

use medulla_h_decide_base::decide::stat_executor::ExecutionContext;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::decision_jobs::{decode_artifact, RETRIEVAL_OUTCOME_PREFIX};
use {
    medulla_h_decide_base::decide::stat_log::evaluations_of,
    medulla_h_decide_base::decide::stat_log::executed_option,
    medulla_h_decide_base::decide::stat_log_reader::held_in_memory,
    medulla_h_decide_base::decide::stat_log_reader::store_once,
    medulla_h_decide_base::decide::stat_log_reader::visible_entry,
    medulla_h_decide_base::decide::stat_log_reader::LogReader,
};
use {
    medulla_h_decide_base::decide::stat_support::default_statistical_policy,
    medulla_h_decide_base::decide::stat_support::refusal,
};

fn invalid(detail: impl std::fmt::Display) -> String {
    refusal(StatisticalErrorCode::ParameterInvalid, detail)
}

/// A visible outcome, its record and what the record's evaluations say.
pub struct JudgedOutcome {
    pub entry: DecisionLogEntry,
    pub stored: StoredRetrievalOutcome,
    pub verdict: Verdict,
}

/// Which records a read covers.
#[derive(Clone, Copy)]
pub struct Scope<'a> {
    pub question_id: Option<&'a str>,
    pub window: RecordWindow,
}

impl Scope<'_> {
    /// Every question, all time.
    pub const ALL: Scope<'static> = Scope {
        question_id: None,
        window: RecordWindow {
            from_ms: 0,
            to_ms: u64::MAX,
        },
    };

    fn covers(&self, entry: &DecisionLogEntry) -> bool {
        let record = &entry.record;
        let in_question = self
            .question_id
            .is_none_or(|q| q == record.question.question_id);
        in_question && (self.window.from_ms..=self.window.to_ms).contains(&record.created_at_ms)
    }
}

pub fn check_joinable(entry: Option<DecisionLogEntry>, reader: &LogReader) -> Result<(), String> {
    let entry = entry.ok_or_else(|| invalid("no committed record with that id is visible"))?;
    if entry.record.question.kind != QuestionKind::RetrievalPlan {
        return Err(invalid("an outcome joins a retrieval-plan record only"));
    }
    if executed_option(&entry.record.outcome).is_none() {
        return Err(invalid("the record executed no option"));
    }
    if entry.committed_by != reader.principal {
        return Err(
            "ACCESS_DENIED: a retrieval outcome is attested by the principal that committed \
             its record"
                .to_string(),
        );
    }
    Ok(())
}

/// The stored outcome of retrieval-plan record `record_id`, if one was recorded.
pub fn stored_outcome(
    store: &AgentLibraryStore,
    tenant_id: &str,
    record_id: &str,
) -> Result<Option<StoredRetrievalOutcome>, String> {
    store
        .decision_artifact(tenant_id, &format!("{RETRIEVAL_OUTCOME_PREFIX}{record_id}"))?
        .map(|bytes| decode_artifact(&bytes, "retrieval outcome"))
        .transpose()
}

/// Join one outcome to its committed, executed retrieval-plan record.
pub fn record_outcome(
    ctx: &ExecutionContext,
    reader: &LogReader,
    outcome: RetrievalOutcome,
) -> Result<StoredRetrievalOutcome, String> {
    outcome.check().map_err(invalid)?;
    check_joinable(
        visible_entry(ctx.store, reader, &outcome.record_id)?,
        reader,
    )?;
    let key = format!("{RETRIEVAL_OUTCOME_PREFIX}{}", outcome.record_id);
    let stored = StoredRetrievalOutcome {
        outcome,
        producer: reader.principal.clone(),
        recorded_at_ms: ctx.now_ms,
    };
    store_once(ctx, key, "retrieval outcome", stored, |existing, fresh| {
        existing.outcome == fresh.outcome && existing.producer == fresh.producer
    })
}

/// Every visible outcome in `scope`, each with its record's verdict.
pub fn judged_outcomes(
    store: &AgentLibraryStore,
    reader: &LogReader,
    scope: Scope<'_>,
) -> Result<Vec<JudgedOutcome>, String> {
    let floor = default_statistical_policy().min_outcome_fidelity;
    let judged = |row: Result<(String, Vec<u8>), String>| -> Result<Option<JudgedOutcome>, String> {
        let stored: StoredRetrievalOutcome = decode_artifact(&row?.1, "retrieval outcome")?;
        let Some(entry) = visible_entry(store, reader, &stored.outcome.record_id)? else {
            return Ok(None);
        };
        if !scope.covers(&entry) {
            return Ok(None);
        }
        let evaluations = evaluations_of(store, &reader.tenant_id, &entry.record.record_id)?;
        let verdict = verdict(&evaluations, &stored.producer, floor);
        Ok(Some(JudgedOutcome {
            entry,
            stored,
            verdict,
        }))
    };
    held_in_memory(
        store
            .decision_rows(&reader.tenant_id, RETRIEVAL_OUTCOME_PREFIX)
            .filter_map(|row| judged(row).transpose()),
    )
}
