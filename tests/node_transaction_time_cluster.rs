//! MEDULLA-DURABLE-KERNEL-R078.1: a replicated node write carries the transaction time the
//! leader assigned, so every replica stores the same bytes and none reads its own clock.
#![cfg(all(
    feature = "harness",
    feature = "security",
    feature = "finance",
    feature = "shacl"
))]

use std::time::Duration;

use crate::common;
use crate::finance_records_cluster::{
    last_log_index, leader, start_three_nodes, stop, wait_until, Shared, SECRET,
};
use crate::test_support;

use medulla_kernel::kernel::dispatch_support::with_engine_clock_frozen_at;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::{GraphType, Response};

const GRAPH: &str = "durable-kernel-r078-1";
const NODE: &str = "doc";

fn add_node(properties: serde_json::Value) -> Method {
    Method::AddNode {
        node_id: NODE.to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&properties).unwrap(),
    }
}

/// Send `method` to `state` as a fresh signed request under idempotency key `key`, with the
/// receiving node's engine clock stopped at `at`. The other nodes keep the wall clock.
async fn call_at(state: &Shared, id: u64, at: u64, key: &str, method: Method) -> Response {
    let nonce = format!("node-tx-{}-{id}", std::process::id());
    let request = common::signed_request_with_key(SECRET, id, GRAPH, method, &nonce, key);
    with_engine_clock_frozen_at(at, test_support::dispatch(state, request)).await
}

async fn stored(state: &Shared) -> Option<Vec<u8>> {
    let guard = state.read().await;
    guard.registry.get(GRAPH)?.core.get_node_properties(NODE)
}

fn tx_from(blob: &[u8]) -> Option<u64> {
    medulla_types::msgpack::decode_property_object(blob)
        .ok()?
        .get("tx_from")?
        .as_u64()
}

// spec: MEDULLA-DURABLE-KERNEL-R078.1
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_replica_stores_the_leaders_transaction_time() {
    common::configure_authority();
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (root, states, nodes) = start_three_nodes("node-tx-cluster").await;
    let leader_id = leader(&nodes).await;
    let leader_state = &states[(leader_id - 1) as usize];

    let created = test_support::dispatch(
        leader_state,
        test_support::request(
            SECRET,
            1,
            GRAPH,
            Method::CreateGraph {
                graph_name: GRAPH.to_string(),
                graph_type: GraphType::Global,
            },
        ),
    )
    .await;
    assert!(created.error.is_none(), "CreateGraph: {created:?}");

    // The leader's clock is stopped at a past instant, so a replica that read its own clock
    // would store another value.
    let at = medulla_kernel::kernel::dispatch_support::authoritative_now_ms() - 10_000;
    let write = add_node(serde_json::json!({"type": "Doc", "text": "one"}));
    let first = call_at(leader_state, 2, at, "write", write.clone()).await;
    assert!(first.error.is_none(), "{first:?}");
    let written = stored(leader_state).await.expect("the leader applied it");
    assert_eq!(tx_from(&written), Some(at));
    for state in &states {
        assert!(
            wait_until(Duration::from_secs(10), || async {
                stored(state).await.as_ref() == Some(&written)
            })
            .await,
            "every replica stores the leader's bytes: {:?}",
            stored(state).await
        );
    }

    // A retry of the same operation answers the first outcome and changes no replica.
    let retry = call_at(leader_state, 3, at + 5_000, "write", write).await;
    assert!(retry.error.is_none(), "{retry:?}");
    for state in &states {
        assert_eq!(stored(state).await.as_ref(), Some(&written));
    }

    // A caller's own transaction time is refused before anything is proposed.
    let before = last_log_index(&nodes[&leader_id]);
    let named = add_node(serde_json::json!({"type": "Doc", "tx_from": 1}));
    let refused = call_at(leader_state, 4, at, "named", named).await;
    assert_eq!(
        refused.error.as_deref(),
        Some("PARAMETER_INVALID"),
        "{refused:?}"
    );
    assert_eq!(last_log_index(&nodes[&leader_id]), before);
    for state in &states {
        assert_eq!(stored(state).await.as_ref(), Some(&written));
    }

    stop(nodes, &root).await;
}
