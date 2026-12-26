//! Transaction time of a node write (MEDULLA-DURABLE-KERNEL-R078.1).
//!
//! The engine assigns a node's `tx_from`, at the boundary a caller's write enters through. The
//! paths that carry committed history (replay, replicated apply, restore, import) call nothing
//! here, so they keep the recorded value byte for byte.

use medulla_graph_core::graph::GraphCore;
use medulla_kernel::kernel::dispatch_support::{authoritative_now_ms, is_replicated_apply};
use medulla_protocol_types::mutation_batch::{
    edit_node_writes, named_transaction_time, NodeWriteTarget, NODE_TX_FROM, NODE_TX_TO,
};
use medulla_protocol_types::protocol::Method;
use serde_json::{Map, Value};

/// Refuse a caller's own transaction time, then stamp the engine's: `method` as a boundary with
/// no engine admission of its own hands it to the write, at `tx_now`.
pub fn admit_node_write(core: &GraphCore, method: Method, tx_now: u64) -> Result<Method, String> {
    refuse_caller_transaction_time(&method)?;
    let stamped = stamp_node_transaction_time(core, &method, tx_now)?;
    Ok(stamped.unwrap_or(method))
}

/// [`admit_node_write`] at the engine clock, for the in-process engine, which has no commit
/// envelope to take the time from.
pub fn admit_local_node_write(core: &GraphCore, method: Method) -> Result<Method, String> {
    admit_node_write(core, method, authoritative_now_ms())
}

/// MEDULLA-DURABLE-KERNEL-R078.1: refuse a caller's node write that names its own transaction
/// time. The engine assigns `tx_from`; a caller sets valid time only.
///
/// This belongs at the served boundary, before the engine writes any stamp of its own. A
/// replicated apply carries the stamp its leader wrote, so it is never refused.
pub fn refuse_caller_transaction_time(method: &Method) -> Result<(), String> {
    if is_replicated_apply() {
        return Ok(());
    }
    let Some(key) = named_transaction_time(method)? else {
        return Ok(());
    };
    medulla_kernel::metrics::process().tx_stamp_refused();
    Err(format!(
        "PARAMETER_INVALID: node properties name {key}, because transaction time is assigned by \
         the engine"
    ))
}

/// MEDULLA-DURABLE-KERNEL-R078.1: write `tx_from` = `tx_now` into every node `method` creates or
/// replaces. `None` when nothing was added.
///
/// A `tx_from` already present was recorded by the engine's own admission of this write
/// ([`refuse_caller_transaction_time`] ran before it) and is kept. A write that repeats a stored
/// sealed record keeps the record's transaction time, so it stays the no-op the sealed guard
/// allows.
pub fn stamp_node_transaction_time(
    core: &GraphCore,
    method: &Method,
    tx_now: u64,
) -> Result<Option<Method>, String> {
    edit_node_writes(method, &mut |target, properties| {
        if properties.contains_key(NODE_TX_FROM) {
            return false;
        }
        match repeated_sealed_record(core, target, properties) {
            Some(_) if target.upsert => false,
            Some(stored) => {
                let before = properties.len();
                for key in [NODE_TX_FROM, NODE_TX_TO] {
                    if let Some(value) = stored.get(key) {
                        properties.insert(key.to_owned(), value.clone());
                    }
                }
                properties.len() != before
            }
            None => {
                properties.insert(NODE_TX_FROM.to_owned(), Value::from(tx_now));
                true
            }
        }
    })
}

/// The stored sealed row `properties` would leave as it is, its transaction time aside.
fn repeated_sealed_record(
    core: &GraphCore,
    target: NodeWriteTarget<'_>,
    properties: &Map<String, Value>,
) -> Option<Map<String, Value>> {
    let blob = core.get_node_properties(target.node_id?)?;
    let stored = medulla_types::msgpack::decode_property_object(&blob).ok()?;
    medulla_mutation_types::sealed_record::sealed_record_class(&stored)?;
    let written = if target.upsert {
        let mut merged = stored.clone();
        merged.extend(properties.clone());
        merged
    } else {
        properties.clone()
    };
    let content = |row: &Map<String, Value>| {
        let mut row = row.clone();
        row.retain(|key, _| key != NODE_TX_FROM && key != NODE_TX_TO);
        row
    };
    (content(&written) == content(&stored)).then_some(stored)
}
