//! Every row a graph owns, taken from the registry of graph-scoped tables
//! (MEDULLA-DURABLE-KERNEL-R007.3).
//!
//! A delete and the retirement of a scope both walk
//! [`medulla_storage::visit_graph_scoped_tables`], so a table that a later version adds can
//! not be forgotten in one of them.

use medulla_protocol_types::protocol::Method;
use medulla_storage::{
    visit_graph_scoped_tables, GraphShardOwner, GraphTableVisitor, OwnerRowScope,
    OwnerRowScopeStart, PhysicalWriteCapability,
};
use medulla_store::redb_store::shard::ShardWrite;
use medulla_store::redb_store::store_types::GRAPH_META;
use medulla_transaction::AdmittedOwnerWrite;
use redb::ReadableTable;

/// The tables a deleted graph keeps: the audit record of what happened to it. `audit_requests`
/// belongs to it, because it holds the open entry of the very call that deletes the graph.
pub const KEPT_BY_A_DELETE: [&str; 2] = ["audit_chain", "audit_requests"];

/// Whether `method` deletes a graph.
pub(crate) fn is_delete(method: &Method) -> bool {
    matches!(method, Method::DeleteGraph { .. })
}

/// Empties the graph's rows in every table but [`KEPT_BY_A_DELETE`].
struct EmptyTables<'m, 'g>(&'m AdmittedOwnerWrite<'g, GraphShardOwner>);

impl GraphTableVisitor for EmptyTables<'_, '_> {
    fn visit<K, V>(
        &mut self,
        definition: redb::TableDefinition<'static, K, V>,
    ) -> Result<(), String>
    where
        K: redb::Key + 'static,
        for<'k> K::SelfType<'k>: OwnerRowScope + OwnerRowScopeStart<'k>,
        V: redb::Value + 'static,
    {
        if KEPT_BY_A_DELETE.contains(&redb::TableHandle::name(&definition)) {
            return Ok(());
        }
        let mut table = self.0.open_scoped_table(definition)?;
        // The purge walks the whole table, other graphs' rows included; most tables hold no
        // row of this graph.
        let holds_rows = table.scope_rows()?.next().is_some();
        if holds_rows {
            table.purge_scope_rows()?;
        }
        Ok(())
    }
}

/// Empty every table of a graph that is deleted, in the caller's transaction. The caller holds
/// no open table of the graph.
pub(crate) fn empty_deleted_graph(write: &ShardWrite<'_>, graph: &str) -> Result<(), String> {
    visit_graph_scoped_tables(&mut EmptyTables(write.graph(graph)?))
}

/// Before a graph is created: empty what an earlier version left of a deleted graph of the same
/// name. A graph that has a catalog row exists, and keeps its rows.
pub(crate) fn empty_leftovers_of_a_deleted_graph(
    write: &ShardWrite<'_>,
    graph: &str,
) -> Result<(), String> {
    let exists = write
        .control()
        .open_table(GRAPH_META)?
        .get(graph)
        .map_err(|error| error.to_string())?
        .is_some();
    if exists {
        return Ok(());
    }
    empty_deleted_graph(write, graph)
}

/// Sweeps every table for the scope a [`PhysicalWriteCapability`] is bound to.
pub(crate) struct RetireTables<'w, 'c>(pub(crate) &'w PhysicalWriteCapability<'c, GraphShardOwner>);

impl GraphTableVisitor for RetireTables<'_, '_> {
    fn visit<K, V>(
        &mut self,
        definition: redb::TableDefinition<'static, K, V>,
    ) -> Result<(), String>
    where
        K: redb::Key + 'static,
        for<'k> K::SelfType<'k>: OwnerRowScope + OwnerRowScopeStart<'k>,
        V: redb::Value + 'static,
    {
        self.0
            .scoped_owner_table_mut(definition)?
            .purge_scope_rows()
    }
}
