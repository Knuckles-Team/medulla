//! Graph-scoped payload replacement under the admitted graft reservation.
//!
//! Which tables a graph has is not written here: both passes visit
//! [`visit_graph_scoped_tables`], which a test holds equal to the registry of the
//! shard file. A table that is added there is moved from then on.

use super::MigrationReport;
use medulla_storage::{
    visit_graph_scoped_tables, GraphShardOwner, GraphTableVisitor, OwnerRowScope,
    OwnerRowScopeStart, ScopedRead,
};
use medulla_transaction::{GraftOwnerWrite, OwnerPayloadTransfer, OwnerPayloadWrite};
use redb::{TableDefinition, TableHandle};

/// Copy the graph-shard payload under the destination's exact graft
/// reservation.  The callback is invoked by the mutation kernel while the
/// destination ledger transaction is still open; no pre-graft maintenance row
/// is created.
pub struct GraphShardPayloadTransfer<'a> {
    report: Option<&'a mut MigrationReport>,
}

impl<'a> GraphShardPayloadTransfer<'a> {
    pub(crate) fn for_migration(report: &'a mut MigrationReport) -> Self {
        Self {
            report: Some(report),
        }
    }

    pub(crate) fn without_report() -> Self {
        Self { report: None }
    }
}

impl OwnerPayloadTransfer<GraphShardOwner, GraphShardOwner> for GraphShardPayloadTransfer<'_> {
    fn transfer_owner_payload(
        &mut self,
        source: &ScopedRead<'_, GraphShardOwner>,
        destination: &GraftOwnerWrite<'_, '_, GraphShardOwner>,
        _identity: &medulla_mutation_types::mutation_scope::MutationScopeIdentity,
    ) -> Result<u64, String> {
        clear_graph_rows(destination)?;
        let mut discarded = MigrationReport::default();
        let mut copy = CopyRows {
            read: source,
            write: destination,
            report: self.report.as_deref_mut().unwrap_or(&mut discarded),
            rows: 0,
        };
        visit_graph_scoped_tables(&mut copy)?;
        Ok(copy.rows)
    }
}

/// Remove a previous partial payload stage.  The owner accessor is already
/// restricted to the destination graph, and the surrounding kernel transaction
/// has proved the graft reservation before this sweep is reachable.
fn clear_graph_rows(write: &impl OwnerPayloadWrite) -> Result<(), String> {
    visit_graph_scoped_tables(&mut ClearRows { write })
}

struct ClearRows<'a, W> {
    write: &'a W,
}

impl<W: OwnerPayloadWrite> GraphTableVisitor for ClearRows<'_, W> {
    fn visit<K, V>(&mut self, definition: TableDefinition<'static, K, V>) -> Result<(), String>
    where
        K: redb::Key + 'static,
        for<'k> K::SelfType<'k>: OwnerRowScope + OwnerRowScopeStart<'k>,
        V: redb::Value + 'static,
    {
        self.write.open_scoped_table(definition)?.purge_scope_rows()
    }
}

/// Copies the rows of the graph both sides are bound to, table by table.
///
/// The read is bounded to one graph by its capability, so `scope_rows` yields that graph's
/// rows and no other's, and the destination write refuses a key that names anything else.
/// Values are re-inserted exactly as stored — never decoded, re-derived or re-sealed.
struct CopyRows<'a, 's, W> {
    read: &'a ScopedRead<'s, GraphShardOwner>,
    write: &'a W,
    report: &'a mut MigrationReport,
    rows: u64,
}

impl<W: OwnerPayloadWrite> GraphTableVisitor for CopyRows<'_, '_, W> {
    fn visit<K, V>(&mut self, definition: TableDefinition<'static, K, V>) -> Result<(), String>
    where
        K: redb::Key + 'static,
        for<'k> K::SelfType<'k>: OwnerRowScope + OwnerRowScopeStart<'k>,
        V: redb::Value + 'static,
    {
        let source = self.read.scoped_owner_table(definition)?;
        let mut destination = self.write.open_scoped_table(definition)?;
        let mut rows = 0_u64;
        for row in source.scope_rows()? {
            let (key, value) = row?;
            destination.insert(key.value(), value.value())?;
            rows = rows.saturating_add(1);
        }
        let counter = report_counter(self.report, definition.name());
        *counter = counter.saturating_add(rows);
        self.rows = self.rows.saturating_add(rows);
        Ok(())
    }
}

/// The line of the report that counts the rows of `table`.
fn report_counter<'r>(report: &'r mut MigrationReport, table: &str) -> &'r mut u64 {
    match table {
        "nodes" => &mut report.nodes,
        "edges" => &mut report.edges,
        "ledger" => &mut report.ledger,
        "semantic_store" => &mut report.semantic,
        "audit_chain" => &mut report.audit,
        name if name.starts_with("change_") || name == "content_versions" => &mut report.auxiliary,
        _ => &mut report.capability_and_resource,
    }
}
