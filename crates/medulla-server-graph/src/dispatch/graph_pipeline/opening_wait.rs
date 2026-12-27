//! A call waits a short time for its own graph (MEDULLA-DURABLE-KERNEL-R086.12).

use super::*;
use medulla_server_api::opening_wait::{of_this_call, opening, Opening, OpeningWait};
use medulla_server_auth::access::graph_op_access_level;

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
    let op = GraphOpAccess {
        req_id: 0,
        caller,
        graph_name: graph,
        method,
        access: graph_op_access_level(method),
    };
    let (places, opened) = {
        let s = timed_read(state).await;
        if matches!(opening(&s, graph), Opening::Settled) || !caller_passes(&s, &op, false) {
            return;
        }
        (s.opening_places.clone(), s.graph_opened.clone())
    };
    let Some(_place) = wait.take_place(&places, tenant) else {
        return;
    };
    hop(|| run(&wait, state, graph, &opened)).await;
}

/// Refuse a request that writes `graph` while a staged commit holds its lane
/// (MEDULLA-FEDERATED-QUERY-R747.10). It holds nothing and has changed nothing here, so it may come
/// again. The rights are asked first: a caller without them gets the refusal of its rights later.
pub async fn refuse_during_import(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    caller: Option<&str>,
    method: &Method,
) -> Result<(), String> {
    // The stage of an import writes no graph, and its commit answers for itself. What a handler
    // sends to the engine again belongs to a request that has begun.
    if of_this_call().is_none()
        || matches!(
            method,
            Method::RdfStageChunk { .. } | Method::RdfStageCommit { .. }
        )
    {
        return Ok(());
    }
    let opens = medulla_server_api_knob_config::routed_write_coalescer::lane_opens_in(graph);
    let Some(opens) = opens else {
        return Ok(());
    };
    let op = GraphOpAccess {
        req_id: 0,
        caller,
        graph_name: graph,
        method,
        access: graph_op_access_level(method),
    };
    if !caller_passes(&*timed_read(state).await, &op, false) {
        return Ok(());
    }
    Err(format!(
        "{}: an import holds the write lane of this graph; nothing was written, try again after about {} s",
        medulla_types_contract::contract::ServerErrorCode::GraphImporting,
        opens.as_secs()
    ))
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
            let now = opening(&*timed_read(state).await, graph);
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
    medulla_server_api::request_scope::read_anew();
}
