use super::sealed_rows::edge_end_exists;
use super::*;
use medulla_mutation_types::governance_record::RecordWrites;
use medulla_storage::ScopedOwnerTableMut;

/// `Method::CompareAndSetNodeFields` row effect.  Evaluates and merges the CAS
/// against the durable pre-image inside the held transaction; persisting
/// `updates_msgpack` by itself discarded every untouched property and could
/// diverge from GraphCore.  A missing node is a silent no-op, as before.
pub fn apply_cas_node_fields_row(
    graph: &str,
    node_id: &str,
    conditions_msgpack: &[u8],
    updates_msgpack: &[u8],
    nodes: &NodeRows<'_, '_>,
    transitions: &mut ScopedOwnerTableMut<'_, (&str, &str, u64), &[u8]>,
) -> Result<(), String> {
    let Some(current) = nodes.get(node_id)? else {
        return Ok(());
    };
    let mut props: serde_json::Map<String, serde_json::Value> = decode_durable(&current)?;
    let conditions: serde_json::Map<String, serde_json::Value> =
        decode_durable(conditions_msgpack)?;
    let updates: serde_json::Map<String, serde_json::Value> = decode_durable(updates_msgpack)?;
    let matches = conditions.iter().all(|(key, expected)| {
        props.get(key).cloned().unwrap_or(serde_json::Value::Null) == *expected
    });
    if matches {
        props.extend(updates);
        let bytes = rmp_serde::to_vec_named(&props).map_err(|e| e.to_string())?;
        nodes.insert(node_id, &bytes)?;
        open_items::note(transitions, graph, node_id, &props)?;
    }
    Ok(())
}

/// `Method::AddEdge` row effect: both endpoints must already be durable and may not be a
/// governance record unless the commit admits it, then the edge is appended at the next
/// ordinal for the pair.
pub fn apply_add_edge_row(
    source_id: &str,
    target_id: &str,
    properties_msgpack: &[u8],
    nodes: &NodeRows<'_, '_>,
    edges: &EdgeRows<'_, '_>,
    records: RecordWrites,
) -> Result<(), String> {
    let source_exists = edge_end_exists(source_id, nodes, records)?;
    let target_exists = edge_end_exists(target_id, nodes, records)?;
    if !source_exists || !target_exists {
        return Err(format!(
            "INVALID_ARGUMENT: AddEdge requires durable endpoints: source '{}' present={}, target '{}' present={}",
            source_id, source_exists, target_id, target_exists
        ));
    }
    let ordinal = edges.next_ordinal(source_id, target_id)?;
    edges.insert((source_id, target_id, ordinal), properties_msgpack)
}

/// Prove that the ordinal of the next edge follows the edges between its two ends: after
/// `parallel_rows` of them, after one more, and after that one is gone again. It writes synthetic
/// rows into the private probe database of the caller.
#[doc(hidden)]
pub fn exact_performance_probe_edge_ordinal(
    database_path: &std::path::Path,
    parallel_rows: usize,
) -> Result<(u32, u32, u32), String> {
    if parallel_rows == 0 || parallel_rows > 100_000 {
        return Err("edge-ordinal probe scale is outside its bound".to_string());
    }
    let shard = Shard::open(database_path)?;
    let graph = "g37".to_string();
    let members = shard.graph_members(std::slice::from_ref(&graph))?;
    let (group, batches) = shard.admit_maintenance(&members, "probe/g37")?;
    let write = ShardWrite::open(&shard, &group, &members, &batches)?;
    let result = write.graph(&graph).and_then(|rows| {
        let (_, edges) = rows.rows(DurableCrypto::none())?;
        let edge = |ordinal| ("source", "target", ordinal);
        for ordinal in 0..parallel_rows as u32 {
            edges.insert(edge(ordinal), &[0x80])?;
        }
        let first = edges.next_ordinal("source", "target")?;
        edges.insert(edge(first), &[0x80])?;
        let second = edges.next_ordinal("source", "target")?;
        edges.remove(edge(first))?;
        Ok((first, second, edges.next_ordinal("source", "target")?))
    });
    let finished = write.finish();
    shard.mutations().abort_group(group)?;
    let result = result?;
    finished?;
    Ok(result)
}

/// `BatchOperation::AddNode`. An upsert keeps the properties it does not name.
pub struct BatchNodeRow<'a> {
    graph: &'a str,
    index: usize,
    id: &'a str,
    properties_msgpack: Vec<u8>,
    upsert: bool,
}

pub fn apply_batch_add_node_row(
    input: BatchNodeRow<'_>,
    nodes: &NodeRows<'_, '_>,
    transitions: &mut ScopedOwnerTableMut<'_, (&str, &str, u64), &[u8]>,
) -> Result<(), String> {
    let BatchNodeRow {
        graph,
        index,
        id,
        mut properties_msgpack,
        upsert,
    } = input;
    if upsert {
        if let Some(current) = nodes.get(id)? {
            properties_msgpack = medulla_graph_algos::algorithms::merge_batch_node_properties(
                &current,
                &properties_msgpack,
            )
            .map_err(|reason| {
                format!("BatchUpdate op[{index}] cannot upsert node '{id}': {reason}")
            })?;
        }
    }
    nodes.insert(id, &properties_msgpack)?;
    open_items::note_encoded(transitions, graph, id, &properties_msgpack)
}

/// `BatchOperation::AddEdge`.  Both endpoints must exist at this point in the
/// batch; an upsert first drops the existing pair.
pub struct BatchEdgeRow<'a> {
    index: usize,
    source: &'a str,
    target: &'a str,
    properties_msgpack: &'a [u8],
    upsert: bool,
}

pub fn apply_batch_add_edge_row(
    input: BatchEdgeRow<'_>,
    nodes: &NodeRows<'_, '_>,
    edges: &EdgeRows<'_, '_>,
    records: RecordWrites,
) -> Result<(), String> {
    let BatchEdgeRow {
        index,
        source,
        target,
        properties_msgpack,
        upsert,
    } = input;
    let source_exists = edge_end_exists(source, nodes, records)?;
    let target_exists = edge_end_exists(target, nodes, records)?;
    if !source_exists || !target_exists {
        return Err(format!(
            "INVALID_ARGUMENT: BatchUpdate op[{index}] edge endpoints must exist at that point in the batch"
        ));
    }
    if upsert {
        remove_durable_edge_pair(source, target, edges)?;
    }
    let ordinal = edges.next_ordinal(source, target)?;
    edges.insert((source, target, ordinal), properties_msgpack)
}

/// `BatchOperation::AddEmbedding`.
///
/// CONCEPT:MEDULLA-KG.compute.rank-dim-mismatch-guard (BUG-007): `semantic_store` is
/// a scratch decode written back durably ONLY after the whole batch loop returns
/// `Ok` (`if semantic_dirty { write_semantic_store(...) }` in the caller), and
/// that caller's caller drops the enclosing `WriteTransaction` without
/// committing on any `Err` -- so, exactly like the "node does not exist" check
/// here, a rejected write never partially lands durably.
pub fn apply_batch_add_embedding_row(
    index: usize,
    id: String,
    embedding: Vec<f32>,
    nodes: &NodeRows<'_, '_>,
    semantic_store: &mut medulla_semantic_index::semantic::SemanticStore,
) -> Result<(), String> {
    if !nodes.holds(&id)? {
        return Err(format!(
            "BatchUpdate op[{index}] embedding node '{id}' does not exist"
        ));
    }
    semantic_store
        .add_embedding(id, embedding)
        .map_err(|error| format!("BatchUpdate op[{index}] {error}"))?;
    Ok(())
}

/// Apply a decoded `BatchUpdate` op-list as row writes.
/// `BatchOperation::AddNode`.  An upsert merges over the durable pre-image
/// first; a plain add replaces the row outright.
pub fn apply_batch_rows(
    graph: &str,
    operations_msgpack: &[u8],
    nodes: &NodeRows<'_, '_>,
    transitions: &mut ScopedOwnerTableMut<'_, (&str, &str, u64), &[u8]>,
    edges: &EdgeRows<'_, '_>,
    semantic: &mut ScopedOwnerTableMut<'_, &str, &[u8]>,
    crypto: DurableCrypto<'_>,
    records: RecordWrites,
) -> Result<(), String> {
    use medulla_graph_algos::algorithms::BatchOperation;

    // The compute crate owns the public schema. Decode it here too instead of
    // maintaining a second set of field aliases at the durability boundary.
    // Any error aborts the enclosing redb transaction: never acknowledge an
    // opaque or partially applied batch.
    let operations = medulla_graph_algos::algorithms::decode_batch_operations(operations_msgpack)?;
    let has_semantic_operations = operations.iter().any(|operation| {
        matches!(
            operation,
            BatchOperation::RemoveNode { .. }
                | BatchOperation::AddEmbedding { .. }
                | BatchOperation::DeclareEmbeddingSpace { .. }
        )
    });
    // Load the graph's vector store at most once. A large embedding batch must not
    // repeatedly deserialize and reserialize the whole semantic blob per element.
    let mut semantic_store = has_semantic_operations
        .then(|| read_semantic_store(semantic, graph, crypto))
        .transpose()?
        .flatten()
        .unwrap_or_default();
    let mut semantic_dirty = false;
    for (index, operation) in operations.into_iter().enumerate() {
        match operation {
            BatchOperation::AddNode {
                id,
                properties_msgpack,
                upsert,
            } => {
                apply_batch_add_node_row(
                    BatchNodeRow {
                        graph,
                        index,
                        id: id.as_str(),
                        properties_msgpack,
                        upsert,
                    },
                    nodes,
                    transitions,
                )?;
            }
            BatchOperation::RemoveNode { id } => {
                remove_durable_node_rows(graph, &id, nodes, transitions, edges)?;
                semantic_dirty |= semantic_store.remove_embedding(&id);
            }
            BatchOperation::AddEdge {
                source,
                target,
                properties_msgpack,
                upsert,
            } => {
                apply_batch_add_edge_row(
                    BatchEdgeRow {
                        index,
                        source: source.as_str(),
                        target: target.as_str(),
                        properties_msgpack: &properties_msgpack,
                        upsert,
                    },
                    nodes,
                    edges,
                    records,
                )?;
            }
            BatchOperation::RemoveEdge {
                source,
                target,
                relationship,
            } => {
                for end in [&source, &target] {
                    edge_end_exists(end, nodes, records)?;
                }
                remove_durable_edge_scoped(&source, &target, relationship.as_deref(), edges)?;
            }
            BatchOperation::AddEmbedding { id, embedding } => {
                apply_batch_add_embedding_row(index, id, embedding, nodes, &mut semantic_store)?;
                semantic_dirty = true;
            }
            BatchOperation::DeclareEmbeddingSpace { space } => {
                semantic_store.declare_space(space)?;
                semantic_dirty = true;
            }
        }
    }
    if semantic_dirty {
        write_semantic_store(semantic, graph, &semantic_store, crypto)?;
    }
    Ok(())
}
