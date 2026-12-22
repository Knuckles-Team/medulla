//! One node of a merged view: the values that every graph states about it
//! (MEDULLA-FEDERATED-QUERY-R752.3).

use medulla_graph_core::inference_keys::{INFERRED_LINKS_KEY, INFERRED_TYPES_KEY};
use medulla_types::msgpack::{decode_property_value, RDF_MULTI_VALUE_KEY};
use serde_json::{Map, Value};

use super::{literal_cells, Binding};

/// `held` with every value `other` adds: a value both state is kept once, and a further value of
/// a predicate joins the first. Owner and time marks stay those of `held`. `None` when `other`
/// adds nothing.
pub(super) fn merged_node(held: &[u8], other: &[u8]) -> Option<Vec<u8>> {
    if held == other {
        return None;
    }
    let (Ok(Value::Object(before)), Ok(Value::Object(other))) =
        (decode_property_value(held), decode_property_value(other))
    else {
        return None;
    };
    let mut merged = before.clone();
    for (key, cell) in literal_cells(&other) {
        add_value(&mut merged, key, cell);
    }
    for key in ["type", "node_type"] {
        if let Some(class) = other.get(key) {
            add_type(&mut merged, class);
        }
    }
    for key in [INFERRED_TYPES_KEY, INFERRED_LINKS_KEY] {
        for entry in other
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            add_entry(&mut merged, key, entry);
        }
    }
    (merged != before).then(|| rmp_serde::to_vec_named(&Value::Object(merged)).ok())?
}

/// Add one literal value of `key`, unless the node states the same RDF term already.
fn add_value(node: &mut Map<String, Value>, key: &str, cell: &Value) {
    let Some(term) = Binding::from_cell(cell) else {
        return;
    };
    let stated = literal_cells(node)
        .any(|(held, cell)| held == key && Binding::from_cell(cell).as_ref() == Some(&term));
    if stated {
        return;
    }
    if !node.contains_key(key) {
        node.insert(key.to_string(), cell.clone());
        return;
    }
    let extras = node
        .entry(RDF_MULTI_VALUE_KEY)
        .or_insert_with(|| Value::Object(Map::new()));
    if let Value::Object(extras) = extras {
        add_entry(extras, key, cell);
    }
}

/// Add the class another graph types the node with, beside the class it has.
fn add_type(node: &mut Map<String, Value>, class: &Value) {
    match node.get("type").or_else(|| node.get("node_type")) {
        Some(held) if held == class => {}
        Some(_) => add_entry(node, INFERRED_TYPES_KEY, class),
        None => {
            node.insert("type".to_string(), class.clone());
        }
    }
}

/// Add `entry` to the list at `key`, once.
fn add_entry(node: &mut Map<String, Value>, key: &str, entry: &Value) {
    let list = node.entry(key).or_insert_with(|| Value::Array(Vec::new()));
    if let Value::Array(list) = list {
        if !list.contains(entry) {
            list.push(entry.clone());
        }
    }
}
