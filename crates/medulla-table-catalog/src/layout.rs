//! The physical layout of the SQL owner file: the redb system tables the user-table
//! catalog and row store live in, the owned read-handle types over them, the
//! stored-value and scan limits, and the owner-file read/write handle types every
//! catalog function takes.

use medulla_storage::{ScopedRead, SqlOwner};
use medulla_transaction::AdmittedOwnerWrite;
use redb::TableDefinition;

/// The only owner-row write handle for the SQL layout. Reachable solely between
/// `AdmittedMutation::owner_rows` and `finish_owner`, and bounded to the tables
/// `owner_table_names(OwnerLayout::Sql)` declares.
pub type SqlWrite<'a> = AdmittedOwnerWrite<'a, SqlOwner>;

/// One kernel-issued scoped read over the SQL owner file.
pub type SqlRead<'a> = ScopedRead<'a, SqlOwner>;

/// Catalog system table: `table_name -> MessagePack(TableSchema)`.
pub const CATALOG: TableDefinition<&str, &[u8]> = TableDefinition::new("__sql_catalog__");

/// Row store: `(table_name, rowid) -> MessagePack(Vec<Cell>)`.
pub const ROWS: TableDefinition<(&str, u64), &[u8]> = TableDefinition::new("__sql_rows__");

/// Per-table rowid allocator (also the `SERIAL` sequence): `table_name -> next rowid`.
pub const SEQ: TableDefinition<&str, u64> = TableDefinition::new("__sql_seq__");

/// View catalog (CONCEPT:MEDULLA-KG.query.create-drop-view): `view_name -> SELECT text`. A read-only named query
/// mirrored beside the user-table catalog; expanded during SQL context build.
pub const VIEWS: TableDefinition<&str, &str> = TableDefinition::new("__sql_views__");

/// Materialized-view catalog (MEDULLA-ENGINE-PARITY-R014.1): `view_name ->
/// MessagePack(MatViewSpec)`. The result rows live in a user table of the same name.
pub const MATVIEWS: TableDefinition<&str, &[u8]> = TableDefinition::new("__sql_matviews__");

/// Extension catalog (CONCEPT:MEDULLA-KG.query.create-drop-extension-over): `extension_name -> ""`. Records the extensions a
/// client has `CREATE EXTENSION`-enabled (pgvector, AGE, TimescaleDB, pg_search), so a
/// setup script's enablement is durable across a restart. The value is unused today (a
/// per-extension version/schema is a follow-up); the KEY presence is the enablement.
pub const EXTENSIONS: TableDefinition<&str, &str> = TableDefinition::new("__sql_extensions__");

/// Function catalog (CONCEPT:MEDULLA-KG.query.create-drop-function): `function_name -> MessagePack(StoredFunction)`. A
/// SQL-language stored function (`CREATE FUNCTION … LANGUAGE sql`) mirrored beside the
/// view/extension catalogs; expanded into a query at plan time (no separate evaluator).
pub const FUNCTIONS: TableDefinition<&str, &[u8]> = TableDefinition::new("__sql_functions__");

/// pgvector ANN index catalog (CONCEPT:MEDULLA-KG.query.real-ann-top-k/MEDULLA-313): `index_key -> MessagePack(AnnIndexPlan)`.
/// A `CREATE INDEX … USING hnsw|ivfflat (col opclass)` registers the index here so a
/// `ORDER BY col <-> $1 LIMIT k` query pushes down to a real medulla-ann index (MEDULLA-313)
/// instead of the MEDULLA-115 brute-force scan. Keyed by `"<table>.<column>.<metric>"`
/// (lower-cased) so one column can carry an index per metric; the value is the durable
/// [`AnnIndexPlan`](crate::ann_plan::AnnIndexPlan) the exec pushdown consults.
pub const ANN_INDEXES: TableDefinition<&str, &[u8]> = TableDefinition::new("__sql_ann_indexes__");

/// Ordinary scalar secondary-index catalog: `scope\0table\0name -> MessagePack(SecondaryIndexSpec)`.
pub const SECONDARY_INDEXES: TableDefinition<&str, &[u8]> =
    TableDefinition::new("__sql_secondary_indexes__");

/// Ordinary scalar secondary-index directory: `catalog_key\0hex(value)\0rowid -> empty`.
/// Keeping the directory separate from the schema catalog lets a stale definition
/// fail closed without ever changing the authoritative row store.
pub const SECONDARY_INDEX_ENTRIES: TableDefinition<&str, &[u8]> =
    TableDefinition::new("__sql_secondary_index_entries__");

/// Timescale-compatible hypertable catalog: `table_name -> MessagePack(HypertablePlan)`.
pub const HYPERTABLES: TableDefinition<&str, &[u8]> = TableDefinition::new("__sql_hypertables__");

/// `(tenant_scope, table) -> current schema version`.  Kept separate from the
/// SQL-domain DML OCC counter because a schema reader must not mistake a row
/// write for a schema transition.
pub const SCHEMA_VERSIONS: TableDefinition<(&str, &str), u64> =
    TableDefinition::new("__sql_schema_versions__");

/// `tenant_scope -> catalog-wide schema version`, advanced once per committed
/// migration regardless of which table changed.
pub const SCHEMA_CATALOG_VERSIONS: TableDefinition<&str, u64> =
    TableDefinition::new("__sql_schema_catalog_versions__");

/// `(tenant_scope, table, migration_id) -> SchemaMigrationRecord`.
pub const SCHEMA_MIGRATIONS: TableDefinition<(&str, &str, &str), &[u8]> =
    TableDefinition::new("__sql_schema_migrations__");

/// `(tenant_scope, table, schema_version) -> migration_id`, the durable ordered
/// chain used for gap/restart verification.
pub const SCHEMA_MIGRATION_ORDER: TableDefinition<(&str, &str, u64), &str> =
    TableDefinition::new("__sql_schema_migration_order__");

/// `(tenant_scope, catalog_version) -> migration_id`, used to reject catalog
/// version gaps or duplicate assignments after restart.
pub const SCHEMA_CATALOG_ORDER: TableDefinition<(&str, u64), &str> =
    TableDefinition::new("__sql_schema_catalog_order__");

// Owned (not transaction-lifetime-bound, see `redb::ReadOnlyTable`) table handles
// for the schema-migration catalogs, named so `verify_schema_migrations`'s
// decomposed helpers can pass them around without repeating the full
// generic type at every call site.
/// Owned read handle over [`SCHEMA_VERSIONS`].
pub type SchemaVersionsTable = redb::ReadOnlyTable<(&'static str, &'static str), u64>;
/// Owned read handle over [`SCHEMA_MIGRATION_ORDER`].
pub type SchemaOrderTable = redb::ReadOnlyTable<(&'static str, &'static str, u64), &'static str>;
/// Owned read handle over [`SCHEMA_MIGRATIONS`].
pub type SchemaRecordsTable =
    redb::ReadOnlyTable<(&'static str, &'static str, &'static str), &'static [u8]>;
/// Owned read handle over [`SCHEMA_CATALOG_VERSIONS`].
pub type SchemaCatalogVersionsTable = redb::ReadOnlyTable<&'static str, u64>;
/// Owned read handle over [`SCHEMA_CATALOG_ORDER`].
pub type SchemaCatalogOrderTable = redb::ReadOnlyTable<(&'static str, u64), &'static str>;
/// Owned read handle over [`CATALOG`].
pub type SchemaCatalogTable = redb::ReadOnlyTable<&'static str, &'static [u8]>;
/// Owned read handle over [`ROWS`].
pub type RowsReadTable = redb::ReadOnlyTable<(&'static str, u64), &'static [u8]>;

/// Largest encoded value one stored SQL record may decode from.
pub const MAX_SQL_STORED_VALUE_BYTES: usize = 64 * 1024 * 1024;
/// Most rows one SQL collection pass may gather.
pub const MAX_SQL_SCAN_ROWS: usize = 100_000;
/// Most encoded bytes one SQL collection pass may gather.
pub const MAX_SQL_SCAN_BYTES: usize = 64 * 1024 * 1024;

/// Encode one SQL record of `kind` under the limits [`decode_stored`] reads it with.
pub fn encode_stored<T: serde::Serialize + ?Sized>(
    value: &T,
    kind: &'static str,
) -> Result<Vec<u8>, String> {
    medulla_types::msgpack::encode_stored_row(value, MAX_SQL_STORED_VALUE_BYTES)
        .map_err(|error| format!("{error} (SQL {kind})"))
}

/// Decode one stored SQL record of `kind` under the stored-value resource limits.
pub fn decode_stored<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    kind: &'static str,
) -> Result<T, String> {
    medulla_types::msgpack::decode_bounded(
        bytes,
        medulla_types::msgpack::MsgpackLimits::stored_row(MAX_SQL_STORED_VALUE_BYTES),
    )
    .map_err(|_| format!("stored SQL {kind} is invalid or exceeds resource limits"))
}

/// Count one more collected row of `added` bytes, failing once the scan row or byte limit is passed.
pub fn account_collection(
    count: &mut usize,
    bytes: &mut usize,
    added: usize,
) -> Result<(), String> {
    *count = (*count)
        .checked_add(1)
        .filter(|count| *count <= MAX_SQL_SCAN_ROWS)
        .ok_or_else(|| "SQL collection row limit exceeded".to_string())?;
    *bytes = (*bytes)
        .checked_add(added)
        .filter(|bytes| *bytes <= MAX_SQL_SCAN_BYTES)
        .ok_or_else(|| "SQL collection byte limit exceeded".to_string())?;
    Ok(())
}

/// redb error → flat string (the crate-wide error convention here).
pub fn map_err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MEDULLA-DURABLE-KERNEL-R895: what the writer accepts, the reader accepts.
    #[test]
    fn a_row_that_is_written_can_be_read() {
        let row = vec![1_u8; 1_500_000];
        let stored = encode_stored(&row, "test row").unwrap();
        assert_eq!(decode_stored::<Vec<u8>>(&stored, "test row").unwrap(), row);
        let refused =
            encode_stored(&"x".repeat(MAX_SQL_STORED_VALUE_BYTES), "test row").unwrap_err();
        assert!(refused.to_string().contains("ENGINE_RESOURCE_EXHAUSTED"));
    }
}
