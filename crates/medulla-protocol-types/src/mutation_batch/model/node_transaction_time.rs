//! The engine-assigned transaction time inside a node write (MEDULLA-DURABLE-KERNEL-R078.1).
//!
//! `tx_from` is not caller content: the engine writes it into the property map of a node a
//! served write creates or replaces. Two attempts of one operation therefore carry two values,
//! so every fingerprint of a node write is taken without it. One walk over the node writes of a
//! method serves the stamp, the refusal of a caller's own value, and that exclusion.

use std::borrow::Cow;

use medulla_query_types::wire::BatchOperation;
use medulla_types::msgpack::{decode_bounded, decode_property_object, MsgpackLimits};
use serde_json::{Map, Value};

use crate::protocol::Method;

/// The property holding when a node was recorded, in engine epoch milliseconds.
pub const NODE_TX_FROM: &str = "tx_from";
/// The property holding when a node stopped being believed.
pub const NODE_TX_TO: &str = "tx_to";

/// The bounds `BatchUpdate` operations decode under where they are applied.
const BATCH_LIMITS: MsgpackLimits = MsgpackLimits::new(32 * 1024 * 1024, 500_000, 64);

/// The batch operation that merges its properties over the stored row.
const UPSERT_NODE: &str = "upsert_node";

/// One node a method creates or replaces.
#[derive(Debug, Clone, Copy)]
pub struct NodeWriteTarget<'a> {
    /// The node id; `None` for a batch operation that names none, which the apply refuses.
    pub node_id: Option<&'a str>,
    /// Whether the properties merge over the stored row instead of replacing it.
    pub upsert: bool,
}

/// Run `edit` on the property map of every node `method` creates or replaces: `AddNode`,
/// `CreateNodeIfAbsent`, the `add_node` and `upsert_node` operations of a `BatchUpdate`, and the
/// creates of a `Batch`. `edit` answers whether it changed the map.
///
/// `Ok(None)` when nothing changed, so an untouched write keeps its exact bytes. Properties that
/// do not decode are left as they are: the apply refuses them.
pub fn edit_node_writes(
    method: &Method,
    edit: &mut dyn FnMut(NodeWriteTarget<'_>, &mut Map<String, Value>) -> bool,
) -> Result<Option<Method>, String> {
    match method {
        Method::AddNode {
            node_id,
            properties_msgpack,
        } => Ok(
            edit_blob(node_id, properties_msgpack, edit)?.map(|properties_msgpack| {
                Method::AddNode {
                    node_id: node_id.clone(),
                    properties_msgpack,
                }
            }),
        ),
        Method::CreateNodeIfAbsent {
            node_id,
            properties_msgpack,
        } => Ok(
            edit_blob(node_id, properties_msgpack, edit)?.map(|properties_msgpack| {
                Method::CreateNodeIfAbsent {
                    node_id: node_id.clone(),
                    properties_msgpack,
                }
            }),
        ),
        Method::BatchUpdate { operations_msgpack } => {
            Ok(edit_batch_update(operations_msgpack, edit)?
                .map(|operations_msgpack| Method::BatchUpdate { operations_msgpack }))
        }
        Method::Batch { operations } => {
            Ok(edit_batch(operations, edit)?.map(|operations| Method::Batch { operations }))
        }
        _ => Ok(None),
    }
}

/// `method` without the transaction time of the nodes it writes: the content every fingerprint
/// of a node write covers. The key order of the remaining properties is kept.
pub fn without_node_transaction_time(method: &Method) -> Result<Cow<'_, Method>, String> {
    if !mentions_node_tx_from(method) {
        return Ok(Cow::Borrowed(method));
    }
    let stripped = edit_node_writes(method, &mut |_, properties| {
        let before = properties.len();
        properties.retain(|key, _| key != NODE_TX_FROM);
        properties.len() != before
    })?;
    Ok(stripped.map_or(Cow::Borrowed(method), Cow::Owned))
}

/// A write the engine planned from stored rows, without the transaction time those rows carry:
/// the commit assigns its own, as for a caller's write.
pub fn planned_from_stored_rows(method: Method) -> Result<Method, String> {
    if named_transaction_time(&method)?.is_none() {
        return Ok(method);
    }
    let stripped = edit_node_writes(&method, &mut |_, properties| {
        let before = properties.len();
        properties.retain(|key, _| key != NODE_TX_FROM && key != NODE_TX_TO);
        properties.len() != before
    })?;
    Ok(stripped.unwrap_or(method))
}

/// Whether `blob` can hold `key`. A scan, not a decode: most blobs answer `false` here and are
/// never decoded.
fn mentions(blob: &[u8], key: &str) -> bool {
    blob.windows(key.len())
        .any(|window| window == key.as_bytes())
}

/// The transaction-time key the properties of a node write name, if any: the nodes
/// [`edit_node_writes`] walks, and the field updates of `CompareAndSetNodeFields` and
/// `ClaimNext`, alone or inside a `Batch`.
pub fn named_transaction_time(method: &Method) -> Result<Option<&'static str>, String> {
    match method {
        Method::CompareAndSetNodeFields {
            updates_msgpack, ..
        }
        | Method::ClaimNext {
            updates_msgpack, ..
        } => Ok(named_in_blob(updates_msgpack)),
        Method::AddNode {
            properties_msgpack, ..
        }
        | Method::CreateNodeIfAbsent {
            properties_msgpack, ..
        } => Ok(named_in_blob(properties_msgpack)),
        Method::Batch { operations } => {
            Ok(operations.iter().find_map(|operation| match operation {
                BatchOperation::CreateNodeIfAbsent {
                    properties_msgpack: blob,
                    ..
                }
                | BatchOperation::CompareAndSetNodeFields {
                    updates_msgpack: blob,
                    ..
                }
                | BatchOperation::ClaimNext {
                    updates_msgpack: blob,
                    ..
                } => named_in_blob(blob),
                BatchOperation::Reinforce { .. } | BatchOperation::GetNodeProperties { .. } => None,
            }))
        }
        Method::BatchUpdate { operations_msgpack }
            if mentions(operations_msgpack, NODE_TX_FROM)
                || mentions(operations_msgpack, NODE_TX_TO) =>
        {
            let mut named = None;
            edit_node_writes(method, &mut |_, properties| {
                named = named.or_else(|| named_in(properties));
                false
            })?;
            Ok(named)
        }
        _ => Ok(None),
    }
}

fn named_in_blob(blob: &[u8]) -> Option<&'static str> {
    if !mentions(blob, NODE_TX_FROM) && !mentions(blob, NODE_TX_TO) {
        return None;
    }
    decode_property_object(blob)
        .ok()
        .and_then(|properties| named_in(&properties))
}

fn named_in(properties: &Map<String, Value>) -> Option<&'static str> {
    [NODE_TX_FROM, NODE_TX_TO]
        .into_iter()
        .find(|key| properties.contains_key(*key))
}

/// Whether the bytes of a node write can hold the `tx_from` key.
fn mentions_node_tx_from(method: &Method) -> bool {
    let mentions = |blob: &[u8]| mentions(blob, NODE_TX_FROM);
    match method {
        Method::AddNode {
            properties_msgpack, ..
        }
        | Method::CreateNodeIfAbsent {
            properties_msgpack, ..
        } => mentions(properties_msgpack),
        Method::BatchUpdate { operations_msgpack } => mentions(operations_msgpack),
        Method::Batch { operations } => operations.iter().any(|operation| {
            matches!(
                operation,
                BatchOperation::CreateNodeIfAbsent { properties_msgpack, .. }
                    if mentions(properties_msgpack)
            )
        }),
        _ => false,
    }
}

fn encode<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, String> {
    rmp_serde::to_vec_named(value)
        .map_err(|error| format!("INVALID_ARGUMENT: node properties re-encode failed: {error}"))
}

fn edit_blob(
    node_id: &str,
    blob: &[u8],
    edit: &mut dyn FnMut(NodeWriteTarget<'_>, &mut Map<String, Value>) -> bool,
) -> Result<Option<Vec<u8>>, String> {
    let Ok(mut properties) = decode_property_object(blob) else {
        return Ok(None);
    };
    let target = NodeWriteTarget {
        node_id: Some(node_id),
        upsert: false,
    };
    if !edit(target, &mut properties) {
        return Ok(None);
    }
    encode(&properties).map(Some)
}

fn edit_batch_update(
    operations_msgpack: &[u8],
    edit: &mut dyn FnMut(NodeWriteTarget<'_>, &mut Map<String, Value>) -> bool,
) -> Result<Option<Vec<u8>>, String> {
    let Ok(mut operations) = decode_bounded::<Vec<Value>>(operations_msgpack, BATCH_LIMITS) else {
        return Ok(None);
    };
    let mut changed = false;
    for operation in &mut operations {
        changed |= edit_batch_update_operation(operation, edit);
    }
    if !changed {
        return Ok(None);
    }
    encode(&operations).map(Some)
}

/// Edit one operation; an operation that writes no node, or whose `properties` is not an
/// object, is left for the apply.
fn edit_batch_update_operation(
    operation: &mut Value,
    edit: &mut dyn FnMut(NodeWriteTarget<'_>, &mut Map<String, Value>) -> bool,
) -> bool {
    let upsert = match operation.get("op").and_then(Value::as_str) {
        Some("add_node") => false,
        Some(UPSERT_NODE) => true,
        _ => return false,
    };
    let node_id = operation
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let mut properties = match operation.get("properties") {
        None => Map::new(),
        Some(Value::Object(named)) => named.clone(),
        Some(_) => return false,
    };
    let target = NodeWriteTarget {
        node_id: node_id.as_deref(),
        upsert,
    };
    if !edit(target, &mut properties) {
        return false;
    }
    if let Some(object) = operation.as_object_mut() {
        object.insert("properties".to_owned(), Value::Object(properties));
    }
    true
}

fn edit_batch(
    operations: &[BatchOperation],
    edit: &mut dyn FnMut(NodeWriteTarget<'_>, &mut Map<String, Value>) -> bool,
) -> Result<Option<Vec<BatchOperation>>, String> {
    let mut edited = operations.to_vec();
    let mut changed = false;
    for operation in &mut edited {
        let BatchOperation::CreateNodeIfAbsent {
            node_id,
            properties_msgpack,
        } = operation
        else {
            continue;
        };
        if let Some(blob) = edit_blob(node_id, properties_msgpack, edit)? {
            *properties_msgpack = blob;
            changed = true;
        }
    }
    Ok(changed.then_some(edited))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        let operations =
            medulla_types::msgpack::decode_property_value(&operations_msgpack).unwrap();
        assert_eq!(operations[0]["properties"], json!({"v": 2}));
        assert_eq!(operations[1]["properties"], json!({"tx_from": 5}));
    }
}
