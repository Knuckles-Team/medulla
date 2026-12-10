//! `WireApi` implementation: SQL wire behaviour that crates below the wire crate reach
//! through the seam registry (MEDULLA-CONTRACT-R056.8).

use medulla_table_catalog::TableTxn;
use medulla_table_store::tables::TableStore;
use medulla_tables::schema::TableSchema;

/// Wire behaviour installed on the seam registry's `wire` slot.
pub struct WireSeam;

impl medulla_server_ops::api::query_txn::WireApi for WireSeam {
    fn authorize_table_txn(
        &self,
        source: &medulla_server_auth::sql_catalog_acl::SqlSourceAuthorityWrite<'_, '_>,
        table_store: &TableStore,
        txn: &mut TableTxn,
        committed_replay: bool,
    ) -> Result<Vec<TableSchema>, String> {
        super::authorize_table_txn(source, table_store, txn, committed_replay)
            .map_err(|error| error.message)
    }

    fn committed_sql_replay_receipt(
        &self,
        store: &TableStore,
        authority: &medulla_server_api_knob_config::carrier::CarrierAuthority,
        batch: &medulla_protocol_types::mutation_batch::MutationBatch,
    ) -> Result<Option<medulla_protocol_types::mutation_batch::MutationBatchRecord>, String> {
        super::committed_sql_replay_receipt(store, authority, batch)
    }
}
