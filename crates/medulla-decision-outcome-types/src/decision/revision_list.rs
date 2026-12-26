//! The tenant's revision challengers as a paged read
//! (MEDULLA-DECISION-ENGINE-R817): one stored row per revision of a promotable
//! subject, carrying its stage, digest and evaluation receipt.

use serde::{Deserialize, Serialize};

use super::promotion::{RevisionEvent, RevisionStage};
use medulla_decision_policy_types::decision::held_out::{ReceiptKind, ReviewApproval};
use medulla_method_contract::transition_refused::TransitionRefused;

/// The schema version of [`RevisionProposalPage`]; 2 widened each row with its evidence
/// (MEDULLA-DECISION-ENGINE-R817.1).
pub const REVISION_PROPOSAL_PAGE_SCHEMA_VERSION: u16 = 2;

/// The store key prefix of the measurement keys of a revision; a key is
/// `revision-keys:<revision_id>` (MEDULLA-DECISION-ENGINE-R817.1).
pub const REVISION_KEYS_PREFIX: &str = "revision-keys:";

/// Most run ids (and trace digests) one row names.
pub const MAX_EVIDENCE_RUNS: usize = 200;

/// The store key prefix of revision rows; a key is
/// `revision:<created_ms, 20 digits>:<id>`, so key order is creation order.
pub const REVISION_KEY_PREFIX: &str = "revision:";

/// The author of a revision the engine drafts itself, with no principal behind
/// it (MEDULLA-DECISION-ENGINE-R805.15).
pub const ENGINE_AUTHOR: &str = "engine";

/// The store key prefix of review receipts; a key is `review:<revision_id>:<digest>`
/// (MEDULLA-DECISION-ENGINE-R805.15).
pub const REVIEW_KEY_PREFIX: &str = "review:";

/// One stored revision of a subject.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RevisionRow {
    pub id: String,
    /// The subject kind segment of the champion pointer key.
    pub subject_kind: String,
    /// The subject reference (the rest of the pointer key).
    pub subject_ref: String,
    pub stage: RevisionStage,
    pub digest: String,
    pub evaluation_receipt_id: Option<String>,
    pub created_ms: u64,
    /// The principal that created the row, or [`ENGINE_AUTHOR`] for a revision
    /// the engine drafted. A reviewer who is the author is refused
    /// (MEDULLA-DECISION-ENGINE-R805.15). A row stored before the field existed
    /// reads as the empty string, which no principal equals.
    #[serde(default)]
    pub author: String,
}

/// The keys under which a revision's runs were measured, stored beside its row
/// (MEDULLA-DECISION-ENGINE-R817.1). A revision with none has no run evidence.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RevisionKeys {
    /// The revision number of the subject, 0 or more.
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub technique: Option<String>,
    #[serde(default)]
    pub arm: Option<String>,
    #[serde(default)]
    pub config_digest: Option<String>,
    /// How many runs the measurement expected.
    #[serde(default)]
    pub expected_runs: u32,
}

impl RevisionKeys {
    /// The store key of the keys of revision `id`.
    pub fn key_of(id: &str) -> String {
        format!("{REVISION_KEYS_PREFIX}{id}")
    }

    /// Whether any key names a measurement; a revision with none matches no run.
    pub fn names_a_measurement(&self) -> bool {
        self.technique.is_some() || self.arm.is_some() || self.config_digest.is_some()
    }

    /// Whether a run measured under (`technique`, `arm`, `config_digest`) belongs to these keys.
    pub fn matches(&self, technique: &str, arm: &str, config_digest: &str) -> bool {
        let same = |wanted: &Option<String>, actual: &str| {
            wanted.as_deref().is_none_or(|wanted| wanted == actual)
        };
        self.names_a_measurement()
            && same(&self.technique, technique)
            && same(&self.arm, arm)
            && same(&self.config_digest, config_digest)
    }
}

/// Where a revision stands in its measurement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ProgressState {
    /// No run is recorded yet.
    AwaitingRuns,
    /// Runs are recorded and no evaluation receipt exists.
    Measuring,
    /// The row carries an evaluation receipt id.
    Evaluated,
}

/// How many runs were expected, recorded and are missing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RunCoverage {
    pub expected_runs: u32,
    pub recorded_runs: u32,
    pub missing_runs: u32,
}

/// The earliest start and latest end of the recorded runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct MetricWindow {
    pub start_ms: u64,
    pub end_ms: u64,
}

/// One run trace the caller may read that belongs to a revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunEvidence {
    pub run_id: String,
    /// 64 lowercase hex characters.
    pub trace_digest: String,
    pub started_ms: Option<u64>,
    pub ended_ms: Option<u64>,
}

/// The run evidence of one row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevisionEvidence {
    pub source_run_ids: Vec<String>,
    pub trace_digests: Vec<String>,
    pub progress_state: ProgressState,
    pub coverage: RunCoverage,
    pub metric_window: Option<MetricWindow>,
}

/// Derive the evidence of a row from the readable runs that match its keys. Runs are ordered
/// by id; at most [`MAX_EVIDENCE_RUNS`] are named, every one is counted as recorded.
pub fn evidence_of(
    keys: &RevisionKeys,
    evaluated: bool,
    mut runs: Vec<RunEvidence>,
) -> RevisionEvidence {
    runs.sort_by(|a, b| a.run_id.cmp(&b.run_id));
    let recorded = u32::try_from(runs.len()).unwrap_or(u32::MAX);
    let metric_window = {
        let start = runs
            .iter()
            .filter_map(|run| run.started_ms.or(run.ended_ms))
            .min();
        let end = runs
            .iter()
            .filter_map(|run| run.ended_ms.or(run.started_ms))
            .max();
        start
            .zip(end)
            .map(|(start_ms, end_ms)| MetricWindow { start_ms, end_ms })
    };
    runs.truncate(MAX_EVIDENCE_RUNS);
    let progress_state = if recorded == 0 {
        ProgressState::AwaitingRuns
    } else if evaluated {
        ProgressState::Evaluated
    } else {
        ProgressState::Measuring
    };
    RevisionEvidence {
        source_run_ids: runs.iter().map(|run| run.run_id.clone()).collect(),
        trace_digests: runs.iter().map(|run| run.trace_digest.clone()).collect(),
        progress_state,
        coverage: RunCoverage {
            expected_runs: keys.expected_runs,
            recorded_runs: recorded,
            missing_runs: keys.expected_runs.saturating_sub(recorded),
        },
        metric_window,
    }
}

/// What an operator decided about an `evaluated` revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ReviewDecisionKind {
    Approve,
    Veto,
}

/// The receipt stored beside a reviewed revision, keyed
/// `review:<revision_id>:<digest>` (MEDULLA-DECISION-ENGINE-R805.15). The
/// reason text is not stored, only its SHA-256.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RevisionReviewRecord {
    pub receipt_kind: ReceiptKind,
    pub review: ReviewApproval,
    pub decision: ReviewDecisionKind,
    pub reason_digest: String,
    pub decided_ms: u64,
}

/// The answer to a `DecisionLog` review: the revision, the stage it now holds
/// and the key of the stored receipt (MEDULLA-DECISION-ENGINE-R805.15).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RevisionReviewReceipt {
    pub revision_id: String,
    pub stage: RevisionStage,
    pub receipt_ref: String,
}

impl RevisionRow {
    /// The only writer of `stage`: delegates to [`RevisionStage::apply`] and
    /// leaves the row untouched when the pair is refused.
    pub fn transition(&mut self, event: RevisionEvent) -> Result<(), TransitionRefused> {
        self.stage = self.stage.apply(event)?;
        Ok(())
    }

    /// The row's store key.
    pub fn key(&self) -> String {
        format!("{REVISION_KEY_PREFIX}{:020}:{}", self.created_ms, self.id)
    }

    /// The subject kind and reference of a `champion:<kind>:<ref>` pointer key.
    pub fn subject_of(pointer_key: &str) -> Option<(String, String)> {
        let rest = pointer_key.strip_prefix("champion:")?;
        let (kind, subject) = rest.split_once(':')?;
        Some((kind.to_string(), subject.to_string()))
    }
}

/// `Method::RevisionProposalList`: the request carries no tenant; the tenant
/// is the verified request's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RevisionProposalListRequest {
    /// The `next_cursor` of the previous page.
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// One page of revision rows in creation order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RevisionProposalPage {
    pub schema_version: u16,
    pub rows: Vec<RevisionProposalRow>,
    pub next_cursor: Option<String>,
}

/// One listed revision: the stored row, its measurement keys and the run evidence read for
/// the caller (MEDULLA-DECISION-ENGINE-R817.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RevisionProposalRow {
    pub id: String,
    pub subject_kind: String,
    pub subject_ref: String,
    pub stage: RevisionStage,
    pub digest: String,
    pub evaluation_receipt_id: Option<String>,
    pub created_ms: u64,
    pub author: String,
    pub revision: u64,
    pub technique: Option<String>,
    pub arm: Option<String>,
    pub config_digest: Option<String>,
    pub source_run_ids: Vec<String>,
    pub trace_digests: Vec<String>,
    pub progress_state: ProgressState,
    pub coverage: RunCoverage,
    pub metric_window: Option<MetricWindow>,
    /// The version of the evidence rules, 1 or more.
    pub schema_revision: u32,
}

/// The version of the rules that derive [`RevisionProposalRow`] evidence.
pub const REVISION_EVIDENCE_SCHEMA_REVISION: u32 = 1;

impl RevisionProposalRow {
    /// The listed form of `row` with its keys and evidence.
    pub fn of(row: RevisionRow, keys: RevisionKeys, evidence: RevisionEvidence) -> Self {
        Self {
            id: row.id,
            subject_kind: row.subject_kind,
            subject_ref: row.subject_ref,
            stage: row.stage,
            digest: row.digest,
            evaluation_receipt_id: row.evaluation_receipt_id,
            created_ms: row.created_ms,
            author: row.author,
            revision: keys.revision,
            technique: keys.technique,
            arm: keys.arm,
            config_digest: keys.config_digest,
            source_run_ids: evidence.source_run_ids,
            trace_digests: evidence.trace_digests,
            progress_state: evidence.progress_state,
            coverage: evidence.coverage,
            metric_window: evidence.metric_window,
            schema_revision: REVISION_EVIDENCE_SCHEMA_REVISION,
        }
    }
}

/// The cursor of `row`: its `<created_ms>:<id>` key tail.
pub fn cursor_of(row: &RevisionRow) -> String {
    format!("{:020}:{}", row.created_ms, row.id)
}

/// The store key a cursor resumes after, or `None` for a malformed cursor.
pub fn key_after_cursor(cursor: &str) -> Option<String> {
    let (ms, id) = cursor.split_once(':')?;
    let valid = ms.len() == 20 && ms.bytes().all(|b| b.is_ascii_digit()) && !id.is_empty();
    valid.then(|| format!("{REVISION_KEY_PREFIX}{cursor}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, created_ms: u64) -> RevisionRow {
        RevisionRow {
            id: id.into(),
            subject_kind: "program".into(),
            subject_ref: "p1".into(),
            stage: RevisionStage::Draft,
            digest: "sha256:aa".into(),
            evaluation_receipt_id: None,
            created_ms,
            author: "principal:a".into(),
        }
    }

    #[test]
    fn cursor_resumes_after_the_row_it_names() {
        let first = row("a", 5);
        let key = key_after_cursor(&cursor_of(&first)).expect("valid cursor");
        assert_eq!(key, first.key());
    }

    #[test]
    fn malformed_cursors_are_rejected() {
        for bad in [
            "",
            "x",
            "12:a",
            "0000000000000000000x:a",
            "00000000000000000005:",
        ] {
            assert_eq!(key_after_cursor(bad), None, "{bad}");
        }
    }

    #[test]
    fn subject_is_read_from_the_pointer_key() {
        assert_eq!(
            RevisionRow::subject_of("champion:definition:agent:x:y"),
            Some(("definition".into(), "agent:x:y".into()))
        );
        assert_eq!(RevisionRow::subject_of("pointer:z"), None);
    }

    // spec: MEDULLA-DECISION-ENGINE-R817.1
    #[test]
    fn evidence_counts_recorded_runs_names_at_most_the_cap_and_sets_the_progress_state() {
        let keys = RevisionKeys {
            revision: 3,
            technique: Some("rerank".into()),
            arm: Some("a".into()),
            config_digest: None,
            expected_runs: 5,
        };
        let run = |id: &str, start, end| RunEvidence {
            run_id: id.into(),
            trace_digest: "ab".repeat(32),
            started_ms: Some(start),
            ended_ms: Some(end),
        };
        let none = evidence_of(&keys, false, Vec::new());
        assert_eq!(none.progress_state, ProgressState::AwaitingRuns);
        assert_eq!(none.metric_window, None);
        assert_eq!(none.coverage.missing_runs, 5);

        let some = evidence_of(&keys, false, vec![run("r2", 20, 30), run("r1", 10, 15)]);
        assert_eq!(some.source_run_ids, ["r1", "r2"]);
        assert_eq!(some.trace_digests.len(), 2);
        assert_eq!(some.progress_state, ProgressState::Measuring);
        assert_eq!(
            some.metric_window,
            Some(MetricWindow {
                start_ms: 10,
                end_ms: 30
            })
        );
        assert_eq!(
            some.coverage,
            RunCoverage {
                expected_runs: 5,
                recorded_runs: 2,
                missing_runs: 3
            }
        );
        let evaluated = evidence_of(&keys, true, vec![run("r1", 1, 2)]);
        assert_eq!(evaluated.progress_state, ProgressState::Evaluated);

        let many: Vec<RunEvidence> = (0..MAX_EVIDENCE_RUNS + 5)
            .map(|n| run(&format!("run-{n:04}"), 1, 2))
            .collect();
        let capped = evidence_of(&keys, false, many);
        assert_eq!(capped.source_run_ids.len(), MAX_EVIDENCE_RUNS);
        assert_eq!(capped.trace_digests.len(), MAX_EVIDENCE_RUNS);
        assert_eq!(
            capped.coverage.recorded_runs as usize,
            MAX_EVIDENCE_RUNS + 5
        );
        assert_eq!(capped.coverage.missing_runs, 0);
    }

    // spec: MEDULLA-DECISION-ENGINE-R817.1
    #[test]
    fn keys_match_a_run_by_the_keys_they_name_and_a_row_without_keys_matches_none() {
        let keys = RevisionKeys {
            technique: Some("rerank".into()),
            arm: Some("a".into()),
            ..RevisionKeys::default()
        };
        assert!(keys.matches("rerank", "a", "sha256:1"));
        assert!(keys.matches("rerank", "a", "sha256:2"));
        assert!(!keys.matches("rerank", "b", "sha256:1"));
        assert!(!RevisionKeys::default().matches("rerank", "a", "sha256:1"));
    }
}
