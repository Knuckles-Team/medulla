use super::graph_scope_rows::RetireTables;
use medulla_storage::GraphShardOwner;

/// Retire one graph's owner rows when its scope is retired.
///
/// The payload half of a scope retirement: `MutationKernel::purge_scope_with`
/// and the graft both require it, for the same reason -- retiring a scope's
/// ledger authority while leaving its rows behind would hand the retired
/// generation's data to the next binding of the same logical graph name.
///
/// Every sweep goes through `scoped_owner_table_mut` + `purge_scope_rows`,
/// whose scope comes from the CAPABILITY and never from an argument, so
/// holding one graph's handle can never wipe another's rows in the file they
/// share. It is deliberately not `PhysicalWriteCapability::purge_scoped_rows`:
/// that is the LEDGER sweep, keyed by the 64-hex binding digest, and an owner
/// key leads with the graph NAME -- on these tables it would match nothing and
/// return `Ok(())` having removed no row.
///
/// The tables come from the registry, so none is named here. The file-wide tables are
/// deliberately NOT swept: they belong to the file, not to any one graph, and a
/// retired graph owns no row in them. The catalog row is removed by [`remove_graph_catalog_row`] on the control scope.
pub struct GraphShardRetirement;

impl medulla_storage::OwnerPayloadRetirement<GraphShardOwner> for GraphShardRetirement {
    fn retire_owner_payload(
        &self,
        write: &medulla_storage::PhysicalWriteCapability<'_, GraphShardOwner>,
        _scope: &medulla_mutation_types::mutation_scope::MutationScopeIdentity,
    ) -> Result<(), String> {
        medulla_storage::visit_graph_scoped_tables(&mut RetireTables(write))
    }
}
