//! `DecisionLog.lifecycle_record` and `DecisionLog.lifecycle_records`: the lifecycle records
//! the one decision log holds (MEDULLA-SDLC-R013, R019.4).
//!
//! A write stores one record under a key its own content determines (the would-dispatch
//! decision id, the scenario run id), so a repeat of an identical write is a replay and
//! never a second row. A scenario run without a phase, a scenario id or a commit refuses
//! `SCENARIO_RUN_INCOMPLETE` before anything is stored. A read lists the stored records of one
//! kind, newest first, by the engine instant each was committed at.

use medulla_persistence_records::decision_jobs::{decode_artifact, encode_artifact};
use medulla_source_types::delivery::WouldDispatch;
use medulla_source_types::lifecycle::{sha256_hex, ScenarioRun, StoredScenarioRun};
use {
    medulla_decision_policy_types::decision::statistical::lifecycle_record::LifecycleRecordKind,
    medulla_decision_policy_types::decision::statistical::lifecycle_record::LifecycleRecordQuery,
    medulla_decision_policy_types::decision::statistical::lifecycle_record::LifecycleRecordStored,
    medulla_decision_policy_types::decision::statistical::lifecycle_record::LifecycleRecordWrite,
    medulla_decision_policy_types::decision::statistical::lifecycle_record::LifecycleRecordsFound,
    medulla_decision_policy_types::decision::statistical::lifecycle_record::StoredWouldDispatch,
    medulla_decision_policy_types::decision::statistical::lifecycle_record::LIFECYCLE_RECORD_SCHEMA_VERSION,
    medulla_decision_policy_types::decision::statistical::lifecycle_record::MAX_LIFECYCLE_RECORDS_READ,
};

use super::stat_executor::ExecutionContext;

const KEY_PREFIX: &str = "lifecycle-record:";

fn kind_prefix(kind: LifecycleRecordKind) -> String {
    format!("{KEY_PREFIX}{}:", kind.segment())
}

/// The stable id of one would-dispatch decision: the dispatch decision and the slice root it
/// recorded, so the same slice of the same dispatch is one record.
pub(super) fn would_dispatch_id(record: &WouldDispatch) -> String {
    format!(
        "would-dispatch:{}",
        &sha256_hex(format!("{}\n{}", record.dispatch_decision_id, record.slice_root).as_bytes())
            [..32]
    )
}

/// Serve one `LifecycleRecord` op.
pub fn write(
    ctx: &ExecutionContext,
    write: LifecycleRecordWrite,
) -> Result<LifecycleRecordStored, String> {
    let kind = write.kind();
    let (id, body) = match write {
        LifecycleRecordWrite::WouldDispatch { record } => {
            if record.slice_root.trim().is_empty() || record.dispatch_decision_id.trim().is_empty()
            {
                return Err(
                    "INVALID_ARGUMENT: a would-dispatch record names its slice root and dispatch decision"
                        .to_string(),
                );
            }
            let id = would_dispatch_id(&record);
            let stored = StoredWouldDispatch {
                id: id.clone(),
                record,
                recorded_ms: ctx.now_ms,
            };
            (id, encode_artifact(&stored)?)
        }
        LifecycleRecordWrite::ScenarioRun { record } => {
            let run = record.normalized().map_err(|refusal| refusal.to_string())?;
            let id = run.id();
            let stored = StoredScenarioRun {
                id: id.clone(),
                run,
                recorded_ms: ctx.now_ms,
            };
            (id, encode_artifact(&stored)?)
        }
    };
    let key = format!("{}{id}", kind_prefix(kind));
    if let Some(bytes) = ctx.store.decision_artifact(ctx.tenant_id, &key)? {
        let recorded_ms = match kind {
            LifecycleRecordKind::WouldDispatch => {
                decode_artifact::<StoredWouldDispatch>(&bytes, "would-dispatch record")?.recorded_ms
            }
            LifecycleRecordKind::ScenarioRun => {
                decode_artifact::<StoredScenarioRun>(&bytes, "scenario run")?.recorded_ms
            }
        };
        return Ok(LifecycleRecordStored {
            schema_version: LIFECYCLE_RECORD_SCHEMA_VERSION,
            record_kind: kind,
            record_id: id,
            recorded_ms,
            replayed: true,
        });
    }
    ctx.store
        .put_decision_artifacts(ctx.tenant_id, &[(key, body)])?;
    Ok(LifecycleRecordStored {
        schema_version: LIFECYCLE_RECORD_SCHEMA_VERSION,
        record_kind: kind,
        record_id: id,
        recorded_ms: ctx.now_ms,
        replayed: false,
    })
}

/// Serve one `LifecycleRecords` op.
pub fn read(
    ctx: &ExecutionContext,
    query: &LifecycleRecordQuery,
) -> Result<LifecycleRecordsFound, String> {
    let prefix = kind_prefix(query.record_kind);
    let rows = ctx.store.decision_rows(ctx.tenant_id, &prefix);
    let mut found = LifecycleRecordsFound {
        record_kind: query.record_kind,
        would_dispatch: Vec::new(),
        scenario_runs: Vec::new(),
        more: false,
    };
    match query.record_kind {
        LifecycleRecordKind::WouldDispatch => {
            let kept = rows.map(|row| {
                decode_artifact::<StoredWouldDispatch>(&row?.1, "would-dispatch record").map(Some)
            });
            (found.would_dispatch, found.more) =
                newest(kept, |row| (row.recorded_ms, row.id.clone()))?;
        }
        LifecycleRecordKind::ScenarioRun => {
            let kept = rows.map(|row| {
                let stored = decode_artifact::<StoredScenarioRun>(&row?.1, "scenario run")?;
                Ok(matches_query(&stored.run, query).then_some(stored))
            });
            (found.scenario_runs, found.more) =
                newest(kept, |row| (row.recorded_ms, row.id.clone()))?;
        }
    }
    Ok(found)
}

/// The newest [`MAX_LIFECYCLE_RECORDS_READ`] of `rows` and whether older ones exist. Never more
/// than twice as many are held while the rows are walked.
fn newest<T>(
    rows: impl Iterator<Item = Result<Option<T>, String>>,
    order: impl Fn(&T) -> (u64, String),
) -> Result<(Vec<T>, bool), String> {
    let mut held: Vec<T> = Vec::new();
    let mut more = false;
    let mut shorten = |held: &mut Vec<T>| {
        held.sort_by_cached_key(|row| {
            let (at, id) = order(row);
            (std::cmp::Reverse(at), id)
        });
        more |= held.len() > MAX_LIFECYCLE_RECORDS_READ;
        held.truncate(MAX_LIFECYCLE_RECORDS_READ);
    };
    for row in rows {
        held.extend(row?);
        if held.len() == 2 * MAX_LIFECYCLE_RECORDS_READ {
            shorten(&mut held);
        }
    }
    shorten(&mut held);
    Ok((held, more))
}

fn matches_query(run: &ScenarioRun, query: &LifecycleRecordQuery) -> bool {
    query
        .phase_name
        .as_ref()
        .is_none_or(|phase| &run.phase_name == phase)
        && query
            .branch
            .as_ref()
            .is_none_or(|branch| &run.branch == branch)
}
