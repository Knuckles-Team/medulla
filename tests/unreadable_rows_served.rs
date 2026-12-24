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

fn file_defect(source: &str, text: &str) -> Method {
    Method::FileDefect {
        request: medulla_source_types::lifecycle::FileDefectRequest {
            repo: "repo".into(),
            intake: medulla_source_types::lifecycle::DefectIntake::Direct,
            title: text.into(),
            severity: None,
            source_record_id: source.into(),
            observed_at: 1,
            text: text.into(),
        },
    }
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

/// A row that only carries the type of a defect stops no filing, and no filing changes it.
// spec: MEDULLA-DURABLE-KERNEL-R086.13
#[tokio::test(flavor = "multi_thread")]
async fn a_planted_defect_row_refuses_no_filing_and_is_never_overwritten() {
    let (_dir, _backend, state) = test_support::durable_graph_state(
        SECRET,
        ENCRYPTION_KEY,
        "planted-defect",
        common::current_isolation(),
        GRAPH,
    )
    .await;
    let planted = ["defect:repo/def-0001", "defect:repo/def-0003", "note"];
    for (id, node_id) in (10..).zip(planted) {
        accept(
            &state,
            id,
            Method::AddNode {
                node_id: node_id.into(),
                properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({
                    "type": "Defect"
                }))
                .unwrap(),
            },
        )
        .await;
    }
    let before = rows(&state).await;
    accept(&state, 20, file_defect("one", "the disk is full")).await;
    accept(&state, 21, file_defect("two", "the network is down")).await;
    accept(&state, 22, file_defect("three", "the disk is full")).await;
    // The trace of a failed run is stored with its defect.
    accept(
        &state,
        23,
        Method::AddNode {
            node_id: "trace-1".into(),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({
                "node_type": "RunTrace",
                "repo": "repo",
                "terminationReason": "step_budget",
            }))
            .unwrap(),
        },
    )
    .await;
    let after = rows(&state).await;
    let new: Vec<&str> = after
        .keys()
        .filter(|id| !before.contains_key(*id))
        .map(String::as_str)
        .collect();
    let expected = [
        "defect:repo/def-0002",
        "defect:repo/def-0004",
        "defect:repo/def-0005",
        "trace-1",
    ];
    assert_eq!(new, expected);
    for id in planted {
        assert_eq!(after[id], before[id]);
    }
}

/// The stored bytes of the row `id`, after memory let go of it.
async fn evicted(state: &test_support::SharedState, id: &str) -> Vec<u8> {
    let core = state.read().await.registry.get(GRAPH).unwrap().core.clone();
    core.evict_resident_nodes(&[id.to_string()]);
    assert!(!core.has_node(id));
    core.get_node_properties(id).expect("the store holds it")
}

/// A row that only the durable store holds is as taken as a row in memory.
// spec: MEDULLA-DURABLE-KERNEL-R086.13
#[tokio::test(flavor = "multi_thread")]
async fn a_row_that_left_memory_is_never_replaced_by_a_defect_or_a_delivery() {
    let (_dir, backend, state) = test_support::durable_graph_state(
        SECRET,
        ENCRYPTION_KEY,
        "evicted-ids",
        common::current_isolation(),
        GRAPH,
    )
    .await;
    test_support::install_read_through(&state, backend.clone()).await;
    let add = |id: &str, row: serde_json::Value| Method::AddNode {
        node_id: id.into(),
        properties_msgpack: rmp_serde::to_vec_named(&row).unwrap(),
    };
    let first = "defect:repo/def-0001";
    let damaged = serde_json::json!({"type": "Defect", "defect_record": "{cut off"});
    accept(&state, 10, add(first, damaged)).await;
    let before = evicted(&state, first).await;
    accept(&state, 11, file_defect("one", "the disk is full")).await;
    assert_eq!(evicted(&state, first).await, before);
    assert!(rows(&state).await.contains_key("defect:repo/def-0002"));

    // A delivery is opened in a codebase that takes proposals.
    let mode = medulla_source_types::lifecycle::ProjectModeSet {
        project: "repo".into(),
        mode: medulla_source_types::lifecycle::ProjectMode::Development,
        approval: None,
    };
    accept(&state, 12, Method::ProjectModeSet { request: mode }).await;

    let open = || Method::DeliveryOpen {
        request: medulla_source_types::delivery::DeliveryOpenRequest {
            repo: "repo".into(),
            slice_root: "ROW-1".into(),
            scope_rows: vec!["ROW-1".into()],
            dispatch_decision_id: "decision-1".into(),
            policy_version: "1".into(),
            origin: Default::default(),
            run_trace_id: "run-1".into(),
            evidence_digests: Vec::new(),
        },
    };
    accept(&state, 20, open()).await;
    let delivery = rows(&state)
        .await
        .into_keys()
        .find(|id| id.starts_with("delivery:"))
        .expect("the delivery is stored");
    // The open of the same delivery finds it after it left memory.
    let before = evicted(&state, &delivery).await;
    accept(&state, 21, open()).await;
    assert_eq!(evicted(&state, &delivery).await, before);

    let damaged = serde_json::json!({"type": "Delivery", "delivery_record": "{cut off"});
    accept(&state, 22, add(&delivery, damaged)).await;
    let before = evicted(&state, &delivery).await;
    let refused = send(&state, 23, open()).await;
    assert_eq!(refused.error.as_deref(), Some("GRAPH_UNREADABLE"));
    assert_eq!(evicted(&state, &delivery).await, before);
}
