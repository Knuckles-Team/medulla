use super::store_prelude::*;
use super::*;
use medulla_mutation_types::mutation_scope::MutationOutboxRecord;
use medulla_protocol_types::change_envelope::ChangeEnvelopeRecord;
use medulla_protocol_types::mutation_batch::MutationBatchRecord;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types::protocol::MethodWriteFamily;
use medulla_protocol_types_result_contract::change_envelope::{ChangeCursor, ContentVersion};
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_semantic_index::declaration::VectorWriter;
use medulla_storage::ScopedOwnerTableMut;
use medulla_storage_recovery::object::fetch::CommitName;

/// Methods whose complete authoritative effect is represented by the NODES/EDGES/
/// LEDGER row transaction below.  Anything else must first be lowered by its
/// surface adapter; accepting it and letting `apply_method_rows`'s non-applicable arm
/// run would create a committed status with missing state.
pub fn supports_atomic_batch_rows(method: &Method) -> bool {
    matches!(
        (method.write_family(), method),
        (
            Some(MethodWriteFamily::WorkItemLease | MethodWriteFamily::WorkItemResource),
            _
        ) | (
            _,
            Method::AddNode { .. }
                | Method::CreateNodeIfAbsent { .. }
                | Method::RemoveNode { .. }
                | Method::CompareAndSetNodeFields { .. }
                | Method::AddEdge { .. }
                | Method::RemoveEdge { .. }
                | Method::BatchUpdate { .. }
                | Method::AddEmbedding { .. }
                | Method::DeclareEmbeddingSpace { .. }
                | Method::ClearGraph
                | Method::ClearLedger
                | Method::CreateGraph { .. }
                | Method::DeleteGraph { .. }
                | Method::SubmitWorkItem { .. }
                | Method::SubmitWorkItems { .. }
        )
    )
}

/// Persist one WorkItem row, as its next row revision.
///
/// Every native write of a WorkItem row goes through here, so this is the one
/// place the row's revision advances: `props` leaves carrying
/// `medulla_work_types_orchestration::work_item_read::WORK_ITEM_ROW_REVISION` one past the revision it
/// was read at (1 for a new row). `GetWorkItem`/`ListWorkItems` project it as
/// the caller-visible `version`.
///
/// MEDULLA-DURABLE-KERNEL-R028.2.1: a WorkItem row that is new or whose status changed also
/// appends one `WorkItemTransitionEntry` to `transitions`, keyed by the row's new
/// `lifecycle_revision`, in the same transaction. A write that keeps the status appends nothing.
pub fn write_work_item_props(
    nodes: &mut ScopedOwnerTableMut<'_, (&str, &str), &[u8]>,
    transitions: &mut ScopedOwnerTableMut<'_, (&str, &str, u64), &[u8]>,
    graph: &str,
    node_id: &str,
    props: &mut serde_json::Map<String, serde_json::Value>,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    use medulla_work_types_orchestration::native_control::WORK_ITEM_LIFECYCLE_REVISION;
    use medulla_work_types_orchestration::work_item_read::WORK_ITEM_ROW_REVISION;
    let revision = property_u64(props, WORK_ITEM_ROW_REVISION).saturating_add(1);
    props.insert(
        WORK_ITEM_ROW_REVISION.into(),
        serde_json::Value::from(revision),
    );
    // MEDULLA-DURABLE-KERNEL-R865: `lifecycle_revision` starts at 0 and rises by
    // one on every state transition, written in the transition's transaction.
    let prior_status = nodes
        .get((graph, node_id))
        .map_err(|e| e.to_string())?
        .map(|stored| {
            let bytes = crypto.unseal(stored.value())?;
            decode_durable::<serde_json::Map<String, serde_json::Value>>(&bytes)
                .map(|row| property_string(&row, "status").to_owned())
        })
        .transpose()?;
    let transitioned = prior_status
        .as_deref()
        .is_some_and(|prior| prior != property_string(props, "status"));
    let lifecycle =
        property_u64(props, WORK_ITEM_LIFECYCLE_REVISION).saturating_add(u64::from(transitioned));
    props.insert(
        WORK_ITEM_LIFECYCLE_REVISION.into(),
        serde_json::Value::from(lifecycle),
    );
    let bytes = rmp_serde::to_vec_named(props).map_err(|e| e.to_string())?;
    let sealed = crypto.seal_node(node_id, &bytes)?;
    nodes
        .insert((graph, node_id), sealed.as_ref())
        .map_err(|e| e.to_string())?;
    if prior_status.is_none() || transitioned {
        append_work_item_transition(transitions, graph, node_id, props, lifecycle, crypto)?;
    }
    open_items::note(transitions, graph, node_id, props)
}

/// Append the transition ledger entry of a WorkItem row's new or changed status. A row of
/// another node type (a control lease, a policy record) shares the writer but has no lifecycle
/// ledger, so it appends nothing, nor does a row with no status; a WorkItem row whose status
/// names no lifecycle state is a typed error and the write fails.
fn append_work_item_transition(
    transitions: &mut ScopedOwnerTableMut<'_, (&str, &str, u64), &[u8]>,
    graph: &str,
    node_id: &str,
    props: &serde_json::Map<String, serde_json::Value>,
    lifecycle_revision: u64,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    use medulla_work_types_orchestration::work_item_read::{
        WorkItemStatus, WorkItemTransitionEntry, WORK_ITEM_ROW_REVISION,
    };
    // A row that is not a WorkItem, or carries no status at all, has no lifecycle to record.
    if property_string(props, "node_type") != "WorkItem" || !props.contains_key("status") {
        return Ok(());
    }
    let status = property_string(props, "status");
    let state = WorkItemStatus::from_stored(status)
        .ok_or_else(|| format!("WorkItem status '{status}' names no lifecycle state"))?;
    let entry = WorkItemTransitionEntry {
        state,
        at_ms: (property_f64(props, "updated_at") * 1000.0).max(0.0) as u64,
        revision: property_u64(props, WORK_ITEM_ROW_REVISION),
    };
    let bytes = rmp_serde::to_vec_named(&entry).map_err(|e| e.to_string())?;
    let sealed = crypto.seal(&bytes);
    transitions
        .insert((graph, node_id, lifecycle_revision), sealed.as_ref())
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Read and decode one encrypted durable row while preserving each table's
/// typed key and decoder.  A missing table is the same as a missing row: older
/// stores may not have introduced every table yet, so callers must see a
/// typed absence rather than a schema error.
/// Read one scope-prefixed owner row of one graph, unsealed and decoded.
///
/// The read half of the shard's own rows. Every table it serves leads its key
/// with the graph name, so the bound is the capability's scope rather than the
/// key the caller passes: a reader for one graph cannot address another's rows
/// in the file they share.
pub fn read_typed_graph_row<K, T, Decode>(
    shard: &Shard,
    graph_fname: &str,
    table_definition: TableDefinition<'static, K, &[u8]>,
    key: K::SelfType<'_>,
    crypto: DurableCrypto<'_>,
    decode: Decode,
) -> Result<Option<T>, String>
where
    K: redb::Key + 'static,
    for<'k> K::SelfType<'k>: medulla_storage::OwnerRowScope,
    Decode: FnOnce(&[u8]) -> Result<T, String>,
{
    let handle = shard.graph(graph_fname)?;
    let read = shard.read(&handle)?;
    read.scoped_owner_table(table_definition)?
        .get(key)?
        .map(|value| {
            let bytes = crypto.unseal(value.value())?;
            decode(&bytes)
        })
        .transpose()
}

/// Read one durable batch receipt of one graph.
///
/// The receipt is the kernel's `ledger_batches` row now, not a shard table, so
/// the route binding this used to re-check by decoding is enforced before the
/// read: `Shard::graph` binds the scope derived from `graph_fname`, and a
/// `ScopedRead` on that scope can only see that scope's receipts.
pub fn read_mutation_batch_for_graph(
    shard: &Shard,
    graph_fname: &str,
    batch_id: &str,
) -> Result<Option<MutationBatchRecord>, String> {
    let handle = shard.graph(graph_fname)?;
    medulla_transaction::read_ledger(&shard.read(&handle)?, batch_id)
}

/// Whether the graph of this store got to `version` by the commit `published` of an object root:
/// the same commit under its own id, the one this store applied from the root, or the rows the
/// root begins with. The version alone does not tell, because another engine counts from the same
/// one.
pub fn holds_published_commit(
    shard: &Shard,
    graph_fname: &str,
    version: u64,
    published: &CommitName,
) -> Result<bool, String> {
    use super::shard::batch::{replayed_batch_id, restored_batch_id};
    let handle = shard.graph(graph_fname)?;
    let read = shard.read(&handle)?;
    let at_version =
        |own: &MutationBatchRecord| own.committed_version.graph_target() == Some(version);
    if let Some(own) = medulla_transaction::read_ledger(&read, &published.batch_id)? {
        return Ok(at_version(&own) && own.committed_at_ms == published.committed_at_ms);
    }
    for prefix in [
        replayed_batch_id(graph_fname, &published.batch_id),
        restored_batch_id(graph_fname, published),
    ] {
        let applied = medulla_transaction::read_batches_under(&read, &prefix)?;
        if applied.iter().any(at_version) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The commit that left the graph at `version`, for the root that begins there.
pub fn read_commit_at(
    shard: &Shard,
    graph_fname: &str,
    version: u64,
) -> Result<CommitName, String> {
    use medulla_mutation_types::mutation_scope::CommittedVersion;
    let handle = shard.graph(graph_fname)?;
    let found = medulla_transaction::find_batch(&shard.read(&handle)?, |own| {
        matches!(own.committed_version,
            CommittedVersion::Graph { source, target } if target == version && source < target)
    })?;
    found.as_ref().map(CommitName::of).ok_or_else(|| {
        format!("graph {graph_fname} has no record of the commit that left it at version {version}")
    })
}

pub fn read_change_envelope(
    shard: &Shard,
    graph_fname: &str,
    envelope_id: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<ChangeEnvelopeRecord>, String> {
    read_typed_graph_row(
        shard,
        graph_fname,
        CHANGE_ENVELOPES,
        (graph_fname, envelope_id),
        crypto,
        decode_durable,
    )
}

pub fn read_content_version(
    shard: &Shard,
    tenant: &str,
    graph_fname: &str,
    object_id: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<ContentVersion>, String> {
    read_typed_graph_row(
        shard,
        graph_fname,
        CONTENT_VERSIONS,
        (graph_fname, tenant, object_id),
        crypto,
        decode_durable,
    )
}

pub fn read_change_cursor(
    shard: &Shard,
    tenant: &str,
    graph_fname: &str,
    source: &str,
    partition: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<ChangeCursor>, String> {
    read_typed_graph_row(
        shard,
        graph_fname,
        CHANGE_CURSORS,
        (graph_fname, tenant, source, partition),
        crypto,
        decode_durable,
    )
}

/// Every immutable outbox row of one batch, in ordinal order.
pub fn read_mutation_outbox(
    shard: &Shard,
    graph_fname: &str,
    batch_id: &str,
) -> Result<Vec<MutationOutboxRecord>, String> {
    let handle = shard.graph(graph_fname)?;
    medulla_transaction::read_outbox(&shard.read(&handle)?, batch_id)
}

/// The authoritative version of one graph.
///
/// One counter, one owner. The shard's `mutation_graph_version` table is
/// retired: the kernel's `ledger_versions` row for this graph's bound scope IS
/// the authoritative version, it is what `admit_batch` resolves inside the write
/// transaction, and it is what every admitted batch advances by exactly one.
/// Two counters over one file in one transaction is the dual authority
/// RF-RULING-004 forbids, which is why this is a rename of the reader and a
/// deletion of the table rather than a migration.
pub fn read_mutation_graph_version(shard: &Shard, graph_fname: &str) -> Result<u64, String> {
    let handle = shard.graph(graph_fname)?;
    medulla_transaction::version(&shard.read(&handle)?)
}

/// The durable name and type of a graph, from its graph catalog row; `None` when
/// the graph has no row.
pub fn read_graph_identity(
    shard: &Shard,
    graph: &str,
) -> Result<Option<(String, GraphType)>, String> {
    Ok(read_graph_meta_record(shard, graph)?.map(|record| (record.name, record.graph_type)))
}

/// The whole graph catalog row of a graph, with its recorded owner; `None` when the graph has
/// no row.
pub fn read_graph_meta_record(
    shard: &Shard,
    graph: &str,
) -> Result<Option<GraphMetaRecord>, String> {
    let read = shard.control_read()?;
    let meta = read
        .open_owner_table(GRAPH_META)
        .map_err(|error| error.to_string())?;
    let row = meta.get(graph).map_err(|error| error.to_string())?;
    row.map(|row| decode_meta_record(graph, row.value()))
        .transpose()
}

/// Durably write/overwrite a graph_meta identity row in its OWN transaction.
pub fn write_graph_meta(
    shard: &Shard,
    graph: &str,
    name: &str,
    graph_type: GraphType,
    owner: Option<&str>,
) -> Result<(), String> {
    {
        let read = shard.control_read()?;
        let meta = read
            .open_owner_table(GRAPH_META)
            .map_err(|e| e.to_string())?;
        if let Some(existing) = meta.get(graph).map_err(|e| e.to_string())? {
            let record = decode_meta_record(graph, existing.value())?;
            return same_graph(graph, &record, name, graph_type, owner);
        }
    }
    let incarnation_id = new_incarnation_id(graph);
    write_graph_meta_with_incarnation(shard, graph, name, graph_type, owner, &incarnation_id)
}

/// Whether the stored catalog row stands for the graph of that name, type and owner. Two owners
/// that are recorded and differ are two graphs, whatever their name: neither takes the place of
/// the other (MEDULLA-IDENTITY-R765.9).
fn same_graph(
    graph: &str,
    record: &GraphMetaRecord,
    name: &str,
    graph_type: GraphType,
    owner: Option<&str>,
) -> Result<(), String> {
    if record.name != name || record.graph_type != graph_type {
        return Err("graph metadata conflict".to_string());
    }
    match (record.owner.as_deref(), owner) {
        (Some(recorded), Some(named))
            if !medulla_types::tenant_identity::same_tenant(recorded, named) =>
        {
            Err(format!(
                "CONFLICT: this store holds graph {graph} of another owner; the graph is not \
                 replaced. Use an empty store directory, or remove the graph here first"
            ))
        }
        _ => Ok(()),
    }
}

/// Durably register an exact lifecycle incarnation. Repeating the same identity
/// is idempotent; attempting to overwrite a live same-name incarnation fails
/// closed so stale work cannot silently retarget itself.
pub fn write_graph_meta_with_incarnation(
    shard: &Shard,
    graph: &str,
    name: &str,
    graph_type: GraphType,
    owner: Option<&str>,
    incarnation_id: &str,
) -> Result<(), String> {
    let op_id = format!("graph_meta/{graph}/{incarnation_id}");
    write_meta_row(shard, graph, incarnation_id, &op_id, |existing| {
        if let Some(record) = existing {
            return if record.incarnation_id == incarnation_id {
                Ok(None)
            } else {
                Err("graph incarnation conflict".to_string())
            };
        }
        encode_meta_record(
            name,
            graph_type,
            incarnation_id,
            &medulla_graph_schema_sources::GraphSchemaSources::default(),
            None,
            owner,
        )
        .map(Some)
    })
}

/// Record a graph as another store records it: the row takes that store's incarnation, and its
/// owner where this store records none. A graph of another name, type or owner is refused.
pub fn adopt_graph_meta(
    shard: &Shard,
    graph: &str,
    name: &str,
    graph_type: GraphType,
    owner: Option<&str>,
    incarnation_id: &str,
) -> Result<(), String> {
    let op_id = format!(
        "graph_meta_adopt/{graph}/{incarnation_id}/{}",
        new_incarnation_id(graph)
    );
    write_meta_row(shard, graph, incarnation_id, &op_id, |existing| {
        let Some(record) = existing else {
            return encode_meta_record(
                name,
                graph_type,
                incarnation_id,
                &medulla_graph_schema_sources::GraphSchemaSources::default(),
                None,
                owner,
            )
            .map(Some);
        };
        same_graph(graph, &record, name, graph_type, owner)?;
        if record.incarnation_id == incarnation_id && (record.owner.is_some() || owner.is_none()) {
            return Ok(None);
        }
        encode_meta_record(
            name,
            graph_type,
            incarnation_id,
            &record.schema_sources,
            record.importing.as_deref(),
            record.owner.as_deref().or(owner),
        )
        .map(Some)
    })
}

/// Write one graph's catalog row in its own maintenance group: `encode` sees the stored row and
/// answers the row to store, or `None` to leave it as it is.
fn write_meta_row(
    shard: &Shard,
    graph: &str,
    incarnation_id: &str,
    op_id: &str,
    encode: impl FnOnce(Option<GraphMetaRecord>) -> Result<Option<Vec<u8>>, String>,
) -> Result<(), String> {
    reject_reserved_graph(graph)?;
    if incarnation_id.trim().is_empty() {
        return Err("graph incarnation id must not be empty".to_string());
    }
    let (group, batches) = shard.admit_maintenance(&[], op_id)?;
    let write = ShardWrite::open(shard, &group, &[], &batches)?;
    let result = (|| {
        let mut meta = write
            .control()
            .open_table(GRAPH_META)
            .map_err(|e| e.to_string())?;
        let existing = meta
            .get(graph)
            .map_err(|e| e.to_string())?
            .map(|value| decode_meta_record(graph, value.value()))
            .transpose()?;
        if let Some(encoded) = encode(existing)? {
            meta.insert(graph, encoded.as_slice())
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    let finished = write.finish();
    match (result, finished) {
        (Ok(()), Ok(())) => shard.commit_drain(group, &batches, 0),
        (Err(error), _) | (Ok(()), Err(error)) => {
            shard.mutations().abort_group(group)?;
            Err(error)
        }
    }
}

/// Point-read a single node's stored properties (read-through path).
pub fn read_one_node(
    shard: &Shard,
    graph: &str,
    node_id: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<Vec<u8>>, String> {
    Ok(read_nodes(shard, graph, &[node_id], crypto)?
        .pop()
        .flatten())
}

/// Point-read the stored properties of `node_ids`, in their order, against one MVCC snapshot.
/// Opening a snapshot proves the store and its scope again, which costs many times a read.
pub fn read_nodes(
    shard: &Shard,
    graph: &str,
    node_ids: &[&str],
    crypto: DurableCrypto<'_>,
) -> Result<Vec<Option<Vec<u8>>>, String> {
    let handle = shard.graph(graph)?;
    let read = shard.read(&handle)?;
    let nodes = read.scoped_owner_table(NODES).map_err(|e| e.to_string())?;
    node_ids
        .iter()
        .map(|node_id| {
            let row = nodes.get((graph, *node_id)).map_err(|e| e.to_string())?;
            let row = row.map(|row| crypto.unseal_node(graph, node_id, row.value()));
            Ok(row.transpose()?)
        })
        .collect()
}

/// Test a batch of node ids against one MVCC snapshot. Eviction needs presence,
/// not decrypted properties, so this avoids N transactions and N payload copies.
/// The returned vector is positionally aligned with `node_ids`.
pub fn durable_node_presence(
    shard: &Shard,
    graph: &str,
    node_ids: &[String],
) -> Result<Vec<bool>, String> {
    let handle = shard.graph(graph)?;
    let read = shard.read(&handle)?;
    let nodes = read
        .scoped_owner_table(NODES)
        .map_err(|error| error.to_string())?;
    let mut present = Vec::with_capacity(node_ids.len());
    for node_id in node_ids {
        present.push(
            nodes
                .get((graph, node_id.as_str()))
                .map_err(|error| error.to_string())?
                .is_some(),
        );
    }
    Ok(present)
}

pub fn read_semantic_store(
    semantic: &ScopedOwnerTableMut<'_, &str, &[u8]>,
    graph: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<medulla_semantic_index::semantic::SemanticStore>, String> {
    semantic
        .get(graph)
        .map_err(|error| error.to_string())?
        .map(|value| {
            let bytes = crypto.unseal(value.value())?;
            decode_vectors(&bytes)
        })
        .transpose()
}

/// Decode the stored vectors of one graph, or say that they can not be read.
pub fn decode_vectors(
    bytes: &[u8],
) -> Result<medulla_semantic_index::semantic::SemanticStore, String> {
    decode_durable(bytes).map_err(|_| medulla_semantic_index::unreadable::REFUSAL.to_string())
}

/// Encode the vectors of one graph; the refusal of a store over the limit says how much fits.
pub fn encode_vectors(
    store: &medulla_semantic_index::semantic::SemanticStore,
) -> Result<Vec<u8>, String> {
    if store.is_unreadable() {
        return Err(medulla_semantic_index::unreadable::REFUSAL.to_string());
    }
    encode_durable(store).map_err(|_| {
        format!(
            "ENGINE_RESOURCE_EXHAUSTED: the vectors of one graph may take {} MiB, about {} \
             numbers; nothing was written; put further vectors into another graph",
            super::MAX_DURABLE_MSGPACK_BYTES >> 20,
            super::MAX_DURABLE_MSGPACK_BYTES / 5
        )
    })
}

pub fn write_semantic_store(
    semantic: &mut ScopedOwnerTableMut<'_, &str, &[u8]>,
    graph: &str,
    store: &medulla_semantic_index::semantic::SemanticStore,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    let bytes = encode_vectors(store)?;
    let sealed = crypto.seal(&bytes);
    semantic
        .insert(graph, sealed.as_ref())
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Change the vectors of a graph; a declaration this makes carries the name of its `writer` and
/// the time (MEDULLA-FEDERATED-QUERY-R039.1.8).
pub fn changing_vectors(
    store: &mut medulla_semantic_index::semantic::SemanticStore,
    writer: Option<VectorWriter<'_>>,
    change: impl FnOnce(&mut medulla_semantic_index::semantic::SemanticStore) -> Result<(), String>,
) -> Result<(), String> {
    let before = store.declaration().cloned();
    change(store)?;
    if let Some(writer) = writer.filter(|_| store.declaration() != before.as_ref()) {
        store.name_declaration(writer);
    }
    Ok(())
}

pub fn upsert_durable_embedding(
    semantic: &mut ScopedOwnerTableMut<'_, &str, &[u8]>,
    graph: &str,
    node_id: &str,
    embedding: &[f32],
    writer: Option<VectorWriter<'_>>,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    let mut store = read_semantic_store(semantic, graph, crypto)?.unwrap_or_default();
    changing_vectors(&mut store, writer, |store| {
        store
            .add_embedding(node_id.to_string(), embedding.to_vec())
            .map_err(|error| error.to_string())
    })?;
    write_semantic_store(semantic, graph, &store, crypto)
}

/// MEDULLA-FEDERATED-QUERY-R039.1.7: declare the graph's pinned embedding space on its
/// durable semantic store row, with the one validator `SemanticStore::declare_space` applies.
pub fn declare_durable_embedding_space(
    semantic: &mut ScopedOwnerTableMut<'_, &str, &[u8]>,
    graph: &str,
    (space, replace_vectors): (&medulla_index_types::embedding::EmbeddingSpaceRef, bool),
    writer: Option<VectorWriter<'_>>,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    let mut store = read_semantic_store(semantic, graph, crypto)?.unwrap_or_default();
    changing_vectors(&mut store, writer, |store| {
        store.declare(space, replace_vectors)
    })?;
    write_semantic_store(semantic, graph, &store, crypto)
}

pub fn remove_durable_embedding(
    semantic: &mut ScopedOwnerTableMut<'_, &str, &[u8]>,
    graph: &str,
    node_id: &str,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    let Some(mut store) = read_semantic_store(semantic, graph, crypto)? else {
        return Ok(());
    };
    if store.remove_embedding(node_id) {
        write_semantic_store(semantic, graph, &store, crypto)?;
    }
    Ok(())
}

pub fn remove_durable_edge_pair(
    graph: &str,
    source: &str,
    target: &str,
    edges: &mut ScopedOwnerTableMut<'_, (&str, &str, &str, u32), &[u8]>,
) -> Result<(), String> {
    let ordinals: Vec<u32> = edges
        .range_inclusive(
            (graph, source, target, 0u32),
            (graph, source, target, u32::MAX),
        )?
        .map(|row| {
            let (key, _) = row.map_err(|error| error.to_string())?;
            Ok(key.value().3)
        })
        .collect::<Result<_, String>>()?;
    for ordinal in ordinals {
        edges
            .remove((graph, source, target, ordinal))
            .map_err(|error| error.to_string())?;
    }
    invalidate_edge_ord(graph, source, target);
    Ok(())
}

/// Remove the edge pair, or with `relationship` only the edge rows of that relationship
/// type between the pair; a differently typed parallel edge survives
/// (MEDULLA-INGEST-WORKER-R003.17.1, decided type-scoped removal).
pub fn remove_durable_edge_scoped(
    graph: &str,
    source: &str,
    target: &str,
    relationship: Option<&str>,
    edges: &mut ScopedOwnerTableMut<'_, (&str, &str, &str, u32), &[u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    let Some(relationship) = relationship else {
        return remove_durable_edge_pair(graph, source, target, edges);
    };
    let mut ordinals: Vec<u32> = Vec::new();
    for row in edges.range_inclusive(
        (graph, source, target, 0u32),
        (graph, source, target, u32::MAX),
    )? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let bytes = crypto.unseal(value.value())?;
        if medulla_types::msgpack::decode_edge_relationship(&bytes).as_deref() == Some(relationship)
        {
            ordinals.push(key.value().3);
        }
    }
    for ordinal in ordinals {
        edges
            .remove((graph, source, target, ordinal))
            .map_err(|error| error.to_string())?;
    }
    invalidate_edge_ord(graph, source, target);
    Ok(())
}

/// MEDULLA-DURABLE-KERNEL-R028.2.1: a removed WorkItem row removes its transition ledger entries
/// in the same transaction, so a later row under the same id starts a fresh history.
pub fn remove_work_item_transitions(
    graph: &str,
    node_id: &str,
    transitions: &mut ScopedOwnerTableMut<'_, (&str, &str, u64), &[u8]>,
) -> Result<(), String> {
    let revisions: Vec<u64> = transitions
        .range_inclusive((graph, node_id, 0), (graph, node_id, u64::MAX))?
        .map(|row| {
            row.map(|(key, _)| key.value().2)
                .map_err(|error| error.to_string())
        })
        .collect::<Result<_, String>>()?;
    for revision in revisions {
        transitions.remove((graph, node_id, revision))?;
    }
    open_items::forget(transitions, graph, node_id)
}

pub fn remove_durable_node(
    graph: &str,
    node_id: &str,
    nodes: &mut ScopedOwnerTableMut<'_, (&str, &str), &[u8]>,
    transitions: &mut ScopedOwnerTableMut<'_, (&str, &str, u64), &[u8]>,
    edges: &mut ScopedOwnerTableMut<'_, (&str, &str, &str, u32), &[u8]>,
    semantic: &mut ScopedOwnerTableMut<'_, &str, &[u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    remove_durable_node_rows(graph, node_id, nodes, transitions, edges)?;
    remove_durable_embedding(semantic, graph, node_id, crypto)
}

pub fn remove_durable_node_rows(
    graph: &str,
    node_id: &str,
    nodes: &mut ScopedOwnerTableMut<'_, (&str, &str), &[u8]>,
    transitions: &mut ScopedOwnerTableMut<'_, (&str, &str, u64), &[u8]>,
    edges: &mut ScopedOwnerTableMut<'_, (&str, &str, &str, u32), &[u8]>,
) -> Result<(), String> {
    nodes
        .remove((graph, node_id))
        .map_err(|error| error.to_string())?;
    remove_work_item_transitions(graph, node_id, transitions)?;
    // The edge key is `(graph, source, target, ordinal)`: outgoing edges form a
    // prefix, while incoming edges require one bounded scan of this graph.
    let incident: Vec<(String, String, u32)> = edges
        .scope_rows()
        .map_err(|error| error.to_string())?
        .filter_map(|row| match row {
            Ok((key, _)) => {
                let (row_graph, source, target, ordinal) = key.value();
                if row_graph != graph {
                    return Some(Err("graph edge row escaped its scope".to_string()));
                }
                (source == node_id || target == node_id)
                    .then(|| Ok((source.to_string(), target.to_string(), ordinal)))
            }
            Err(error) => Some(Err(error.to_string())),
        })
        .collect::<Result<_, String>>()?;
    for (source, target, ordinal) in incident {
        edges
            .remove((graph, source.as_str(), target.as_str(), ordinal))
            .map_err(|error| error.to_string())?;
        invalidate_edge_ord(graph, &source, &target);
    }
    invalidate_node_edge_ords(graph, node_id);
    Ok(())
}
pub fn encode_meta_with_incarnation(
    name: &str,
    gtype: GraphType,
    incarnation_id: &str,
) -> Result<Vec<u8>, String> {
    encode_meta_record(
        name,
        gtype,
        incarnation_id,
        &medulla_graph_schema_sources::GraphSchemaSources::default(),
        None,
        None,
    )
}

pub fn encode_meta_record(
    name: &str,
    graph_type: GraphType,
    incarnation_id: &str,
    schema_sources: &medulla_graph_schema_sources::GraphSchemaSources,
    importing: Option<&str>,
    owner: Option<&str>,
) -> Result<Vec<u8>, String> {
    if name.trim().is_empty() || incarnation_id.trim().is_empty() {
        return Err("graph metadata identity fields must not be empty".to_string());
    }
    refuse_reserved_owner(name, owner)?;
    schema_sources.validate()?;
    rmp_serde::to_vec_named(&GraphMetaRecord {
        schema_version: GRAPH_META_SCHEMA_VERSION,
        name: name.to_string(),
        graph_type,
        incarnation_id: incarnation_id.to_string(),
        schema_sources: std::sync::Arc::new(schema_sources.clone()),
        importing: importing.map(str::to_string),
        // MEDULLA-IDENTITY-R765.1: the owning tenant of a tenant graph, as
        // recorded at creation. A row
        // without the field decodes as `None`: no owner recorded, and the
        // access chokepoint refuses rather than deriving one from the name.
        owner: owner.map(str::to_string),
    })
    .map_err(|error| format!("encode graph metadata: {error}"))
}

/// No graph is owned by a name the engine keeps for itself. A stored row that says so comes from
/// an unreleased build and names nobody who may use the graph, so the store does not open.
fn refuse_reserved_owner(graph: &str, owner: Option<&str>) -> Result<(), String> {
    if owner.is_some_and(medulla_types::tenant_identity::is_reserved) {
        return Err(format!(
            "{}: the catalog row of graph {graph} names the engine as its owner; an unreleased \
             build wrote this store, create the store anew",
            medulla_types_contract::contract::ServerErrorCode::GraphMetaVersionUnsupported.as_str()
        ));
    }
    Ok(())
}

pub fn new_incarnation_id(graph: &str) -> String {
    static NEXT_INCARNATION: AtomicU64 = AtomicU64::new(1);
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(b"epistemic-graph-incarnation-v1\0");
    digest.update(graph.as_bytes());
    digest.update(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
            .to_le_bytes(),
    );
    digest.update(
        NEXT_INCARNATION
            .fetch_add(1, Ordering::Relaxed)
            .to_le_bytes(),
    );
    format!("incarnation:durable:{}", hex::encode(digest.finalize()))
}

pub fn decode_meta_record(graph: &str, blob: &[u8]) -> Result<GraphMetaRecord, String> {
    let record: GraphMetaRecord = match decode_durable::<GraphMetaRecord>(blob) {
        Ok(record) => record,
        // A legacy row cannot decode into the versioned record at all (it has no
        // schema_version/incarnation_id and the struct denies unknown fields), so
        // the fallback is keyed on the decode failing, not on a version compare.
        Err(current_error) => match decode_legacy_meta_record(graph, blob) {
            Some(record) => record,
            None => return Err(undecodable_meta_error(graph, blob, &current_error)),
        },
    };
    if record.schema_version != GRAPH_META_SCHEMA_VERSION {
        return Err(format!(
            "{}: graph metadata for {graph} has unsupported schema version {}",
            medulla_types_contract::contract::ServerErrorCode::GraphMetaVersionUnsupported.as_str(),
            record.schema_version
        ));
    }
    if record.name.trim().is_empty() || record.incarnation_id.trim().is_empty() {
        return Err(format!(
            "graph metadata for {graph} has incomplete identity"
        ));
    }
    refuse_reserved_owner(graph, record.owner.as_deref())?;
    Ok(record)
}

/// Why a graph metadata row decodes neither as the current nor as a legacy
/// record. The bounded decoder drops the record's own refusal, so a row that
/// names a schema version this build does not read is reported by that version
/// with the registered `GRAPH_META_VERSION_UNSUPPORTED` code
/// (MEDULLA-DURABLE-KERNEL-R063.2); anything else is a format error.
fn undecodable_meta_error(graph: &str, blob: &[u8], current_error: &str) -> String {
    #[derive(serde::Deserialize)]
    struct VersionProbe {
        schema_version: u16,
    }
    match decode_durable::<VersionProbe>(blob) {
        Ok(VersionProbe { schema_version })
            if schema_version != GRAPH_META_SCHEMA_VERSION && schema_version != 2 =>
        {
            format!(
                "{}: graph metadata for {graph} has unsupported schema version {schema_version}",
                medulla_types_contract::contract::ServerErrorCode::GraphMetaVersionUnsupported
                    .as_str(),
            )
        }
        _ => format!("decode graph metadata for {graph}: {current_error}"),
    }
}

/// The durable identity row of one graph, as the catalog stores it.
///
/// The fields are `pub(crate)` because the reader of a decoded record is not
/// only this module: the shard's own create/rename/rebind paths compare and
/// re-encode `name`/`graph_type`/`incarnation_id`, and they live in the PARENT
/// module, which a private field of a child would hide from.
#[derive(serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct GraphMetaRecord {
    pub schema_version: u16,
    pub name: String,
    pub graph_type: GraphType,
    pub incarnation_id: String,
    /// Required current graph schema authority.
    pub schema_sources: std::sync::Arc<medulla_graph_schema_sources::GraphSchemaSources>,
    /// The knowledge-bundle import still writing this graph (MEDULLA-DURABLE-KERNEL-R877.3).
    /// Absent once the import is `ready`; a row without the field decodes as not importing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub importing: Option<String>,
    /// The owning tenant recorded at creation (MEDULLA-IDENTITY-R765.1): the
    /// id half of the registry entry's (kind, id) owner record, written for a
    /// `GraphType::Tenant` graph at creation. A row without the field decodes as `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphMetaRecordCurrent {
    pub schema_version: u16,
    pub name: String,
    pub graph_type: GraphType,
    pub incarnation_id: String,
    pub schema_sources: std::sync::Arc<medulla_graph_schema_sources::GraphSchemaSources>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub importing: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegacyGraphMetaRecordWithPolicy {
    pub schema_version: u16,
    pub name: String,
    pub graph_type: GraphType,
    pub incarnation_id: String,
    #[serde(deserialize_with = "deserialize_required_option")]
    pub integrity_policy: Option<medulla_graph_schema_sources::LegacyIntegrityPolicy>,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
pub enum GraphMetaRecordWire {
    Current(GraphMetaRecordCurrent),
    V2(LegacyGraphMetaRecordWithPolicy),
}

impl<'de> serde::Deserialize<'de> for GraphMetaRecord {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;
        match GraphMetaRecordWire::deserialize(deserializer)? {
            GraphMetaRecordWire::Current(value)
                if value.schema_version == GRAPH_META_SCHEMA_VERSION =>
            {
                let schema_sources = std::sync::Arc::new(
                    std::sync::Arc::unwrap_or_clone(value.schema_sources)
                        .reconciled_current_core()
                        .map_err(D::Error::custom)?,
                );
                Ok(Self {
                    schema_version: value.schema_version,
                    name: value.name,
                    graph_type: value.graph_type,
                    incarnation_id: value.incarnation_id,
                    schema_sources,
                    importing: value.importing,
                    owner: value.owner,
                })
            }
            GraphMetaRecordWire::V2(value) if value.schema_version == 2 => Ok(Self {
                schema_version: GRAPH_META_SCHEMA_VERSION,
                name: value.name,
                graph_type: value.graph_type,
                incarnation_id: value.incarnation_id,
                schema_sources: medulla_graph_schema_sources::lift_v2_integrity_policy(
                    value.integrity_policy,
                )
                .map_err(D::Error::custom)?,
                importing: None,
                owner: None,
            }),
            GraphMetaRecordWire::Current(value) => Err(D::Error::custom(format!(
                "{}: unsupported graph metadata schema version {}",
                medulla_types_contract::contract::ServerErrorCode::GraphMetaVersionUnsupported
                    .as_str(),
                value.schema_version
            ))),
            GraphMetaRecordWire::V2(value) => Err(D::Error::custom(format!(
                "{}: unsupported legacy graph metadata schema version {}",
                medulla_types_contract::contract::ServerErrorCode::GraphMetaVersionUnsupported
                    .as_str(),
                value.schema_version
            ))),
        }
    }
}

pub fn deserialize_required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    <Option<T> as serde::Deserialize>::deserialize(deserializer)
}

pub const GRAPH_META_SCHEMA_VERSION: u16 = 3;

/// The durable `graph_meta` schema version this build writes.
pub fn graph_meta_schema_version() -> u16 {
    GRAPH_META_SCHEMA_VERSION
}

/// The pre-schema_version `graph_meta` value: a bare msgpack map of exactly
/// `{"name", "graph_type"}` written by every engine build before the versioned
/// record landed.
///
/// Retaining this reader is the ON-DISK MIGRATION exception to No-Legacy — the
/// one case the architecture doc carves out, because a durable store cannot be
/// updated by editing code. Without it a store written by any prior build is
/// permanently unopenable: `GraphMetaRecord` is `deny_unknown_fields` and its
/// authoritative schema-source field has no serde default, so a legacy row cannot decode, the
/// catalog load fails, and the engine refuses to start with
/// "durable recovery failed; refusing availability". That is exactly what a 9.9G
/// production store did.
///
/// This is read-old → write-new, not a permanent dual-format reader: every
/// decoded legacy row is rewritten in the current format by
/// [`upgrade_legacy_graph_meta`], so a converted store never takes this path
/// again and this shape can be deleted once no legacy store remains.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegacyGraphMetaRecord {
    pub name: String,
    pub graph_type: GraphType,
}

/// Derive a STABLE incarnation id for a graph recovered from a legacy record.
///
/// Deliberately not [`new_incarnation_id`]: that mixes in the wall clock, so a
/// legacy store would mint a different incarnation on every open. Incarnation
/// identity is what fencing and raft replica agreement are keyed on, so a
/// per-restart value would make a migrated graph look like a new incarnation on
/// each boot and would disagree across replicas converting the same store.
/// Hashing only a fixed domain tag and the graph name makes the upgrade
/// deterministic, idempotent, and identical on every node.
pub fn legacy_incarnation_id(graph: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(b"epistemic-graph-incarnation-legacy-v1\0");
    digest.update(graph.as_bytes());
    format!("{:x}", digest.finalize())[..32].to_string()
}

/// Lift a legacy `{"name", "graph_type"}` row into the current record shape.
///
/// Returns `None` when the blob is not a legacy record either, so the caller can
/// report the CURRENT format's decode error rather than masking genuine
/// corruption as "not legacy".
///
/// The pre-versioned row gains this binary's immutable core catalog and no
/// dynamic sources.
pub fn decode_legacy_meta_record(graph: &str, blob: &[u8]) -> Option<GraphMetaRecord> {
    let legacy: LegacyGraphMetaRecord = decode_durable(blob).ok()?;
    if legacy.name.trim().is_empty() {
        return None;
    }
    Some(GraphMetaRecord {
        schema_version: GRAPH_META_SCHEMA_VERSION,
        incarnation_id: legacy_incarnation_id(&legacy.name),
        name: legacy.name,
        graph_type: legacy.graph_type,
        schema_sources: std::sync::Arc::new(
            medulla_graph_schema_sources::GraphSchemaSources::default(),
        ),
        importing: None,
        owner: None,
    })
    .inspect(|_| {
        tracing::info!(
            "graph metadata for {graph} upgraded from the pre-versioned format \
             (schema sources initialized); it is rewritten in the current format"
        )
    })
}
