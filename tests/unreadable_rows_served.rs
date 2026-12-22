//! MEDULLA-DURABLE-KERNEL-R086.13: a write that meets a stored row it can not read changes
//! nothing, through the real `dispatch` shell over a redb-backed `ServerState`.

#![cfg(feature = "redb")]

use crate::common;
use crate::test_support;

use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_result_types::argument_map::{AifNode, ArgumentMap};

const SECRET: &str = "unreadable-rows-secret"; // sanitizer:ignore
const ENCRYPTION_KEY: &str = "unreadable-rows-encryption-key-0123456789";
const GRAPH: &str = "unreadable";

async fn send(state: &test_support::SharedState, id: u64, method: Method) -> Response {
    test_support::dispatch(state, test_support::request(SECRET, id, GRAPH, method)).await
}

async fn accept(state: &test_support::SharedState, id: u64, method: Method) {
    let response = send(state, id, method).await;
    assert!(response.error.is_none(), "{:?}", response.refusal_text());
}

/// Every stored row of the graph with its content.
async fn rows(
    state: &test_support::SharedState,
) -> std::collections::BTreeMap<String, Option<Vec<u8>>> {
    let core = state.read().await.registry.get(GRAPH).unwrap().core.clone();
    core.node_ids()
        .into_iter()
        .map(|id| {
            let row = core.get_node_properties(&id);
            (id, row)
        })
        .collect()
}

/// Damage the row `id`, see `write` refused without an effect, and see it pass when the damaged
/// row is gone.
async fn refused_until_removed(
    state: &test_support::SharedState,
    first: u64,
    (id, damaged): (&str, serde_json::Value),
    write: Method,
) {
    accept(
        state,
        first,
        Method::AddNode {
            node_id: id.into(),
            properties_msgpack: rmp_serde::to_vec_named(&damaged).unwrap(),
        },
    )
    .await;
    let before = rows(state).await;
    let refused = send(state, first + 1, write.clone()).await;
    assert_eq!(refused.error.as_deref(), Some("GRAPH_UNREADABLE"));
    assert!(!format!("{refused:?}").contains(id), "the row is not named");
    assert_eq!(rows(state).await, before);

    accept(state, first + 2, Method::RemoveNode { node_id: id.into() }).await;
    accept(state, first + 3, write).await;
}

// spec: MEDULLA-DURABLE-KERNEL-R086.13
#[tokio::test(flavor = "multi_thread")]
async fn a_write_never_takes_an_unreadable_row_for_an_absent_one() {
    let (_dir, _backend, state) = test_support::durable_graph_state(
        SECRET,
        ENCRYPTION_KEY,
        "unreadable-rows",
        common::current_isolation(),
        GRAPH,
    )
    .await;
    let map = |node: &str| Method::ArgumentMapPut {
        map_id: "m1".into(),
        map: ArgumentMap {
            nodes: vec![AifNode {
                node_id: node.into(),
                text: "a claim".into(),
                kind: "I".into(),
            }],
            edges: Vec::new(),
        },
    };
    accept(&state, 10, map("first")).await;
    refused_until_removed(
        &state,
        20,
        (
            "argument_map:m1",
            serde_json::json!({"type": "ArgumentMap", "map_id": "m1", "json": "{cut off"}),
        ),
        map("second"),
    )
    .await;

    #[cfg(feature = "broker")]
    {
        let publish = || Method::StreamPublish {
            stream: "s1".into(),
            payload: b"one".to_vec(),
            now_ms: 1,
        };
        accept(&state, 30, publish()).await;
        refused_until_removed(
            &state,
            40,
            (
                "broker:soff:s1",
                serde_json::json!({"type": "StreamOffset", "stream": "s1", "next_offset": "?"}),
            ),
            publish(),
        )
        .await;
    }
}
