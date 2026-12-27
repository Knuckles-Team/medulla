//! EH-525 (ANALYTICS-HARVEST AH-05): the learned reputation view — a read-only
//! `reputation` relation over the caller's VISIBLE decision log, and the learned
//! reliability the UQL `SOURCE RELIABILITY` stage reads from it.
//!
//! Rows, one per subject:
//! * `option` — an executed option (a candidate, a source, an assembly slate), and
//!   `agent` — the agent an executed option ran as: the success probability learned from
//!   the independent evaluations of its runs, pooled empirical-Bayes across its kind's
//!   population and discounted by age in whole days (half-life [`HALF_LIFE_MS`]), measured at
//!   the day of the newest outcome the reader can see so every reader of one log state agrees.
//!   They come from the counts kept beside the log (MEDULLA-DECISION-ENGINE-R066.6);
//! * `forecaster` — a fitted decision head: its proper scores (Brier with the Murphy
//!   decomposition, log loss, ECE) over the executions it forecast, each forecast
//!   re-read from the record's own inputs.
//!
//! What counts is the outcome aggregate's ONE label rule
//! ([`medulla_decision_run_types::decision::statistical::label::label_use`]): an observation (not a claim), at
//! or above the fidelity floor, by an evaluator that is neither the selected agent, its
//! lease holder nor the decider — so a self-report never moves a reputation.
//! Visibility is the log's (EH-066, EH-395 ruling): only records the caller may
//! `DecisionLog.get` contribute, so a named evaluator's grant — evaluation only, never
//! read — widens nothing here, and an outcome the caller cannot see never appears in a
//! count. Below the policy's `min_support` a row reports no counts and no estimate
//! (k-anonymity, as the aggregate does): its status is `insufficient_history`.

use super::stat_view_lo::Col;
use medulla_agent_types::agent_component::AgentComponentKind;
use medulla_decision_policy_types::decision::reputation::SourceReliability;
use medulla_decision_run_types::decision::statistical::label::{label_use, LabelUse};
use medulla_decision_run_types::{
    decision::statistical::log::DecisionLogEntry, decision::statistical::log::StoredEvaluation,
};
use medulla_decision_statistical_types::decision::QuantScaleTag;
use medulla_decision_statistical_types::decision::TraceFidelityLevel;
use medulla_decision_stats::decision::features::FeatureMatrix;
use medulla_decision_stats::{
    decision::track_record::executed_forecast, decision::track_record::Forecasts,
    decision::track_record::TrackRecord,
};
use medulla_decision_types::decision::statistical::head::DecisionHeadBody;
use medulla_numeric::calibration::ProperScores;
use medulla_numeric::detkernel::Level;
use medulla_numeric_risk::{
    learn_reputation, ConcentrationBounds, Estimate, Observation, Reputation, ReputationRules,
    SampleGate, SubjectReputation,
};
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::decision_log_counts::{CountOf, OutcomeCount, DAY_MS};
use medulla_tables::schema::ColumnType;
use serde_json::Value;
use std::collections::BTreeMap;
use {
    medulla_decision_statistical_types::decision::statistical::errors::StatisticalErrorCode,
    medulla_decision_types::decision::statistical::FeatureMatrixRef,
};
use {
    medulla_h_decide_base::decide::stat_log::executed_option,
    medulla_h_decide_base::decide::stat_log::joined,
    medulla_h_decide_base::decide::stat_log_reader::LogReader,
};
use {
    medulla_h_decide_base::decide::stat_support::default_statistical_policy,
    medulla_h_decide_base::decide::stat_support::materialize_matrix,
    medulla_h_decide_base::decide::stat_support::pinned_body,
};

/// Outcomes lose half their weight every 30 days.
pub(super) const HALF_LIFE_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// The labelled evidence of the visible log.
struct Evidence {
    options: BTreeMap<String, OutcomeCount>,
    agents: BTreeMap<String, OutcomeCount>,
}

impl Evidence {
    fn of(store: &AgentLibraryStore, reader: &LogReader) -> Result<Self, String> {
        let counts = |kind| store.outcome_counts(&reader.tenant_id, &reader.principal, kind);
        Ok(Self {
            options: counts(CountOf::Option)?,
            agents: counts(CountOf::Agent)?,
        })
    }

    /// The one instant every reader of this log evaluates it at: the day of the newest outcome
    /// the reader can see. Outcomes are discounted by their age at that instant, not at
    /// the clock of the read, so every reader of one log state (the relation, UQL,
    /// `EpistemicStatus`, `RankByProvenance`) gets the same value, and a replay of the
    /// log gets it again (MEDULLA-DECISION-ENGINE-R118.1.2.1).
    fn evaluated_at_ms(&self) -> u64 {
        self.options
            .values()
            .chain(self.agents.values())
            .filter_map(|count| count.days.last_key_value())
            .map(|(day, _)| day * DAY_MS)
            .max()
            .unwrap_or(0)
    }
}

/// One `reputation` row.
pub struct ReputationRow {
    kind: &'static str,
    subject: String,
    /// `None` below the gate (k-anonymised).
    counts: Option<(u64, u64)>,
    estimate: Option<Estimate>,
    scores: Option<ProperScores>,
    n_min: u64,
}

fn number(value: Option<f64>) -> Value {
    value.map_or(Value::Null, Value::from)
}

fn count(value: Option<u64>) -> Value {
    value.map_or(Value::Null, |n| {
        Value::from(i64::try_from(n).unwrap_or(i64::MAX))
    })
}

pub const COLUMNS: &[Col<ReputationRow>] = &[
    ("subject_kind", ColumnType::Text, |r| Value::from(r.kind)),
    ("subject", ColumnType::Text, |r| {
        Value::from(r.subject.clone())
    }),
    ("status", ColumnType::Text, |r| {
        let known = r.estimate.is_some() || r.scores.is_some();
        Value::from(if known {
            "estimated"
        } else {
            "insufficient_history"
        })
    }),
    ("trials", ColumnType::BigInt, |r| {
        count(r.counts.map(|c| c.0))
    }),
    ("successes", ColumnType::BigInt, |r| {
        count(r.counts.map(|c| c.1))
    }),
    ("mean", ColumnType::Double, |r| {
        number(r.estimate.map(|e| e.mean))
    }),
    ("lower", ColumnType::Double, |r| {
        number(r.estimate.map(|e| e.lower))
    }),
    ("upper", ColumnType::Double, |r| {
        number(r.estimate.map(|e| e.upper))
    }),
    ("prior_mean", ColumnType::Double, |r| {
        number(r.estimate.map(|e| e.prior_mean))
    }),
    ("prior_strength", ColumnType::Double, |r| {
        number(r.estimate.map(|e| e.prior_strength))
    }),
    ("brier", ColumnType::Double, |r| {
        number(r.scores.map(|s| s.brier))
    }),
    ("log_loss", ColumnType::Double, |r| {
        number(r.scores.map(|s| s.log_loss))
    }),
    ("reliability", ColumnType::Double, |r| {
        number(r.scores.map(|s| s.reliability))
    }),
    ("resolution", ColumnType::Double, |r| {
        number(r.scores.map(|s| s.resolution))
    }),
    ("uncertainty", ColumnType::Double, |r| {
        number(r.scores.map(|s| s.uncertainty))
    }),
    ("ece", ColumnType::Double, |r| {
        number(r.scores.map(|s| s.expected_calibration_error))
    }),
    ("n_min", ColumnType::BigInt, |r| count(Some(r.n_min))),
];

/// The first independent label of `evaluations` (a record decided by `decider`).
fn first_label(
    evaluations: &[StoredEvaluation],
    decider: &str,
    floor: TraceFidelityLevel,
) -> Option<bool> {
    evaluations
        .iter()
        .find_map(|stored| match label_use(stored, decider, floor) {
            LabelUse::Label(success) => Some(success),
            LabelUse::Censored | LabelUse::Refused => None,
        })
}

/// Fitted heads by pin, read once; `None` for a head that no longer resolves.
type Heads = BTreeMap<(String, String), Option<(DecisionHeadBody, String)>>;

fn head_of<'h>(
    store: &AgentLibraryStore,
    reader: &LogReader,
    heads: &'h mut Heads,
    entry: &DecisionLogEntry,
) -> Option<&'h (DecisionHeadBody, String)> {
    let pin = entry.record.inputs.head.as_ref()?;
    let key = (pin.component_id.clone(), pin.definition_digest.clone());
    heads
        .entry(key)
        .or_insert_with(|| {
            pinned_body::<DecisionHeadBody>(
                store,
                &reader.tenant_id,
                pin,
                AgentComponentKind::DecisionHead,
                StatisticalErrorCode::HeadInvalid,
            )
            .ok()
        })
        .as_ref()
}

/// The inline feature matrix a record was decided on (compacted records have none).
fn matrix_of(entry: &DecisionLogEntry) -> Option<FeatureMatrix> {
    let FeatureMatrixRef::Inline {
        candidate_ids,
        feature_names,
        scale: QuantScaleTag::Q32,
        values,
    } = &entry.record.inputs.feature_matrix
    else {
        return None;
    };
    Some(materialize_matrix(
        candidate_ids.as_slice(),
        feature_names.as_slice(),
        values.as_slice(),
    ))
}

/// The record's forecast of its own executed option, when its head gives one.
fn forecast_of(
    store: &AgentLibraryStore,
    reader: &LogReader,
    heads: &mut Heads,
    entry: &DecisionLogEntry,
) -> Option<(String, f64)> {
    let executed = executed_option(&entry.record.outcome)?;
    let matrix = matrix_of(entry)?;
    let (head, digest) = head_of(store, reader, heads, entry)?;
    let probability = executed_forecast(head, &matrix, executed).ok()??;
    Some((digest.clone(), probability))
}

/// The forecasts of the visible log: a walk over it that keeps two numbers of a record.
fn forecasts(store: &AgentLibraryStore, reader: &LogReader) -> Result<Forecasts, String> {
    let floor = default_statistical_policy().min_outcome_fidelity;
    let mut out = Forecasts::default();
    let mut heads = Heads::new();
    for row in joined(store, reader, None, None) {
        let (entry, evaluations) = row?;
        // Synthetic forecasts and outcomes cannot establish real-world reliability.
        if entry.record.synthetic_evidence || entry.record.inputs.head.is_none() {
            continue;
        }
        let decider = entry.record.caller_principal.as_str();
        let Some(success) = first_label(&evaluations, decider, floor) else {
            continue;
        };
        if let Some((head, probability)) = forecast_of(store, reader, &mut heads, &entry) {
            out.add(&head, probability, success);
        }
    }
    Ok(out)
}

/// The pooling rules; the sample gate is the `reputation.min_support` knob
/// (MEDULLA-DECISION-ENGINE-R118.1.2.1).
fn rules(now_ms: u64) -> Result<ReputationRules, String> {
    let min_support = medulla_server_api_knob_config::knob_config::knobs().reputation_min_support;
    let render = |e: medulla_numeric::detkernel::StatError| e.to_string();
    Ok(ReputationRules {
        half_life_ms: Some(HALF_LIFE_MS),
        now_ms,
        gate: SampleGate::new(min_support.max(1)).map_err(render)?,
        delta: Level::new(1, 20).map_err(render)?,
        bounds: ConcentrationBounds::new(1.0, 1_000.0).map_err(render)?,
    })
}

fn learned(
    counts: &BTreeMap<String, OutcomeCount>,
    rules: &ReputationRules,
) -> Result<Vec<SubjectReputation>, String> {
    let mut observations: Vec<Observation> = Vec::new();
    for (subject, count) in counts {
        let (mut trials, mut successes) = (count.trials, count.successes);
        for (day, of_day) in &count.days {
            trials = trials.saturating_sub(of_day.0);
            successes = successes.saturating_sub(of_day.1);
            observations.push(Observation {
                subject,
                at_ms: day * DAY_MS,
                trials: of_day.0,
                successes: of_day.1,
            });
        }
        // The days that are no longer kept apart weigh nothing and still count.
        if trials > 0 {
            observations.push(Observation {
                subject,
                at_ms: 0,
                trials,
                successes,
            });
        }
    }
    learn_reputation(&observations, rules).map_err(|e| e.to_string())
}

fn subject_row(kind: &'static str, row: SubjectReputation) -> ReputationRow {
    let (counts, estimate, n_min) = match row.reputation {
        Reputation::Estimated(estimate) => (Some((row.trials, row.successes)), Some(estimate), 0),
        Reputation::InsufficientHistory { n_min } => (None, None, n_min),
    };
    ReputationRow {
        kind,
        subject: row.subject,
        counts,
        estimate,
        scores: None,
        n_min,
    }
}

fn forecaster_row(record: TrackRecord, n_min: u64) -> ReputationRow {
    let gated = record.scores.is_none();
    ReputationRow {
        kind: "forecaster",
        subject: record.forecaster,
        counts: record.scores.map(|_| (record.n, record.successes)),
        estimate: None,
        scores: record.scores,
        n_min: if gated { n_min } else { 0 },
    }
}

/// Every `reputation` row the reader may see, options then agents then forecasters.
pub fn rows(store: &AgentLibraryStore, reader: &LogReader) -> Result<Vec<ReputationRow>, String> {
    let evidence = Evidence::of(store, reader)?;
    let rules = rules(evidence.evaluated_at_ms())?;
    let mut out: Vec<ReputationRow> = Vec::new();
    for (kind, outcomes) in [("option", &evidence.options), ("agent", &evidence.agents)] {
        out.extend(
            learned(outcomes, &rules)?
                .into_iter()
                .map(|row| subject_row(kind, row)),
        );
    }
    let records = forecasts(store, reader)?
        .track_records(rules.gate)
        .map_err(|e| e.to_string())?;
    let n_min = rules.gate.n_min();
    out.extend(
        records
            .into_iter()
            .map(|record| forecaster_row(record, n_min)),
    );
    Ok(out)
}

/// `subject`'s learned reliability (an option first, then an agent): the log's materialized
/// estimate, the same one the `reputation` relation reports, never anchored at a caller's or
/// the graph's prior (MEDULLA-DECISION-ENGINE-R118.1.2.1). A visible subject below the
/// `reputation.min_support` knob is `InsufficientHistory`, never `Absent`; `Absent`
/// means the visible log holds no outcome of it at all.
pub fn learned_reliability(
    store: &AgentLibraryStore,
    reader: &LogReader,
    subject: &str,
) -> Result<SourceReliability, String> {
    let evidence = Evidence::of(store, reader)?;
    let rules = rules(evidence.evaluated_at_ms())?;
    let mut sparse: Option<SourceReliability> = None;
    for outcomes in [&evidence.options, &evidence.agents] {
        let Some(row) = learned(outcomes, &rules)?
            .into_iter()
            .find(|row| row.subject == subject)
        else {
            continue;
        };
        match row.reputation {
            Reputation::Estimated(estimate) => {
                return Ok(SourceReliability::Estimated {
                    mean: estimate.mean,
                    lower: estimate.lower,
                    upper: estimate.upper,
                    trials: row.trials,
                });
            }
            Reputation::InsufficientHistory { n_min } => {
                sparse.get_or_insert(SourceReliability::InsufficientHistory {
                    trials: row.trials,
                    min_support: n_min,
                });
            }
        }
    }
    Ok(sparse.unwrap_or(SourceReliability::Absent))
}
