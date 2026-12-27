use crate::redb_store::store_cleanup::clear_graph_rows;
use medulla_mutation_types::governance_record::RecordWrites;
use medulla_protocol_types::protocol::Method;
use medulla_semantic_index::declaration::VectorWriter;
use medulla_store::redb_store::*;

use medulla_work_store::redb_store::graph_row_tables::*;
use medulla_work_store::redb_store::work_item;
use medulla_work_store::redb_store::work_item_capability;

/// Where the rows of one commit come from, as the row guards ask it.
#[derive(Debug, Clone, Copy, Default)]
pub struct RowOrigin<'a> {
    /// The method of the commit a staged row belongs to; `None` for a direct row write, whose
    /// own method is the writer.
    pub method: Option<&'static str>,
    /// Whether the commit may write governance records (MEDULLA-IDENTITY-R760.8).
    pub records: RecordWrites,
    /// Whose write the commit is and when, for a declaration its vectors make
    /// (MEDULLA-FEDERATED-QUERY-R039.1.8).
    pub writer: Option<VectorWriter<'a>>,
}

/// Apply one row-writing method of a commit without a separate origin method.
pub fn apply_method_rows(
    graph: &str,
    method: &Method,
    tables: &mut GraphRowTables<'_>,
    crypto: DurableCrypto<'_>,
    (records, writer): (RecordWrites, Option<VectorWriter<'_>>),
) -> Result<(), String> {
    let origin = RowOrigin {
        method: None,
        records,
        writer,
    };
    apply_method_rows_with_origin(graph, method, tables, crypto, origin)
}

/// Apply one row-writing method, judging the same-as guard against the ORIGIN method
/// of the commit the row belongs to (MEDULLA-UNIFIED-DATA-PLANE-R030.4): a staged
/// delta re-expresses every graph write as row operations, and the rows of an
/// `ApproveEntityLink` commit are the approval's own `owl:sameAs` edge.
pub fn apply_method_rows_with_origin(
    graph: &str,
    method: &Method,
    tables: &mut GraphRowTables<'_>,
    crypto: DurableCrypto<'_>,
    origin: RowOrigin<'_>,
) -> Result<(), String> {
    let mut tables = GraphRowTablesRef {
        nodes: &mut tables.nodes,
        work_item_transitions: &mut tables.work_item_transitions,
        edges: &mut tables.edges,
        semantic: &mut tables.semantic,
        native_work_items: &mut tables.native_work_items,
    };
    apply_method_rows_ref(graph, method, &mut tables, crypto, origin)
}

/// The one applier of a generic row method. Every commit of a graph row passes it, and the row
/// guards judge the write here against the rows of the open transaction.
pub fn apply_method_rows_ref(
    graph: &str,
    method: &Method,
    tables: &mut GraphRowTablesRef<'_, '_, '_, '_, '_>,
    crypto: DurableCrypto<'_>,
    origin: RowOrigin<'_>,
) -> Result<(), String> {
    let RowOrigin {
        method: origin,
        records,
        writer,
    } = origin;
    let GraphRowTablesRef {
        nodes,
        work_item_transitions,
        edges,
        semantic,
        native_work_items,
        ..
    } = tables;
    work_item_capability::validate_generic_method(graph, method, nodes, native_work_items, crypto)?;
    work_item::refuse_generic_native_row_write(graph, method, nodes, crypto)?;
    sealed_rows::refuse_generic_row_write(graph, method, nodes, crypto, records)?;
    medulla_kernel::same_as_guard::refuse_unapproved_same_as_write_from(method, origin)?;
    match method {
        Method::AddNode {
            node_id,
            properties_msgpack,
        } => {
            let blob = crypto.seal_node(node_id, properties_msgpack)?;
            nodes
                .insert((graph, node_id.as_str()), blob.as_ref())
                .map_err(|e| e.to_string())?;
            open_items::note_encoded(work_item_transitions, graph, node_id, properties_msgpack)?;
        }
        Method::CreateNodeIfAbsent {
            node_id,
            properties_msgpack,
        } => {
            let key = (graph, node_id.as_str());
            if nodes.get(key).map_err(|e| e.to_string())?.is_none() {
                let blob = crypto.seal_node(node_id, properties_msgpack)?;
                nodes
                    .insert(key, blob.as_ref())
                    .map_err(|e| e.to_string())?;
                open_items::note_encoded(
                    work_item_transitions,
                    graph,
                    node_id,
                    properties_msgpack,
                )?;
            }
        }
        Method::RemoveNode { node_id } => {
            remove_durable_node(
                graph,
                node_id,
                nodes,
                work_item_transitions,
                edges,
                semantic,
                crypto,
            )?;
        }
        Method::CompareAndSetNodeFields {
            node_id,
            conditions_msgpack,
            updates_msgpack,
        } => {
            apply_cas_node_fields_row(
                graph,
                node_id,
                conditions_msgpack,
                updates_msgpack,
                nodes,
                work_item_transitions,
                crypto,
            )?;
        }
        Method::AddEdge {
            source_id,
            target_id,
            properties_msgpack,
        } => {
            apply_add_edge_row(
                graph,
                source_id,
                target_id,
                properties_msgpack,
                nodes,
                edges,
                (crypto, records),
            )?;
        }
        Method::RemoveEdge {
            source_id,
            target_id,
            relationship,
        } => {
            for end in [source_id, target_id] {
                sealed_rows::edge_end_exists(graph, end, nodes, (crypto, records))?;
            }
            remove_durable_edge_scoped(
                graph,
                source_id,
                target_id,
                relationship.as_deref(),
                edges,
                crypto,
            )?;
        }
        Method::BatchUpdate { operations_msgpack } => {
            apply_batch_rows(
                graph,
                operations_msgpack,
                nodes,
                work_item_transitions,
                edges,
                (semantic, writer),
                (crypto, records),
            )?;
        }
        // ClearGraph and DeleteGraph share one arm because their row effect is
        // byte-identical.  For DeleteGraph the lifecycle caller performs the
        // native/resource drain guard before entering this row applier; keeping
        // its ordinary graph effect here as well means no low-level path
        // (including cross-modal and checkpoint pending methods) can silently
        // commit a no-op graph delete.
        Method::ClearGraph | Method::DeleteGraph { .. } => {
            sealed_rows::refuse_record_clear(nodes, crypto, records)?;
            clear_graph_rows(graph, nodes, work_item_transitions, edges)?;
            semantic.remove(graph).map_err(|error| error.to_string())?;
        }
        Method::AddEmbedding { node_id, embedding } => {
            upsert_durable_embedding(semantic, graph, node_id, embedding, writer, crypto)?;
        }
        Method::DeclareEmbeddingSpace {
            space,
            replace_vectors,
        } => {
            let declared = (space, *replace_vectors);
            declare_durable_embedding_space(semantic, graph, declared, writer, crypto)?;
        }
        Method::MintWorkItemClaimCapability { .. }
        | Method::VerifyWorkItemClaimCapability { .. } => {
            return Err(
                "WorkItem claim capabilities require their native authority operation".to_string(),
            );
        }
        _ => {}
    }
    Ok(())
}
