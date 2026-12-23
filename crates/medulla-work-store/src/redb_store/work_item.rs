//! Native WorkItem transitions are split by operation so each module has one
//! bounded responsibility while the parent module preserves the historical paths.

//! Native WorkItem row transitions: submit, claim, renew, compare-and-set,
//! commit, cancel and defer.
//!
//! These are the `Method` arms that write a WorkItem's node, its dependency
//! edges and its downstream index inside an already-admitted mutation. All of
//! their tables are scope-prefixed, so each transition works through one graph
//! member's owner-row write.

use medulla_storage::ScopedOwnerTableMut;

use super::*;

type NativeNodeRows<'a> = ScopedOwnerTableMut<'a, (&'static str, &'static str), &'static [u8]>;
type NativeTransitionRows<'a> =
    ScopedOwnerTableMut<'a, (&'static str, &'static str, u64), &'static [u8]>;
type NativeEdgeRows<'a> =
    ScopedOwnerTableMut<'a, (&'static str, &'static str, &'static str, u32), &'static [u8]>;
type NativeSequenceRows<'a> = ScopedOwnerTableMut<'a, &'static str, u64>;

/// Apply one native WorkItem transition while the MutationBatch write
/// transaction is held. The returned payload is persisted as the batch result in
/// that same transaction, so a retry observes the exact original claim/commit
/// outcome rather than running selection twice.
/// The commit-scoped inputs both WorkItem row appliers need alongside their
/// scoped tables: the durable crypto handle, the authoritative commit timestamp,
/// and the outbox id. Grouped so each applier keeps a readable arity
/// (clippy::too_many_arguments) without disturbing the borrowed table params,
/// whose scoped-table lifetimes are load-bearing.
pub struct WorkItemCommitScope<'crypto, 'outbox> {
    pub crypto: DurableCrypto<'crypto>,
    pub authoritative_now_ms: u64,
    pub admitted_actor: Option<&'outbox str>,
    pub outbox_id: &'outbox str,
}

/// Refuse a per-graph scan asked about a graph other than the one its table is
/// bound to.
///
/// `scope_rows` takes its bound from the capability rather than from a key, so
/// the graph argument and the table's own scope can no longer disagree
/// silently: before the cutover the scan's `range((graph, "")..)` start made
/// the argument the bound, and a mismatch would now count -- or select from --
/// another graph's WorkItems while reporting them as this graph's.
fn permit_scoped_scan(scope_key: &str, graph: &str) -> Result<(), String> {
    if scope_key != graph {
        return Err(format!(
            "WorkItem scan for '{graph}' was given a table bound to '{scope_key}'"
        ));
    }
    Ok(())
}

/// Whether `node_id` names a served media record. Its payload is sealed by the media runtime, so
/// it is no property map and no scan for WorkItems opens it.
#[cfg(feature = "security")]
pub(crate) fn is_media_row(node_id: &str) -> bool {
    node_id.starts_with(medulla_kernel::crypto::SERVED_MODALITY_ROW_PREFIX)
}

/// Without the `security` feature there is no media runtime and no such row.
#[cfg(not(feature = "security"))]
pub(crate) fn is_media_row(_node_id: &str) -> bool {
    false
}

/// The (graph, tenant, worker, lease) identity common to every fenced WorkItem
/// row transition — `DeferWorkItem` and `RenewWorkItemLease` both validate a
/// claimed lease against this exact tuple before touching a row. One shared
/// shape so the two appliers can't drift on which fields fence a transition.
pub struct WorkItemFenceKey<'args> {
    pub graph: &'args str,
    pub tenant: &'args String,
    pub work_item_id: &'args str,
    pub worker_id: &'args String,
    pub lease_epoch: u64,
    pub fencing_token: u64,
}

mod cancel;
pub mod checkpoint;
mod claim;
pub mod commit;
pub mod control_lease;
mod conversation;
pub mod current_plan;
mod dispatch;
pub mod effect;
mod lease;
pub mod machine;
mod market;
mod policy_record;
pub mod read;
mod row_guard;
pub mod run_owner;
mod session_usage;
mod trace_critique;
pub use run_owner::read_admission as read_run_admission;
pub use session_usage::read_session_usage;
pub use trace_critique::read_trace_critique;
mod sealed_record;
mod submit;
#[cfg(any(test, feature = "test-support"))]
pub mod test_shard;

pub use cancel::*;
pub use claim::*;
pub use commit::*;
pub use control_lease::{apply_control_lease_rows, list_control_leases, read_control_lease};
pub use dispatch::*;
pub use lease::*;
pub use market::{apply_native_record_rows, list_gaps, read_gap, NativeRecordRequest};
pub use policy_record::apply_policy_record_rows;
pub use read::{
    list_work_item_transitions, list_work_items, read_work_item, read_work_item_outcome,
};
pub use row_guard::refuse_generic_native_row_write;
pub use sealed_record::apply_retire_sealed_record_row;
pub use submit::*;
