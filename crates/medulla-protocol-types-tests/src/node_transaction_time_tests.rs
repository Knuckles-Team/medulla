//! Tests of `medulla_protocol_types::mutation_batch`.

use medulla_protocol_types::mutation_batch::*;
use medulla_protocol_types::protocol::Method;
use medulla_query_types::wire::BatchOperation;
use serde_json::json;
use serde_json::Value;
use std::borrow::Cow;

fn add(properties: Value) -> Method {
    Method::AddNode {
        node_id: "n".into(),
        properties_msgpack: rmp_serde::to_vec_named(&properties).unwrap(),
    }
}

fn bytes(method: &Method) -> Vec<u8> {
    rmp_serde::to_vec_named(method).unwrap()
}

/// Two attempts that differ only in the engine's stamp have one content, and the key order
/// of the caller's properties is unchanged.
// spec: MEDULLA-DURABLE-KERNEL-R078.1
#[test]
fn the_content_of_a_node_write_has_no_transaction_time() {
    let plain = add(json!({"zeta": 1, "type": "Doc", "alpha": 2}));
    for stamped in [
        add(json!({"zeta": 1, "type": "Doc", "alpha": 2, "tx_from": 7})),
        add(json!({"tx_from": 9, "zeta": 1, "type": "Doc", "alpha": 2})),
    ] {
        let content = without_node_transaction_time(&stamped).unwrap();
        assert_eq!(bytes(&content), bytes(&plain));
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R078.1
#[test]
fn a_write_without_transaction_time_keeps_its_exact_bytes() {
    let plain = add(json!({"type": "Doc"}));
    assert!(matches!(
        without_node_transaction_time(&plain).unwrap(),
        Cow::Borrowed(_)
    ));
    let mention = add(json!({"type": "Doc", "note": "tx_from"}));
    assert!(matches!(
        without_node_transaction_time(&mention).unwrap(),
        Cow::Borrowed(_)
    ));
    let broken = Method::AddNode {
        node_id: "n".into(),
        properties_msgpack: b"\xc1tx_from".to_vec(),
    };
    assert!(matches!(
        without_node_transaction_time(&broken).unwrap(),
        Cow::Borrowed(_)
    ));
}

/// In a batch only node writes lose the key: an edge's `tx_from` is part of its content.
// spec: MEDULLA-DURABLE-KERNEL-R078.1
#[test]
fn a_batch_loses_the_transaction_time_of_its_nodes_only() {
    let batch = |node: Value| Method::BatchUpdate {
        operations_msgpack: rmp_serde::to_vec_named(&json!([
            {"op": "upsert_node", "id": "a", "properties": node},
            {"op": "add_edge", "source": "a", "target": "b", "properties": {"tx_from": 5}},
        ]))
        .unwrap(),
    };
    let stamped = batch(json!({"type": "Doc", "tx_from": 7}));
    let content = without_node_transaction_time(&stamped).unwrap();
    assert_eq!(bytes(&content), bytes(&batch(json!({"type": "Doc"}))));
}

// spec: MEDULLA-DURABLE-KERNEL-R078.1
#[test]
fn a_node_write_naming_transaction_time_is_found_on_every_carrier() {
    let blob = |value: Value| rmp_serde::to_vec_named(&value).unwrap();
    let named = |method: Method| named_transaction_time(&method).unwrap();
    assert_eq!(named(add(json!({"tx_from": 1}))), Some(NODE_TX_FROM));
    assert_eq!(named(add(json!({"tx_to": 1}))), Some(NODE_TX_TO));
    assert_eq!(named(add(json!({"valid_from": 1, "note": "tx_to"}))), None);
    assert_eq!(
        named(Method::CompareAndSetNodeFields {
            node_id: "n".into(),
            conditions_msgpack: blob(json!({"tx_from": 1})),
            updates_msgpack: blob(json!({"state": "done"})),
        }),
        None,
        "a condition reads the stamp, it does not write it"
    );
    assert_eq!(
        named(Method::Batch {
            operations: vec![BatchOperation::ClaimNext {
                label: "Task".into(),
                updates_msgpack: blob(json!({"tx_to": 1})),
            }],
        }),
        Some(NODE_TX_TO)
    );
    let edge_only = json!([
        {"op": "add_node", "id": "a", "properties": {}},
        {"op": "add_edge", "source": "a", "target": "a", "properties": {"tx_from": 5}},
    ]);
    assert_eq!(
        named(Method::BatchUpdate {
            operations_msgpack: blob(edge_only)
        }),
        None
    );
    let node = json!([{"op": "upsert_node", "id": "a", "properties": {"tx_from": 5}}]);
    assert_eq!(
        named(Method::BatchUpdate {
            operations_msgpack: blob(node)
        }),
        Some(NODE_TX_FROM)
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R078.1
#[test]
fn the_walk_names_each_written_node() {
    let mut seen = Vec::new();
    let method = Method::BatchUpdate {
        operations_msgpack: rmp_serde::to_vec_named(&json!([
            {"op": "add_node", "id": "a", "properties": {}},
            {"op": "upsert_node", "id": "b"},
            {"op": "remove_node", "id": "c"},
        ]))
        .unwrap(),
    };
    let unchanged = edit_node_writes(&method, &mut |target, _| {
        seen.push((target.node_id.map(str::to_owned), target.upsert));
        false
    })
    .unwrap();
    assert!(unchanged.is_none());
    assert_eq!(
        seen,
        [(Some("a".to_owned()), false), (Some("b".to_owned()), true)]
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R078.1
#[test]
fn a_write_planned_from_stored_rows_leaves_the_transaction_time_to_the_commit() {
    let planned = Method::BatchUpdate {
        operations_msgpack: rmp_serde::to_vec_named(&json!([
            {"op": "upsert_node", "id": "a", "properties": {"v": 2, "tx_from": 5, "tx_to": 9}},
            {"op": "add_edge", "source": "a", "target": "b", "properties": {"tx_from": 5}},
        ]))
        .unwrap(),
    };
    let Method::BatchUpdate { operations_msgpack } = planned_from_stored_rows(planned).unwrap()
    else {
        panic!("a batch stays a batch");
    };
    let operations = medulla_types::msgpack::decode_property_value(&operations_msgpack).unwrap();
    assert_eq!(operations[0]["properties"], json!({"v": 2}));
    assert_eq!(operations[1]["properties"], json!({"tx_from": 5}));
}
