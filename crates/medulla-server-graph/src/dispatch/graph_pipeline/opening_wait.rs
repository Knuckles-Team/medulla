//! A call waits a short time for its own graph (MEDULLA-DURABLE-KERNEL-R086.12).

use super::*;
use medulla_core::registry::MaterializationPhase;
use medulla_server_api::opening_wait::{of_this_call, OpeningWait};

/// How far the graph of a call is.
enum Opening {
    /// Complete, unknown, or not loadable: no wait changes the answer.
    Settled,
    /// Known to the catalog and not in memory.
    Closed,
    /// In memory without all of its rows.
    Loading,
}

fn opening(s: &ServerState, graph: &str) -> Opening {
    let registry = &s.registry;
    let failed = registry
        .materialization_manifest(graph)
        .is_some_and(|manifest| manifest.phase == MaterializationPhase::Failed);
    if failed
        || registry.get(graph).is_some()
        || !registry.exists(graph)
        || registry.unreadable(graph).is_some()
    {
        Opening::Settled
    } else if registry.is_resident(graph) {
        Opening::Loading
    } else {
        Opening::Closed
    }
}

/// Whether the caller passes the graph gate, so that a refused caller learns nothing from a wait
/// and takes no place.
fn caller_passes(s: &ServerState, caller: Option<&str>, graph: &str, method: &Method) -> bool {
    let access = graph_op_access_level(method);
    if check_known_caller(&s.isolation, 0, caller, graph, access, false).is_err() {
        return false;
    }
    let Some(record) = s.registry.catalog_record(graph) else {
        return false;
    };
    medulla_server_auth::access::admits_tenant_control_work_item(
        &s.isolation,
        caller,
        graph,
        method,
    ) || check_graph_access(
        &s.isolation,
        caller,
        graph,
        record.graph_type,
        record.owner.as_deref(),
        record.importing.as_deref(),
        access,
    )
    .is_ok()
}

/// Wait until `graph`, the graph of the running call, is completely in memory, for as long as the
/// call may wait. The caller holds no lane and no lock. Whatever the outcome, the call goes on:
/// a graph that is still not open refuses it with `PARTIAL_MATERIALIZATION` as before.
pub async fn wait_for_own_graph(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    caller: Option<&str>,
    tenant: &str,
    method: &Method,
) {
    let Some(wait) = of_this_call() else {
        return;
    };
    let (places, opened) = {
        let s = timed_read(state).await;
        if matches!(opening(&s, graph), Opening::Settled)
            || !caller_passes(&s, caller, graph, method)
        {
            return;
        }
        (s.opening_places.clone(), s.graph_opened.clone())
    };
    let Some(_place) = wait.take_place(&places, tenant) else {
        return;
    };
    hop(|| run(&wait, state, graph, &opened)).await;
}

async fn run(
    wait: &OpeningWait,
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    opened: &tokio::sync::Notify,
) {
    wait.bounded(async {
        loop {
            // Armed before the look at the graph, so a load that ends in between wakes the call.
            let mut wake = std::pin::pin!(opened.notified());
            wake.as_mut().enable();
            let now = opening(&timed_read(state).await, graph);
            match now {
                Opening::Settled => return,
                Opening::Loading => wake.await,
                Opening::Closed => {
                    if !lazy_open_graph(state, graph).await {
                        return;
                    }
                }
            }
        }
    })
    .await;
}
