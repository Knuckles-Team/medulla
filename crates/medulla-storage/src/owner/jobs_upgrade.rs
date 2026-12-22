//! MEDULLA-CQ-ORCH-R811.4 — the offline upgrade of a jobs store to the analytics job machine.
//!
//! A stored analytics-job record (msgpack, `rmp_serde::to_vec_named`) in the retired table
//! `analytics_jobs` carries `cancel_requested`, `lease`, `not_before_ms` and a six-variant `state`.
//! The machine shape keeps one state, with the lease, the cancel request and the backoff time as
//! part of it, in table `analytics_job_records`. A value shape is invisible to the owner layout
//! digest, so the cutover renames the table: this upgrade converts every record in the same
//! commit that replaces the manifest, and a record it cannot map refuses the whole upgrade. The
//! inspection runs the same conversion over its scratch copy (`check_job_rows`), so that refusal
//! comes before anything is written.
//!
//! Caller chain: engine open, or the operator `apply` command → `migrate_on_open` →
//! `upgrade_jobs` → `convert_job_rows` → `convert_job_record`.

use super::agent_library_upgrade::{
    inspect_layout_upgrade, JobsSource, UpgradeTarget, ValidatedOwnerLayoutUpgrade,
};
use super::identity::PhysicalStoreIdentity;
use super::registry::{ANALYTICS_JOBS_BEFORE_JOB_MACHINE, ANALYTICS_JOB_RECORDS};
use super::sql_checkpoint_upgrade::SqlSourceCheckpointInspectionOptions;
use medulla_storage_recovery::physical::integrity::PrivatePayloadIntegrity;
use medulla_storage_recovery::row_upgrade::problems::Problems;
use redb::{ReadTransaction, ReadableTable, WriteTransaction};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::Arc;

/// Inspect a jobs owner file of one declared generation, tied to the source descriptor and
/// bytes.
pub(crate) fn inspect_jobs_upgrade(
    path: &Path,
    expected_physical_identity: PhysicalStoreIdentity,
    private_integrity: Option<Arc<dyn PrivatePayloadIntegrity>>,
    options: SqlSourceCheckpointInspectionOptions,
    source: JobsSource,
) -> Result<ValidatedOwnerLayoutUpgrade, String> {
    inspect_layout_upgrade(
        path,
        expected_physical_identity,
        private_integrity,
        options,
        UpgradeTarget::Jobs(source),
    )
}

/// The failure of a record the conversion cannot map: `JOBS_RECORD_UNMAPPABLE: <job id>`.
fn unmappable(job_id: &str) -> String {
    format!("JOBS_RECORD_UNMAPPABLE: {job_id}")
}

/// Convert every record of the retired table into the new table, then delete the retired table.
/// The conversion reads no clock. Any unmappable record fails the call with
/// `JOBS_RECORD_UNMAPPABLE: <job id>` and the caller's transaction is not committed, so the file
/// stays in its previous layout.
pub fn convert_job_rows(write: &WriteTransaction) -> Result<(), String> {
    let mut converted = Vec::new();
    {
        let old = write
            .open_table(ANALYTICS_JOBS_BEFORE_JOB_MACHINE)
            .map_err(|error| error.to_string())?;
        each_converted(&old, |job_id, bytes| {
            converted.push((job_id.to_string(), bytes));
        })?;
    }
    {
        let mut records = write
            .open_table(ANALYTICS_JOB_RECORDS)
            .map_err(|error| error.to_string())?;
        for (job_id, bytes) in &converted {
            records
                .insert(job_id.as_str(), bytes.as_slice())
                .map_err(|error| error.to_string())?;
        }
    }
    write
        .delete_table(ANALYTICS_JOBS_BEFORE_JOB_MACHINE)
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// The refusal [`convert_job_rows`] would give, read from the scratch copy of an inspection.
pub fn check_job_rows(read: &ReadTransaction) -> Result<(), String> {
    let old = read
        .open_table(ANALYTICS_JOBS_BEFORE_JOB_MACHINE)
        .map_err(|error| error.to_string())?;
    each_converted(&old, |_, _| {})
}

/// Convert every record of the retired table; the error names every record that maps to nothing.
fn each_converted(
    old: &impl ReadableTable<&'static str, &'static [u8]>,
    mut converted: impl FnMut(&str, Vec<u8>),
) -> Result<(), String> {
    let mut problems = Problems::default();
    for row in old.iter().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let job_id = key.value();
        let record = rmp_serde::from_slice::<Value>(value.value())
            .map_err(|_| unmappable(job_id))
            .and_then(|old| convert_job_record(&old))
            .and_then(|new| rmp_serde::to_vec_named(&new).map_err(|_| unmappable(job_id)));
        match record {
            Ok(bytes) => converted(job_id, bytes),
            Err(problem) => problems.add(problem),
        }
    }
    problems.into_result()
}

/// Convert one stored record of the old shape to the machine shape.
///
/// `Running` and `Publishing` with `cancel_requested` and a lease become
/// `CancelRequested { lease, checkpoint }`; with `cancel_requested` and no lease they become
/// `Cancelled { checkpoint }`; without `cancel_requested` they keep their variant and move the
/// stored lease into the payload. A `Running` or `Publishing` record with no lease and no cancel
/// request has no holder to wait for, so it becomes `Submitted { checkpoint }` carrying its
/// checkpoint and the next claim resumes from it; engine start never blocks on it. `Submitted`
/// with `not_before_ms > 0`, attempted or never attempted, becomes
/// `Backoff { not_before_ms, checkpoint: None }`, else `Submitted { checkpoint: None }`. `Succeeded`, `Failed` and
/// `Cancelled` keep their payload. The fields `cancel_requested`, `lease` and `not_before_ms` are
/// dropped. Every checkpoint's `stage` is renamed `label` with its value kept (MEDULLA-CQ-ORCH-R811.6).
/// Any other shape fails with `JOBS_RECORD_UNMAPPABLE: <job id>`.
pub fn convert_job_record(old: &Value) -> Result<Value, String> {
    let job_id = old
        .get("job_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let refuse = || unmappable(&job_id);
    let record = old.as_object().ok_or_else(refuse)?;
    let cancel_requested = record
        .get("cancel_requested")
        .and_then(Value::as_bool)
        .ok_or_else(refuse)?;
    let lease = match record.get("lease") {
        None | Some(Value::Null) => None,
        Some(lease) if lease.is_object() => Some(lease.clone()),
        Some(_) => return Err(refuse()),
    };
    let not_before_ms = match record.get("not_before_ms") {
        None | Some(Value::Null) => 0,
        Some(value) => value.as_i64().ok_or_else(refuse)?,
    };
    let state = record.get("state").ok_or_else(refuse)?;
    let mut state =
        convert_state(state, cancel_requested, lease, not_before_ms).ok_or_else(refuse)?;
    relabel_checkpoints(&mut state);
    let mut converted: Map<String, Value> = record.clone();
    for dropped in ["cancel_requested", "lease", "not_before_ms"] {
        converted.remove(dropped);
    }
    converted.insert("state".to_string(), state);
    Ok(Value::Object(converted))
}

/// Rename the `stage` of every checkpoint of `state` to `label`, keeping its value
/// (MEDULLA-CQ-ORCH-R811.6): the label is opaque progress text, not a lifecycle stage.
fn relabel_checkpoints(state: &mut Value) {
    let Some(bodies) = state.as_object_mut() else {
        return;
    };
    for body in bodies.values_mut() {
        let Some(checkpoint) = body.get_mut("checkpoint").and_then(Value::as_object_mut) else {
            continue;
        };
        if let Some(stage) = checkpoint.remove("stage") {
            checkpoint.insert("label".to_string(), stage);
        }
    }
}

/// The machine-shape state of an old `state`, or `None` when the old shape maps to nothing.
fn convert_state(
    state: &Value,
    cancel_requested: bool,
    lease: Option<Value>,
    not_before_ms: i64,
) -> Option<Value> {
    if let Value::String(name) = state {
        if name != "Submitted" {
            return None;
        }
        return Some(if not_before_ms > 0 {
            json!({ "Backoff": { "not_before_ms": not_before_ms, "checkpoint": null } })
        } else {
            json!({ "Submitted": { "checkpoint": null } })
        });
    }
    let map = state.as_object().filter(|map| map.len() == 1)?;
    let (variant, body) = map.iter().next()?;
    let body = body.as_object()?;
    match variant.as_str() {
        "Running" | "Publishing" => {
            let checkpoint = body.get("checkpoint").filter(|value| value.is_object())?;
            match (cancel_requested, lease) {
                (true, Some(lease)) => {
                    Some(json!({ "CancelRequested": { "lease": lease, "checkpoint": checkpoint } }))
                }
                (true, None) => Some(json!({ "Cancelled": { "checkpoint": checkpoint } })),
                (false, Some(lease)) => {
                    let mut body = body.clone();
                    body.insert("lease".to_string(), lease);
                    let mut wrapped = Map::new();
                    wrapped.insert(variant.clone(), Value::Object(body));
                    Some(Value::Object(wrapped))
                }
                (false, None) => Some(json!({ "Submitted": { "checkpoint": checkpoint } })),
            }
        }
        "Succeeded" | "Failed" | "Cancelled" => Some(state.clone()),
        _ => None,
    }
}
