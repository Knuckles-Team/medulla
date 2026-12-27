//! Decide-layer job rows, evaluation receipts and fit drafts (EH-062, EH-040).
//!
//! They live in the tenant-scoped Agent Library control owner, beside the
//! components a receipt qualifies, so the `DecisionHead` publish check reads a
//! receipt from the same authority that commits the head. One table with
//! `job:`, `receipt:`, `receipt-threshold:`, `receipt-time:`, `draft:`, `grounded-pin:`,
//! `evaluation-run:`, and `replay-cursor:` key families, every row
//! written once: a job runs to its terminal state inside its submit, so there
//! is nothing to update. The `receipt-time:` family indexes only non-synthetic
//! full-label receipts written after this index was introduced; older receipts
//! remain available through digest lookup and are never assigned a fake time.

use medulla_storage::{AgentLibraryOwner, DECISION_ARTIFACTS};
use medulla_transaction::AdmittedOwnerWrite;
use redb::ReadableTable;

use super::agent_library::AgentLibraryStore;

/// One compare-and-swap of a decision artifact row: the key, the bytes the row must
/// still hold (`None` = absent), and the bytes to write.
pub type ArtifactSwap = (String, Option<Vec<u8>>, Vec<u8>);

/// Key of a job row.
pub fn job_key(job_id: &str) -> String {
    format!("job:{job_id}")
}

/// Key of an evaluation receipt.
pub fn receipt_key(receipt_digest: &str) -> String {
    format!("receipt:{receipt_digest}")
}

/// Key of the immutable policy assessment committed with a full-label receipt.
pub fn receipt_threshold_key(receipt_digest: &str) -> String {
    format!("receipt-threshold:{receipt_digest}")
}

/// Stable lexical order by authoritative job submission time and digest.
pub fn receipt_time_key(submitted_at_ms: u64, receipt_digest: &str) -> String {
    format!("receipt-time:{submitted_at_ms:020}:{receipt_digest}")
}

/// Key of a committed statistical decision record.
pub fn record_key(record_id: &str) -> String {
    format!("record:{record_id}")
}

/// Key of one outcome evaluation of a committed record.
pub fn evaluation_key(record_id: &str, evaluation_id: &str) -> String {
    format!("evaluation:{record_id}:{evaluation_id}")
}

/// Key of a sealed replay evaluation run (EH-528).
pub fn evaluation_run_key(run_digest: &str) -> String {
    format!("evaluation-run:{run_digest}")
}

/// Key naming the sealed run that first reached an event-replay cursor
/// (MEDULLA-DECISION-ENGINE-R088.2.2); its value is that run's digest.
pub fn replay_cursor_key(cursor: &str) -> String {
    format!("replay-cursor:{cursor}")
}

/// Key of the digest a grounded-evaluation input set pinned for one revision:
/// `id` at `revision`. Written once with the first accepted evaluation that
/// binds it (MEDULLA-DECISION-ENGINE-R100.101.3).
pub fn grounded_pin_key(set_id: &str, revision: u32) -> String {
    format!("{}{revision:010}", grounded_pin_prefix(set_id))
}

/// Prefix of every stored revision of the grounded input set `set_id`.
pub fn grounded_pin_prefix(set_id: &str) -> String {
    format!("grounded-pin:{set_id}:")
}
/// Key of a fit draft.
pub fn draft_key(draft_sha256: &str) -> String {
    format!("draft:{draft_sha256}")
}

/// Key of the penalty receipt stored beside a penalised fit draft.
pub fn penalty_key(draft_sha256: &str) -> String {
    format!("draft-penalty:{draft_sha256}")
}

fn put_absent(
    owner: &AdmittedOwnerWrite<'_, AgentLibraryOwner>,
    tenant_id: &str,
    rows: &[(String, Vec<u8>)],
    mutable: &[String],
) -> Result<(), String> {
    let mut table = owner.open_table(DECISION_ARTIFACTS)?;
    let mut fresh: Vec<&str> = Vec::new();
    for (key, bytes) in rows {
        if mutable.contains(key) {
            table
                .insert((tenant_id, key.as_str()), bytes.as_slice())
                .map_err(|error| error.to_string())?;
            continue;
        }
        let existing = table
            .get((tenant_id, key.as_str()))
            .map_err(|error| error.to_string())?
            .map(|row| row.value().to_vec());
        match existing {
            Some(stored) if &stored == bytes => {}
            Some(_) => {
                return Err(format!(
                    "IDEMPOTENCY_CONFLICT: decision artifact {key} already holds other bytes"
                ))
            }
            None => {
                table
                    .insert((tenant_id, key.as_str()), bytes.as_slice())
                    .map_err(|error| error.to_string())?;
                fresh.push(key);
            }
        }
    }
    // A replay writes nothing, so it counts nothing.
    let fresh = fresh.into_iter();
    super::decision_log_counts::move_counts(owner, &mut table, tenant_id, fresh, true)?;
    for (key, _) in rows {
        for (index_key, value) in super::decision_log_index::rows_of(&table, tenant_id, key)? {
            table
                .insert((tenant_id, index_key.as_str()), value.as_slice())
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

impl AgentLibraryStore {
    /// Write `rows` for `tenant_id` in one owner transaction. A row that is
    /// already present with the same bytes is a replay; with other bytes the
    /// whole write is refused.
    pub fn put_decision_artifacts(
        &self,
        tenant_id: &str,
        rows: &[(String, Vec<u8>)],
    ) -> Result<(), String> {
        self.maintain_control_rows(tenant_id, "decision_artifacts", |owner| {
            put_absent(owner, tenant_id, rows, &[])
        })
    }

    /// [`Self::put_decision_artifacts`] where the rows named in `mutable` are state rows that
    /// move between writes (a model's revision in force, a compiled row's state): they are
    /// written whatever they held, in the same transaction as the immutable rows, which keep
    /// the replay-or-refuse rule.
    pub fn put_decision_artifacts_with_state(
        &self,
        tenant_id: &str,
        rows: &[(String, Vec<u8>)],
        mutable: &[String],
    ) -> Result<(), String> {
        self.maintain_control_rows(tenant_id, "decision_artifacts", |owner| {
            put_absent(owner, tenant_id, rows, mutable)
        })
    }

    /// Overwrite one existing decision artifact: the log entry's retention
    /// state (`Compacted`/`Retired`) is the only row that changes after it is
    /// written, and its record digest is never recomputed.
    pub fn replace_decision_artifact(
        &self,
        tenant_id: &str,
        key: &str,
        bytes: Vec<u8>,
    ) -> Result<(), String> {
        self.maintain_control_rows(tenant_id, "decision_artifacts", |owner| {
            let mut table = owner.open_table(DECISION_ARTIFACTS)?;
            let present = table
                .get((tenant_id, key))
                .map_err(|error| error.to_string())?
                .is_some();
            if !present {
                return Err(format!("decision artifact {key} is absent"));
            }
            table
                .insert((tenant_id, key), bytes.as_slice())
                .map_err(|error| error.to_string())?;
            Ok(())
        })
    }

    /// Remove every decision artifact of `tenant_id` whose key is one of
    /// `keys` or starts with one of `prefixes`, in one owner transaction, and
    /// return how many rows went. Retention expiry (MEDULLA-DECISION-ENGINE-
    /// R066.4) is the only caller: an expired record leaves no joined row
    /// behind.
    pub fn remove_decision_artifacts(
        &self,
        tenant_id: &str,
        keys: &[String],
        prefixes: &[String],
    ) -> Result<usize, String> {
        let mut removed = 0;
        self.maintain_control_rows(tenant_id, "decision_artifacts", |owner| {
            let mut table = owner.open_table(DECISION_ARTIFACTS)?;
            removed = 0;
            let mut doomed: Vec<String> = Vec::new();
            for prefix in prefixes {
                for row in table
                    .range((tenant_id, prefix.as_str())..)
                    .map_err(|error| error.to_string())?
                {
                    let (key, _) = row.map_err(|error| error.to_string())?;
                    let (row_tenant, row_key) = key.value();
                    if row_tenant != tenant_id || !row_key.starts_with(prefix.as_str()) {
                        break;
                    }
                    doomed.push(row_key.to_string());
                }
            }
            doomed.extend(keys.iter().cloned());
            doomed.sort_unstable();
            doomed.dedup();
            let gone = doomed.iter().map(String::as_str);
            super::decision_log_counts::move_counts(owner, &mut table, tenant_id, gone, false)?;
            // The rows that lead to a removed row go with it.
            let mut leading: Vec<String> = Vec::new();
            for key in &doomed {
                let found = super::decision_log_index::rows_of(&table, tenant_id, key)?;
                leading.extend(found.into_iter().map(|(key, _)| key));
            }
            for key in &leading {
                table
                    .remove((tenant_id, key.as_str()))
                    .map_err(|error| error.to_string())?;
            }
            for key in doomed {
                if table
                    .remove((tenant_id, key.as_str()))
                    .map_err(|error| error.to_string())?
                    .is_some()
                {
                    removed += 1;
                }
            }
            Ok(())
        })?;
        Ok(removed)
    }

    /// Compare-and-set one decision artifact: write `bytes` only when the row
    /// still holds `expected` (`None` = absent). A pointer that moved since it
    /// was read is refused, never overwritten (the query adapter state,
    /// EH-396).
    pub fn swap_decision_artifact(
        &self,
        tenant_id: &str,
        key: &str,
        expected: Option<Vec<u8>>,
        bytes: Vec<u8>,
    ) -> Result<(), String> {
        self.maintain_control_rows(tenant_id, "decision_artifacts", |owner| {
            let mut table = owner.open_table(DECISION_ARTIFACTS)?;
            let current = table
                .get((tenant_id, key))
                .map_err(|error| error.to_string())?
                .map(|row| row.value().to_vec());
            if current != expected {
                return Err(format!(
                    "IDEMPOTENCY_CONFLICT: decision artifact {key} changed concurrently; read it again"
                ));
            }
            table
                .insert((tenant_id, key), bytes.as_slice())
                .map_err(|error| error.to_string())?;
            Ok(())
        })
    }

    /// Compare-and-set several decision artifacts in one owner transaction:
    /// every `(key, expected, bytes)` is written only when every row still holds
    /// its `expected` bytes (`None` = absent), else nothing is written. A review
    /// that moves a revision row and stores its receipt is one such write
    /// (MEDULLA-DECISION-ENGINE-R805.15).
    pub fn swap_decision_artifacts(
        &self,
        tenant_id: &str,
        swaps: &[ArtifactSwap],
    ) -> Result<(), String> {
        self.maintain_control_rows(tenant_id, "decision_artifacts", |owner| {
            let mut table = owner.open_table(DECISION_ARTIFACTS)?;
            for (key, expected, _) in swaps {
                let current = table
                    .get((tenant_id, key.as_str()))
                    .map_err(|error| error.to_string())?
                    .map(|row| row.value().to_vec());
                if &current != expected {
                    return Err(format!(
                        "IDEMPOTENCY_CONFLICT: decision artifact {key} changed concurrently; read it again"
                    ));
                }
            }
            for (key, _, bytes) in swaps {
                table
                    .insert((tenant_id, key.as_str()), bytes.as_slice())
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        })
    }

    /// The decision artifacts of `tenant_id` whose key starts with `prefix`, in key order,
    /// read page by page while the caller walks them: any number of rows is read to its end
    /// and no more than one page of them is held (MEDULLA-DECISION-ENGINE-R066.5).
    pub fn decision_rows<'a>(&'a self, tenant_id: &str, prefix: &str) -> DecisionRows<'a> {
        DecisionRows {
            store: self,
            tenant_id: tenant_id.to_string(),
            prefix: prefix.to_string(),
            after: None,
            page: Vec::new().into_iter(),
            ended: false,
        }
    }

    /// Read at most `limit` tenant rows after an exclusive key cursor. The
    /// caller supplies a fixed artifact-family prefix and owns page semantics.
    pub fn decision_artifacts_page(
        &self,
        tenant_id: &str,
        prefix: &str,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Vec<(String, Vec<u8>)>, String> {
        let read = self.read()?;
        let table = read.open_owner_table(DECISION_ARTIFACTS)?;
        let mut out = Vec::new();
        for row in table
            .range((tenant_id, after.unwrap_or(prefix))..)
            .map_err(|error| error.to_string())?
        {
            let (key, value) = row.map_err(|error| error.to_string())?;
            let (row_tenant, row_key) = key.value();
            if row_tenant != tenant_id || !row_key.starts_with(prefix) {
                break;
            }
            if after == Some(row_key) {
                continue;
            }
            if out.len() >= limit {
                break;
            }
            out.push((row_key.to_string(), value.value().to_vec()));
        }
        Ok(out)
    }

    /// At most `limit` decision artifacts of all tenants whose key starts with `prefix`, as tenant,
    /// key and value. Of a tenant without one, a single row is read.
    pub fn decision_artifacts_of_every_tenant(
        &self,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<(String, String, Vec<u8>)>, String> {
        let read = self.read()?;
        let table = read.open_owner_table(DECISION_ARTIFACTS)?;
        let mut found = Vec::new();
        let mut from = (String::new(), prefix.to_string());
        while found.len() < limit {
            let next = table
                .range((from.0.as_str(), from.1.as_str())..)
                .map_err(|error| error.to_string())?
                .next()
                .transpose()
                .map_err(|error| error.to_string())?;
            let Some((key, value)) = next else {
                break;
            };
            let (tenant, row) = key.value();
            from = if row.starts_with(prefix) {
                found.push((tenant.to_string(), row.to_string(), value.value().to_vec()));
                (tenant.to_string(), format!("{row}\0"))
            } else if row < prefix {
                (tenant.to_string(), prefix.to_string())
            } else {
                (format!("{tenant}\0"), prefix.to_string())
            };
        }
        Ok(found)
    }

    /// Read one decision artifact of `tenant_id`.
    pub fn decision_artifact(&self, tenant_id: &str, key: &str) -> Result<Option<Vec<u8>>, String> {
        let read = self.read()?;
        let table = read.open_owner_table(DECISION_ARTIFACTS)?;
        Ok(table
            .get((tenant_id, key))
            .map_err(|error| error.to_string())?
            .map(|row| row.value().to_vec()))
    }
}

/// Key family of retrieval outcomes (`retrieval:<record id>`), written once per
/// committed retrieval-plan record by the decision log's outcome join.
pub const RETRIEVAL_OUTCOME_PREFIX: &str = "retrieval:";

/// Rows one page of [`DecisionRows`] holds.
const ROWS_PER_PAGE: usize = 256;

/// The rows of one key family, read page by page: see [`AgentLibraryStore::decision_rows`].
pub struct DecisionRows<'a> {
    store: &'a AgentLibraryStore,
    tenant_id: String,
    prefix: String,
    after: Option<String>,
    page: std::vec::IntoIter<(String, Vec<u8>)>,
    ended: bool,
}

impl DecisionRows<'_> {
    /// Start after `key` (exclusive) instead of at the first row of the family.
    pub fn starting_after(mut self, key: String) -> Self {
        self.after = Some(key);
        self
    }
}

impl Iterator for DecisionRows<'_> {
    type Item = Result<(String, Vec<u8>), String>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(row) = self.page.next() {
            return Some(Ok(row));
        }
        if self.ended {
            return None;
        }
        let read = self.store.decision_artifacts_page(
            &self.tenant_id,
            &self.prefix,
            self.after.as_deref(),
            ROWS_PER_PAGE,
        );
        let page = match read {
            Ok(page) => page,
            Err(error) => {
                self.ended = true;
                return Some(Err(error));
            }
        };
        self.ended = page.len() < ROWS_PER_PAGE;
        self.after = page.last().map(|(key, _)| key.clone());
        self.page = page.into_iter();
        self.page.next().map(Ok)
    }
}

impl AgentLibraryStore {
    /// The distinct span ids that retrieval outcomes of `tenant_id` recorded as
    /// cited at or after `since_ms` (MEDULLA-DECISION-ENGINE-R079.5). Ids only:
    /// the reader joins them to content classes and counts, never reads content.
    pub fn cited_span_ids_since(
        &self,
        tenant_id: &str,
        since_ms: u64,
    ) -> Result<std::collections::BTreeSet<String>, String> {
        let mut cited = std::collections::BTreeSet::new();
        for row in self.decision_rows(tenant_id, RETRIEVAL_OUTCOME_PREFIX) {
            let stored: medulla_decision_run_types::decision::statistical::retrieval::StoredRetrievalOutcome =
                decode_artifact(&row?.1, "retrieval outcome")?;
            if stored.recorded_at_ms >= since_ms {
                cited.extend(stored.outcome.cited.as_slice().iter().cloned());
            }
        }
        Ok(cited)
    }
}

/// Most bytes one stored decision artifact may occupy.
const MAX_ARTIFACT_BYTES: usize = 16 * 1024 * 1024;

/// Decode one stored decision artifact, also in the form of the previous release.
pub fn decode_artifact<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    noun: &str,
) -> Result<T, String> {
    let limits = medulla_types::msgpack::MsgpackLimits::stored_row(MAX_ARTIFACT_BYTES);
    medulla_types::msgpack::decode_bounded(bytes, limits).or_else(|_| {
        medulla_types::msgpack::decode_bounded(bytes, limits)
            .ok()
            .and_then(super::previous_decision_form::decode_previous)
            .ok_or_else(|| format!("CORRUPT_DECISION_ARTIFACT: invalid {noun}"))
    })
}

/// Encode one decision artifact for storage.
pub fn encode_artifact<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, String> {
    medulla_types::msgpack::encode_stored_row(value, MAX_ARTIFACT_BYTES)
}

/// The store key of one governed pointer row (EH-396, EH-397): `pointer:<key>`
/// where `<key>` is `champion:<kind>:<ref>` for a champion.
pub fn pointer_artifact_key(key: &str) -> String {
    format!("pointer:{key}")
}

/// A governed pointer's stored bytes (for the compare-and-set) and its state;
/// an absent pointer is the empty state of `key`. The one pointer read: the
/// decide handlers and the program job executor both call it
/// (MEDULLA-DECISION-ENGINE-R805.8).
pub fn read_pointer(
    store: &AgentLibraryStore,
    tenant: &str,
    key: &str,
) -> Result<
    (
        Option<Vec<u8>>,
        medulla_decision_policy_types::decision::statistical::retrieval_pointer::PointerState,
    ),
    String,
> {
    let Some(bytes) = store.decision_artifact(tenant, &pointer_artifact_key(key))? else {
        let state =
            medulla_decision_policy_types::decision::statistical::retrieval_pointer::PointerState {
                key: key.to_string(),
                ..Default::default()
            };
        return Ok((None, state));
    };
    let state = decode_artifact(&bytes, "pointer state")?;
    Ok((Some(bytes), state))
}

/// Key of a fitted rerank calibration curve (curve and receipt) by digest.
pub fn calibration_key(curve_digest: &str) -> String {
    format!("calibration:{curve_digest}")
}

/// The fitted calibration curve stored under `tenant` by digest.
pub fn read_calibration(
    store: &AgentLibraryStore,
    tenant: &str,
    curve_digest: &str,
) -> Result<
    Option<
        medulla_decision_run_types::decision::statistical::retrieval_calibration::CalibrationFitted,
    >,
    String,
> {
    store
        .decision_artifact(tenant, &calibration_key(curve_digest))?
        .map(|bytes| decode_artifact(&bytes, "calibration curve"))
        .transpose()
}

/// The champion calibration (curve, receipt and digests) of `scorer_version`
/// under `tenant`: the
/// target of its governed pointer, or `None` when no curve is active. The one
/// read the rerank stage and the fit's qualification share.
pub fn champion_calibration(
    store: &AgentLibraryStore,
    tenant: &str,
    scorer_version: &str,
) -> Result<
    Option<
        medulla_decision_run_types::decision::statistical::retrieval_calibration::CalibrationFitted,
    >,
    String,
> {
    use medulla_decision_run_types::decision::statistical::retrieval_calibration::champion_pointer_key;
    let (_, state) = read_pointer(store, tenant, &champion_pointer_key(scorer_version))?;
    let Some(digest) = state.target() else {
        return Ok(None);
    };
    read_calibration(store, tenant, digest)
}

/// Promotion by publish (EH-040): a `DecisionHead` revision is admitted only
/// when the receipt it names exists in this tenant, PASSED, and qualified
/// exactly these bytes (`head_digest` equals the revision's content digest).
/// Receipts are written once and never removed, so this check cannot race the
/// publish it guards.
pub fn require_head_receipt(
    store: &AgentLibraryStore,
    request: &medulla_agent_types::agent_component::AgentComponentPublishRequest,
) -> Result<(), String> {
    use medulla_decision_statistical_types::decision::statistical::errors::StatisticalErrorCode::EvaluationReceiptMismatch;
    if request.component.kind
        != medulla_agent_types::agent_component::AgentComponentKind::DecisionHead
    {
        return Ok(());
    }
    let Some(digest) = request.evaluation_receipt_digest.as_deref() else {
        return Err(
            EvaluationReceiptMismatch.refusal("a decision head names no evaluation receipt")
        );
    };
    let bytes = store
        .decision_artifact(&request.context.tenant_id, &receipt_key(digest))?
        .ok_or_else(|| {
            EvaluationReceiptMismatch.refusal("no evaluation receipt with that digest")
        })?;
    let receipt: medulla_decision_run_types::decision::jobs::DecisionEvalReceipt =
        decode_artifact(&bytes, "evaluation receipt")?;
    if !receipt.passed {
        return Err(EvaluationReceiptMismatch.refusal(format!(
            "the receipt failed its promotion gates: {}",
            receipt.failed_gates.as_slice().join(", ")
        )));
    }
    if receipt.head_digest != request.component.content_digest {
        return Err(EvaluationReceiptMismatch.refusal("the receipt qualified a different head"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R034.2
    #[test]
    fn the_open_rows_of_every_tenant_are_found_among_others() {
        let dir = tempfile::tempdir().unwrap();
        let store = AgentLibraryStore::open(dir.path().to_str().unwrap()).unwrap();
        let put = |tenant: &str, keys: &[&str]| {
            let rows: Vec<_> = keys.iter().map(|key| (key.to_string(), vec![1])).collect();
            store.put_decision_artifacts(tenant, &rows).unwrap();
        };
        put("a", &["loop:1", "open:1", "open:2", "z:1"]);
        put("a1", &["loop:1", "z:1"]);
        put("b", &["open:1"]);
        let found = |limit| -> Vec<(String, String)> {
            let rows = store.decision_artifacts_of_every_tenant("open:", limit);
            let rows = rows.unwrap().into_iter();
            rows.map(|(tenant, key, _)| (tenant, key)).collect()
        };
        let all = [("a", "open:1"), ("a", "open:2"), ("b", "open:1")]
            .map(|(tenant, key)| (tenant.to_string(), key.to_string()));
        assert_eq!(found(10), all);
        assert_eq!(found(2), all[..2]);
    }

    /// MEDULLA-DURABLE-KERNEL-R895: what the writer accepts, the reader accepts.
    #[test]
    fn a_row_that_is_written_can_be_read() {
        let row = vec![1_u8; 1_500_000];
        let stored = encode_artifact(&row).unwrap();
        assert_eq!(
            decode_artifact::<Vec<u8>>(&stored, "test row").unwrap(),
            row
        );
        let refused = encode_artifact(&"x".repeat(MAX_ARTIFACT_BYTES)).unwrap_err();
        assert!(refused.to_string().contains("ENGINE_RESOURCE_EXHAUSTED"));
    }
}
