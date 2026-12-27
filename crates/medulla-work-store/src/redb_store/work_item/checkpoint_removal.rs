//! The content of a checkpoint goes when its run has ended (MEDULLA-DURABLE-KERNEL-R028.1.8).
//!
//! A run that succeeded or was cancelled is not continued: the write that ends it takes the
//! content out of its checkpoints. A run that failed may be continued, so its content stays for
//! `MEDULLA_CHECKPOINT_KEEP_FAILED_SECS`; an entry in the same table names the time it is due, and
//! the next writes of WorkItems in that graph take it out. A run without a final state keeps its
//! content whatever its age.

use medulla_types_contract::contract::ServerErrorCode;
use medulla_work_types::run_checkpoint::{CheckpointState, RunCheckpointsDeleted};
use medulla_work_types_orchestration::{
    native_control::WORK_ITEM_LIFECYCLE_REVISION, work_item_machine::WorkItemStatus,
};
use serde::{Deserialize, Serialize};

use super::checkpoint::{head, history, StoredCheckpoint};
use super::*;
use crate::redb_store::graph_row_tables::GraphRowTables;

type Row = serde_json::Map<String, serde_json::Value>;

/// The start of the key of an entry that says when content is due; no checkpoint reference
/// starts with it.
const DUE: &str = "due:";
/// The entries one write takes up, so no write pays for a long backlog.
const DUE_PER_WRITE: usize = 16;
/// Seven days.
const KEEP_FAILED_DEFAULT_SECS: u64 = 7 * 24 * 60 * 60;

/// When the content of a failed run goes, if the run is still in the state it failed in.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Due {
    work_item_id: String,
    lifecycle_revision: u64,
}

fn keep_failed_ms() -> u64 {
    std::env::var("MEDULLA_CHECKPOINT_KEEP_FAILED_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(KEEP_FAILED_DEFAULT_SECS)
        .saturating_mul(1000)
}

fn load(
    tables: &GraphRowTables<'_>,
    graph: &str,
    id: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<Row>, String> {
    tables
        .nodes
        .get((graph, id))?
        .map(|bytes| decode_durable::<Row>(&crypto.unseal(bytes.value())?))
        .transpose()
}

/// Take the content out of every retained revision of the run in `row`; answers how many had one.
fn remove_content(
    tables: &mut GraphRowTables<'_>,
    graph: &str,
    row: &Row,
    crypto: DurableCrypto<'_>,
) -> Result<u64, String> {
    let newest = head(row)?.map(|(reference, _, _)| reference);
    let mut removed = 0;
    for reference in history(row, newest.as_deref())? {
        let key = (graph, reference.as_str());
        let mut stored: StoredCheckpoint = {
            let bytes = tables
                .run_checkpoints
                .get(key)?
                .ok_or("checkpoint snapshot is missing")?;
            decode_durable(&crypto.unseal(bytes.value())?)?
        };
        if stored.snapshot.state == CheckpointState::Deleted {
            continue;
        }
        stored.snapshot.state = CheckpointState::Deleted;
        stored.snapshot.content.clear();
        stored.snapshot.short_term.clear();
        stored.snapshot.long_term.clear();
        let bytes = rmp_serde::to_vec_named(&stored).map_err(|e| e.to_string())?;
        tables
            .run_checkpoints
            .insert(key, crypto.seal(&bytes).as_ref())?;
        removed += 1;
    }
    Ok(removed)
}

/// Follow the items one write changed: a run that ended for good loses its content now, one that
/// failed gets the time it is due. Then take out what is due.
pub fn settle(
    tables: &mut GraphRowTables<'_>,
    graph: &str,
    changed: &[String],
    crypto: DurableCrypto<'_>,
    now_ms: u64,
) -> Result<(), String> {
    for id in changed {
        let Some(row) = load(tables, graph, id, crypto)? else {
            continue;
        };
        if head(&row)?.is_none() {
            continue;
        }
        match WorkItemStatus::from_stored(property_string(&row, "status")) {
            Some(WorkItemStatus::Succeeded | WorkItemStatus::Cancelled) => {
                remove_content(tables, graph, &row, crypto)?;
            }
            Some(status) if status.is_terminal() => {
                let due = Due {
                    work_item_id: id.clone(),
                    lifecycle_revision: property_u64(&row, WORK_ITEM_LIFECYCLE_REVISION),
                };
                let key = format!("{DUE}{:020}:{id}", now_ms.saturating_add(keep_failed_ms()));
                let bytes = rmp_serde::to_vec_named(&due).map_err(|e| e.to_string())?;
                tables
                    .run_checkpoints
                    .insert((graph, key.as_str()), crypto.seal(&bytes).as_ref())?;
            }
            _ => {}
        }
    }
    remove_due(tables, graph, crypto, now_ms)
}

fn remove_due(
    tables: &mut GraphRowTables<'_>,
    graph: &str,
    crypto: DurableCrypto<'_>,
    now_ms: u64,
) -> Result<(), String> {
    let end = format!("{DUE}{:020}", now_ms.saturating_add(1));
    let mut due: Vec<(String, Due)> = Vec::new();
    for entry in tables
        .run_checkpoints
        .range_inclusive((graph, DUE), (graph, end.as_str()))?
        .take(DUE_PER_WRITE)
    {
        let (key, value) = entry.map_err(|e| e.to_string())?;
        due.push((
            key.value().1.to_owned(),
            decode_durable(&crypto.unseal(value.value())?)?,
        ));
    }
    for (key, due) in due {
        tables.run_checkpoints.remove((graph, key.as_str()))?;
        let Some(row) = load(tables, graph, &due.work_item_id, crypto)? else {
            continue;
        };
        if machine::is_terminal_row(&row)
            && property_u64(&row, WORK_ITEM_LIFECYCLE_REVISION) == due.lifecycle_revision
        {
            remove_content(tables, graph, &row, crypto)?;
        }
    }
    Ok(())
}

/// Who asks for which run.
pub struct Deletion<'a> {
    pub tenant: &'a str,
    pub work_item_id: &'a str,
    pub run_id: &'a str,
    /// The verified caller of the batch, as the run names its owner.
    pub caller: Option<&'a str>,
    /// The caller administers the items of the tenant.
    pub administers: bool,
}

/// `DeleteRunCheckpoints`. An absent run and one of somebody else answer alike.
pub fn delete(
    tables: &mut GraphRowTables<'_>,
    graph: &str,
    deletion: &Deletion<'_>,
    crypto: DurableCrypto<'_>,
) -> Result<RunCheckpointsDeleted, String> {
    let Deletion {
        tenant,
        work_item_id,
        run_id,
        caller,
        administers,
    } = *deletion;
    let may = |row: &Row| {
        run_owner::owned(
            row,
            graph,
            tenant,
            run_id,
            work_item_id,
            caller.unwrap_or_default(),
        ) || (administers
            && property_string(row, "node_type") == "WorkItem"
            && property_string(row, medulla_types::tenant_identity::NODE_TENANT_PROPERTY) == tenant)
    };
    let row = if run_owner::work_item_id(graph, tenant, run_id)? == work_item_id {
        load(tables, graph, work_item_id, crypto)?.filter(may)
    } else {
        None
    };
    let Some(row) = row else {
        return Err(format!(
            "{}: no run of the caller has this id",
            ServerErrorCode::PolicyDenied
        ));
    };
    if !machine::is_terminal_row(&row) {
        return Err(format!(
            "{}: the checkpoints of a run stay until the run has ended",
            ServerErrorCode::WorkItemNotTerminal
        ));
    }
    let deleted = if head(&row)?.is_some() {
        remove_content(tables, graph, &row, crypto)?
    } else {
        0
    };
    Ok(RunCheckpointsDeleted {
        changed_work_item_ids: vec![work_item_id.to_owned()],
        work_item_id: work_item_id.to_owned(),
        run_id: run_id.to_owned(),
        deleted,
    })
}
