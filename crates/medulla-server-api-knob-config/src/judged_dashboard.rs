//! The rows of one dashboard, which its operation writes after it judged the caller by the grants
//! of the dashboard (MEDULLA-IDENTITY-R963).
//!
//! A grant may name a group of the verified request. The rows name persons only, so a member of the
//! group finds the rows hidden, and the operation reads and writes them for it. The exception
//! covers a write of rows of exactly this dashboard and of links that end at it, and nothing else.

use medulla_graph_core::graph::GraphCore;
use medulla_kernel::kernel::dispatch_support::{asks_judged_dashboard, JudgedDashboard};
use medulla_protocol_types::protocol::Method;
use medulla_query_types::wire::BatchOperation;
use serde_json::Value;

use crate::mutation_batch::node_stamp::row_owned_by;

/// Whether `method` writes nothing but rows of the dashboard the running operation keeps.
pub(crate) fn is_its_write(core: &GraphCore, method: &Method) -> bool {
    asks_judged_dashboard(|dashboard| covers(dashboard, core, method))
}

/// Whether `id` belongs to the dashboard the running operation keeps and `owner` is whose it is.
#[cfg(feature = "security")]
pub(crate) fn names_its_owner(id: &str, owner: &str) -> bool {
    asks_judged_dashboard(|dashboard| dashboard.names(id) && dashboard.owner == owner)
}

fn covers(dashboard: &JudgedDashboard, core: &GraphCore, method: &Method) -> bool {
    // A row somebody else put under such an id is none of the dashboard.
    let keeps = |id: &str| {
        dashboard.names(id)
            && match core.get_node_properties_checked(id) {
                Ok(Some(stored)) => row_owned_by(&stored, &dashboard.owner),
                Ok(None) => true,
                Err(_) => false,
            }
    };
    let ends = |id: &str| dashboard.names_lineage(id) && keeps(id);
    match method {
        Method::Batch { operations } => operations.iter().all(|operation| {
            matches!(operation, BatchOperation::CompareAndSetNodeFields { node_id, .. }
                if keeps(node_id))
        }),
        Method::BatchUpdate { operations_msgpack } => {
            crate::caller_rows::batch_operations(operations_msgpack).is_ok_and(|operations| {
                operations.iter().all(|operation| {
                    let text = |key: &str| operation.get(key).and_then(Value::as_str);
                    match (text("op"), text("id"), text("target")) {
                        (Some("upsert_node"), Some(id), _) => keeps(id),
                        (Some("remove_node"), Some(id), _) => ends(id),
                        (Some("upsert_edge" | "remove_edge"), _, Some(target)) => {
                            target == dashboard.asset_node
                        }
                        _ => false,
                    }
                })
            })
        }
        Method::AddNode {
            node_id,
            properties_msgpack,
        } => keeps(node_id) && row_owned_by(properties_msgpack, &dashboard.owner),
        Method::RemoveNode { node_id } => ends(node_id),
        Method::AddEdge { target_id, .. } | Method::RemoveEdge { target_id, .. } => {
            *target_id == dashboard.asset_node
        }
        _ => false,
    }
}
