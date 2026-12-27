//! The rows that lead to the newest decisions of the log (MEDULLA-DECISION-ENGINE-R066.5).
//!
//! A decision reads a few of the newest earlier ones: those of its own context, the outcomes of
//! one option, the rounds of one loop. Each of these questions has a key family of its own,
//! ordered newest first, so the answer is read from its beginning and its cost is that of the
//! rows it names, whatever else the log holds. The rows are written and removed by the one
//! writer of decision artifacts, in the transaction of the row they lead to; a reader still
//! loads the record and judges whether its caller may see it.

use medulla_decision_run_types::decision::statistical::log::{DecisionLogEntry, StoredEvaluation};
use medulla_decision_run_types::decision::statistical::retrieval::StoredRetrievalOutcome;
use medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind;
use medulla_decision_types::decision::statistical::TypedValue;
use medulla_query_types::solve_scalar::digest_text;
use redb::ReadableTable;

use super::agent_library::AgentLibraryStore;
use super::decision_jobs::{
    decode_artifact, encode_artifact, record_key, DecisionRows, RETRIEVAL_OUTCOME_PREFIX,
};

/// One question the log answers newest first.
#[derive(Debug, Clone, Copy)]
pub enum LogFamily<'a> {
    /// Executed decisions of one principal in one context, by the time they were made.
    Context {
        /// The principal that made them.
        principal: &'a str,
        /// The digest of the context they share.
        context: &'a str,
    },
    /// The decisions of [`LogFamily::Context`], executed or not, that have an outcome.
    OutcomeContext {
        /// The principal that made them.
        principal: &'a str,
        /// The digest of the context they share.
        context: &'a str,
    },
    /// Decisions of one question that have an outcome, by the time they were made.
    OutcomeQuestion(&'a str),
    /// Outcomes of one option, by the time they were recorded.
    Option(&'a str),
    /// Outcomes of the options whose id starts with this word and a colon, likewise.
    OptionsNamed(&'a str),
    /// The rounds of one feedback loop, the highest first.
    Loop(&'a str),
    /// Instruction disclosures, by the time they were made.
    Disclosures,
    /// Stored retrieval outcomes, by the time they were recorded.
    Retrievals,
}

impl LogFamily<'_> {
    fn prefix(&self) -> String {
        let digest = |value: &[&str]| digest_text("medulla/decision-log-index", &value);
        match self {
            Self::Context { principal, context } => {
                format!("log-index:context:{}:", digest(&[principal, context]))
            }
            Self::OutcomeContext { principal, context } => {
                format!(
                    "log-index:outcome-context:{}:",
                    digest(&[principal, context])
                )
            }
            Self::OutcomeQuestion(question) => {
                format!("log-index:outcome-question:{}:", digest(&[question]))
            }
            Self::Option(option) => format!("log-index:option:{}:", digest(&[option])),
            Self::OptionsNamed(word) => {
                format!("log-index:options-named:{}:", digest(&[word]))
            }
            Self::Loop(loop_id) => format!("log-index:loop:{}:", digest(&[loop_id])),
            Self::Disclosures => "log-index:disclosure:".to_string(),
            Self::Retrievals => "log-index:retrieval:".to_string(),
        }
    }

    /// Lexical order is newest (highest) first.
    fn position(&self, at: u64) -> String {
        format!("{}{:020}:", self.prefix(), u64::MAX - at)
    }
}

/// The record, and for an outcome the evaluation, one row leads to.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LogRef {
    /// The record to load.
    pub record_id: String,
    /// The evaluation of that record; absent where the row leads to the record itself.
    pub evaluation_id: Option<String>,
}

/// The rows that lead to the stored row `key`: none for a row that is not of the log.
pub(crate) fn rows_of<'txn>(
    table: &impl ReadableTable<(&'static str, &'static str), &'static [u8]>,
    tenant_id: &'txn str,
    key: &'txn str,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let is_record = key.starts_with("record:");
    let is_retrieval = key.starts_with(RETRIEVAL_OUTCOME_PREFIX);
    if !is_record && !is_retrieval && !key.starts_with("evaluation:") {
        return Ok(Vec::new());
    }
    let stored = |key: &str| -> Result<Option<Vec<u8>>, String> {
        Ok(table
            .get((tenant_id, key))
            .map_err(|error| error.to_string())?
            .map(|row| row.value().to_vec()))
    };
    let Some(bytes) = stored(key)? else {
        return Ok(Vec::new());
    };
    if is_record {
        return match decode_artifact::<DecisionLogEntry>(&bytes, "decision log entry") {
            Ok(entry) => record_rows(&entry),
            Err(_) => Ok(Vec::new()),
        };
    }
    if is_retrieval {
        let Ok(stored) = decode_artifact::<StoredRetrievalOutcome>(&bytes, "retrieval outcome")
        else {
            return Ok(Vec::new());
        };
        let leads_here = encode_artifact(&LogRef {
            record_id: stored.outcome.record_id.clone(),
            evaluation_id: None,
        })?;
        let position = LogFamily::Retrievals.position(stored.recorded_at_ms);
        return Ok(vec![(position + &stored.outcome.record_id, leads_here)]);
    }
    let Ok(evaluation) = decode_artifact::<StoredEvaluation>(&bytes, "decision outcome evaluation")
    else {
        return Ok(Vec::new());
    };
    // An outcome of an assembly has no record in this log.
    let Some(bytes) = stored(&record_key(&evaluation.evaluation.record_id))? else {
        return Ok(Vec::new());
    };
    match decode_artifact::<DecisionLogEntry>(&bytes, "decision log entry") {
        Ok(entry) => outcome_rows(&entry, &evaluation),
        Err(_) => Ok(Vec::new()),
    }
}

fn record_rows(entry: &DecisionLogEntry) -> Result<Vec<(String, Vec<u8>)>, String> {
    let record = &entry.record;
    let leads_here = encode_artifact(&LogRef {
        record_id: record.record_id.clone(),
        evaluation_id: None,
    })?;
    let mut keys = Vec::new();
    if let Some(context) = record.inputs.context_digest.as_deref() {
        if record.outcome.executed_option().is_some() {
            let family = LogFamily::Context {
                principal: &record.caller_principal,
                context,
            };
            keys.push(family.position(record.created_at_ms));
        }
    }
    match record.question.kind {
        QuestionKind::InstructionDisclosure => {
            keys.push(LogFamily::Disclosures.position(record.created_at_ms));
        }
        QuestionKind::FeedbackLoop => {
            keys.extend(record.inputs.params.iter().filter_map(|param| {
                let TypedValue::Feedback(feedback) = &param.value else {
                    return None;
                };
                Some(LogFamily::Loop(&feedback.loop_id).position(u64::from(feedback.round)))
            }));
        }
        _ => {}
    }
    Ok(keys
        .into_iter()
        .map(|key| (key + &record.record_id, leads_here.clone()))
        .collect())
}

fn outcome_rows(
    entry: &DecisionLogEntry,
    stored: &StoredEvaluation,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let record = &entry.record;
    let to_record = encode_artifact(&LogRef {
        record_id: record.record_id.clone(),
        evaluation_id: None,
    })?;
    let mut rows = Vec::new();
    let mut lead = |family: LogFamily<'_>| {
        let key = family.position(record.created_at_ms) + &record.record_id;
        rows.push((key, to_record.clone()));
    };
    lead(LogFamily::OutcomeQuestion(&record.question.question_id));
    if let Some(context) = record.inputs.context_digest.as_deref() {
        lead(LogFamily::OutcomeContext {
            principal: &record.caller_principal,
            context,
        });
    }
    let Some(option) = record.outcome.executed_option() else {
        return Ok(rows);
    };
    let evaluation_id = &stored.evaluation.evaluation_id;
    let to_outcome = encode_artifact(&LogRef {
        record_id: record.record_id.clone(),
        evaluation_id: Some(evaluation_id.clone()),
    })?;
    let own = digest_text(
        "medulla/decision-log-outcome",
        &(&record.record_id, evaluation_id),
    );
    let named = option.split_once(':').map(|(word, _)| word);
    for family in
        std::iter::once(LogFamily::Option(option)).chain(named.map(LogFamily::OptionsNamed))
    {
        let key = family.position(stored.recorded_at_ms) + &own;
        rows.push((key, to_outcome.clone()));
    }
    Ok(rows)
}

/// What a [`LogFamily`] leads to, newest first, read as it is walked.
pub struct LogRefs<'a>(DecisionRows<'a>);

impl Iterator for LogRefs<'_> {
    type Item = Result<LogRef, String>;

    fn next(&mut self) -> Option<Self::Item> {
        let row = self.0.next()?;
        Some(row.and_then(|(_, bytes)| decode_artifact(&bytes, "decision log index row")))
    }
}

impl AgentLibraryStore {
    /// The records `family` leads to that are not younger than `newest`, newest first.
    pub fn log_refs<'a>(
        &'a self,
        tenant_id: &str,
        family: LogFamily<'_>,
        newest: u64,
    ) -> LogRefs<'a> {
        LogRefs(
            self.decision_rows(tenant_id, &family.prefix())
                .starting_after(family.position(newest)),
        )
    }
}
