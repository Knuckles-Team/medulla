//! The promotion of a classification claim through the write gateway: both of its writes are
//! stored, or none (MEDULLA-TYPED-PACKS-R652.3).

use super::*;
use medulla_kernel::kernel::dispatch_support::{with_marked_row_work, MarkedRowWork};
use medulla_query_types::wire::BatchOperation;
use medulla_server_graph::dispatch::graph_pipeline::dispatch_graph_op;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;
use serde_json::{json, Value};

const GRAPH: &str = "agent:worker1";

fn set(node: &str, read: Value, updates: Value) -> BatchOperation {
    BatchOperation::CompareAndSetNodeFields {
        node_id: node.into(),
        conditions_msgpack: node_props(read),
        updates_msgpack: node_props(updates),
    }
}

/// The commit of a promotion whose review read `markings` on the asset.
fn promotion(claim: &str, markings: Value, after: Value) -> Method {
    Method::Batch {
        operations: vec![
            set(
                claim,
                json!({"state": "proposed"}),
                json!({"state": "promoted"}),
            ),
            set(
                "asset",
                json!({"_markings": markings}),
                json!({"_markings": after}),
            ),
        ],
    }
}

// spec: MEDULLA-TYPED-PACKS-R652.3
#[tokio::test]
async fn a_promotion_with_outdated_markings_stores_neither_the_state_nor_the_marking() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = multi_tenant_state().await;
    let marking = || json!({"type": "Marking"});
    let rows = [
        ("marking:pii", marking()),
        ("marking:secret", marking()),
        ("first", json!({"type": "Claim", "state": "proposed"})),
        ("second", json!({"type": "Claim", "state": "proposed"})),
        ("asset", json!({"type": "Column"})),
    ];
    for (id, (node, row)) in (1..).zip(rows) {
        let write = Method::AddNode {
            node_id: node.into(),
            properties_msgpack: node_props(row),
        };
        assert_ok(&dispatch_on_heap(&state, request(id, GRAPH, Some("worker1"), write)).await);
    }
    let core = {
        let state = state.read().await;
        state.registry.get(GRAPH).unwrap().core.clone()
    };
    let stored = |node: &str, key: &str| {
        let row = core.get_node_properties(node).unwrap();
        medulla_types::msgpack::decode_property_value(&row).unwrap()[key].clone()
    };
    let promote = |id: u64, method: Method| {
        let state = state.clone();
        async move {
            let context = VerifiedRequestContext::verified_for_test_with_idempotency_key(
                "worker1",
                &format!("promotion-{id}"),
            );
            let commit = Box::pin(dispatch_graph_op(
                &state,
                GRAPH,
                id,
                Some("worker1"),
                &context,
                method,
            ));
            with_marked_row_work(MarkedRowWork::ClaimStamp, commit).await
        }
    };
    // Two reviews read the asset without a marking; the second commits after the first.
    assert_ok(&promote(10, promotion("first", Value::Null, json!(["pii"]))).await);
    assert_eq!(stored("asset", "_markings"), json!(["pii"]));
    let outdated = promote(11, promotion("second", Value::Null, json!(["secret"]))).await;
    let refusal = outdated.refusal_text().unwrap_or_default();
    assert!(
        refusal.contains("changed since they were read"),
        "{refusal}"
    );
    assert_eq!(stored("second", "state"), json!("proposed"));
    assert_eq!(stored("asset", "_markings"), json!(["pii"]));
}
