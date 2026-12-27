//! How often an option and an agent succeeded, counted as the outcomes arrive
//! (MEDULLA-DECISION-ENGINE-R066.6).
//!
//! A reputation and the review rates of entity resolution are sums over every outcome a reader
//! may see. The sums are kept beside the log: one row for each subject and each circle of
//! readers, moved in the transaction that writes or removes the outcome, so a read costs the
//! subjects and not the log. The numbers are whole and follow from the log alone;
//! [`AgentLibraryStore::recount_outcomes`] builds them again from it.

use std::collections::BTreeMap;

use medulla_decision_run_types::decision::statistical::label::{
    label_use, LabelUse, DEFAULT_OUTCOME_FIDELITY,
};
use medulla_decision_run_types::decision::statistical::log::{
    DecisionLogEntry, RecordVisibility, StoredEvaluation,
};
use medulla_decision_types::decision::record::{DecisionOutcome, DecisionRecord};
use medulla_query_types::solve_scalar::digest_text;
use medulla_storage::{AgentLibraryOwner, DECISION_ARTIFACTS, DECISION_RECORDS};
use medulla_transaction::AdmittedOwnerWrite;
use redb::{ReadableTable, Table};

use super::agent_library::AgentLibraryStore;
use super::decision_jobs::{decode_artifact, encode_artifact, record_key};

/// One day, the step an outcome's age is counted in.
pub const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Days one subject keeps apart. Older ones stay in the total only: after 1,200 days and a
/// half-life of 30, an outcome weighs less than one part in 10^12.
const DAYS_KEPT: usize = 1_200;

type Rows<'txn> = Table<'txn, (&'static str, &'static str), &'static [u8]>;

/// What a count is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CountOf {
    /// An executed option.
    Option,
    /// The agent an executed option ran as.
    Agent,
    /// The options whose ids share their first two words, `er:embedding` for one.
    OptionClass,
}

/// The outcomes of one subject.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OutcomeCount {
    /// Independent outcomes.
    pub trials: u64,
    /// Those of them that are a success.
    pub successes: u64,
    /// The outcomes of each day, by the day's number since 1970: how many, and successes.
    pub days: BTreeMap<u64, (u64, u64)>,
}

impl OutcomeCount {
    fn add(&mut self, day: u64, trials: u64, successes: u64) {
        self.trials += trials;
        self.successes += successes;
        let of_day = self.days.entry(day).or_default();
        of_day.0 += trials;
        of_day.1 += successes;
        while self.days.len() > DAYS_KEPT {
            self.days.pop_first();
        }
    }

    fn take(&mut self, day: u64, trials: u64, successes: u64) {
        self.trials = self.trials.saturating_sub(trials);
        self.successes = self.successes.saturating_sub(successes);
        if let Some(of_day) = self.days.get_mut(&day) {
            of_day.0 = of_day.0.saturating_sub(trials);
            of_day.1 = of_day.1.saturating_sub(successes);
            if of_day.0 == 0 {
                self.days.remove(&day);
            }
        }
    }

    /// Both counts together: what a reader of both circles sees.
    fn join(&mut self, other: Self) {
        self.trials += other.trials;
        self.successes += other.successes;
        for (day, (trials, successes)) in other.days {
            let of_day = self.days.entry(day).or_default();
            of_day.0 += trials;
            of_day.1 += successes;
        }
    }
}

/// The stored form: the subject's name stands in the row, its key holds a digest.
#[derive(serde::Serialize, serde::Deserialize)]
struct CountRow {
    subject: String,
    count: OutcomeCount,
}

/// The rows of one kind, for one circle of readers: everybody of the tenant, or one principal.
fn prefix(kind: CountOf, principal: Option<&str>) -> String {
    let kind = match kind {
        CountOf::Option => "option",
        CountOf::Agent => "agent",
        CountOf::OptionClass => "option-class",
    };
    let circle = principal.map_or_else(
        || "tenant".to_string(),
        |principal| digest_text("medulla/decision-log-count-reader", &principal),
    );
    format!("log-count:{kind}:{circle}:")
}

fn row_key(kind: CountOf, principal: Option<&str>, subject: &str) -> String {
    prefix(kind, principal) + &digest_text("medulla/decision-log-count", &subject)
}

/// One outcome that counts.
struct Counted {
    principal: Option<String>,
    option: String,
    agent: String,
    day: u64,
    success: bool,
}

impl Counted {
    /// The rows it moves: their keys and their subjects.
    fn rows(&self) -> Vec<(String, String)> {
        let class = {
            let mut words = self.option.splitn(3, ':');
            match (words.next(), words.next(), words.next()) {
                (Some(first), Some(second), Some(_)) => Some(format!("{first}:{second}")),
                _ => None,
            }
        };
        let principal = self.principal.as_deref();
        [
            Some((CountOf::Option, self.option.clone())),
            Some((CountOf::Agent, self.agent.clone())),
            class.map(|class| (CountOf::OptionClass, class)),
        ]
        .into_iter()
        .flatten()
        .map(|(kind, subject)| (row_key(kind, principal, &subject), subject))
        .collect()
    }
}

/// What the outcome stored under `key` counts for; nothing for any other row, for an outcome
/// that is no label, and for one whose decision can not be read.
fn counted(
    owner: &AdmittedOwnerWrite<'_, AgentLibraryOwner>,
    table: &impl ReadableTable<(&'static str, &'static str), &'static [u8]>,
    tenant_id: &str,
    key: &str,
) -> Result<Option<Counted>, String> {
    if !key.starts_with("evaluation:") {
        return Ok(None);
    }
    let stored = |key: &str| -> Result<Option<Vec<u8>>, String> {
        Ok(table
            .get((tenant_id, key))
            .map_err(|error| error.to_string())?
            .map(|row| row.value().to_vec()))
    };
    let Some(bytes) = stored(key)? else {
        return Ok(None);
    };
    let Ok(outcome) = decode_artifact::<StoredEvaluation>(&bytes, "decision outcome evaluation")
    else {
        return Ok(None);
    };
    let record_id = &outcome.evaluation.record_id;
    let (principal, option, decider) = if let Some(bytes) = stored(&record_key(record_id))? {
        let Ok(entry) = decode_artifact::<DecisionLogEntry>(&bytes, "decision log entry") else {
            return Ok(None);
        };
        // Synthetic forecasts and outcomes cannot establish real-world reliability.
        let executed = entry.record.outcome.executed_option();
        let Some(option) = executed.filter(|_| !entry.record.synthetic_evidence) else {
            return Ok(None);
        };
        let principal = match &entry.visibility {
            RecordVisibility::Tenant => None,
            RecordVisibility::Principal { principal } => Some(principal.clone()),
        };
        let decider = entry.record.caller_principal.clone();
        (principal, option.to_string(), decider)
    } else {
        // An outcome of an assembly: its decision is a library record, which the tenant reads.
        let records = owner.open_table(DECISION_RECORDS)?;
        let body = records
            .get((tenant_id, record_id.as_str()))
            .map_err(|error| error.to_string())?
            .map(|row| row.value().to_vec());
        let record: Option<DecisionRecord> =
            body.and_then(|body| super::previous_decision_form::decode_decision_body(&body).ok());
        let Some(record) = record else {
            return Ok(None);
        };
        let DecisionOutcome::Solved { graph_digest, .. } = &record.outcome else {
            return Ok(None);
        };
        let option = format!("slate:{graph_digest}");
        (None, option, record.caller_principal)
    };
    let LabelUse::Label(success) = label_use(&outcome, &decider, DEFAULT_OUTCOME_FIDELITY) else {
        return Ok(None);
    };
    Ok(Some(Counted {
        principal,
        option,
        agent: outcome.evaluation.selected_agent,
        day: outcome.recorded_at_ms / DAY_MS,
        success,
    }))
}

/// Count the outcomes stored under `keys` in or out. Out while their rows still stand.
pub(crate) fn move_counts<'k>(
    owner: &AdmittedOwnerWrite<'_, AgentLibraryOwner>,
    table: &mut Rows<'_>,
    tenant_id: &str,
    keys: impl Iterator<Item = &'k str>,
    into: bool,
) -> Result<(), String> {
    for key in keys {
        let Some(outcome) = counted(owner, table, tenant_id, key)? else {
            continue;
        };
        let successes = u64::from(outcome.success);
        for (row, subject) in outcome.rows() {
            let held = table
                .get((tenant_id, row.as_str()))
                .map_err(|error| error.to_string())?
                .map(|bytes| decode_artifact::<CountRow>(bytes.value(), "outcome count"))
                .transpose()?;
            let mut held = held.unwrap_or(CountRow {
                subject,
                count: OutcomeCount::default(),
            });
            if into {
                held.count.add(outcome.day, 1, successes);
            } else {
                held.count.take(outcome.day, 1, successes);
            }
            store(table, tenant_id, &row, &held)?;
        }
    }
    Ok(())
}

fn store(table: &mut Rows<'_>, tenant_id: &str, key: &str, row: &CountRow) -> Result<(), String> {
    if row.count.trials == 0 {
        table.remove((tenant_id, key))
    } else {
        table.insert((tenant_id, key), encode_artifact(row)?.as_slice())
    }
    .map_err(|error| error.to_string())?;
    Ok(())
}

impl AgentLibraryStore {
    /// The outcomes of every subject of `kind` that `principal` may see: those of the tenant
    /// and those of its own decisions.
    pub fn outcome_counts(
        &self,
        tenant_id: &str,
        principal: &str,
        kind: CountOf,
    ) -> Result<BTreeMap<String, OutcomeCount>, String> {
        let mut out: BTreeMap<String, OutcomeCount> = BTreeMap::new();
        for circle in [None, Some(principal)] {
            for row in self.decision_rows(tenant_id, &prefix(kind, circle)) {
                let row: CountRow = decode_artifact(&row?.1, "outcome count")?;
                out.entry(row.subject).or_default().join(row.count);
            }
        }
        Ok(out)
    }

    /// Build every count of `tenant_id` again from the log, in one transaction, and say how
    /// many rows differed.
    pub fn recount_outcomes(&self, tenant_id: &str) -> Result<u64, String> {
        let mut corrected = 0;
        self.maintain_control_rows(tenant_id, "decision_artifacts", |owner| {
            corrected = 0;
            let mut table: Rows<'_> = owner.open_table(DECISION_ARTIFACTS)?;
            let mut fresh: BTreeMap<String, CountRow> = BTreeMap::new();
            for key in keys_under(&table, tenant_id, "evaluation:") {
                let Some(outcome) = counted(owner, &table, tenant_id, &key?)? else {
                    continue;
                };
                for (row, subject) in outcome.rows() {
                    let held = fresh.entry(row).or_insert_with(|| CountRow {
                        subject,
                        count: OutcomeCount::default(),
                    });
                    held.count.add(outcome.day, 1, u64::from(outcome.success));
                }
            }
            let stale: Vec<String> = keys_under(&table, tenant_id, "log-count:")
                .filter(|key| !matches!(key, Ok(key) if fresh.contains_key(key)))
                .collect::<Result<_, _>>()?;
            for key in &stale {
                table
                    .remove((tenant_id, key.as_str()))
                    .map_err(|error| error.to_string())?;
                corrected += 1;
            }
            for (key, row) in &fresh {
                let bytes = encode_artifact(row)?;
                let same = table
                    .get((tenant_id, key.as_str()))
                    .map_err(|error| error.to_string())?
                    .is_some_and(|held| held.value() == bytes.as_slice());
                if !same {
                    store(&mut table, tenant_id, key, row)?;
                    corrected += 1;
                }
            }
            Ok(())
        })?;
        Ok(corrected)
    }
}

/// The keys of `tenant_id` that start with `prefix`, read as they are walked.
fn keys_under<'t>(
    table: &'t Rows<'_>,
    tenant_id: &'t str,
    prefix: &'t str,
) -> impl Iterator<Item = Result<String, String>> + 't {
    let rows = table.range((tenant_id, prefix)..);
    let (rows, broken) = match rows {
        Ok(rows) => (Some(rows), None),
        Err(error) => (None, Some(Err(error.to_string()))),
    };
    broken.into_iter().chain(
        rows.into_iter()
            .flatten()
            .map(|row| {
                let (key, _) = row.map_err(|error| error.to_string())?;
                let (tenant, key) = key.value();
                Ok((tenant.to_string(), key.to_string()))
            })
            .take_while(move |row| {
                !matches!(row, Ok((tenant, key)) if tenant != tenant_id || !key.starts_with(prefix))
            })
            .map(|row| row.map(|(_, key)| key)),
    )
}
