//! The redb-backed user-table store (CONCEPT:MEDULLA-KG.query.register-user-tables-alongside; relational completeness
//! CONCEPT:MEDULLA-KG.query.register-each-user-table) — the durable, ACID home for ARBITRARY user-defined relational
//! tables (Prometheus metrics, Langfuse time-series, stock bars, connector mirrors,
//! ETL outputs).
//!
//! ## redb layout (one `Database` file)
//!   * `__sql_catalog__`  `table_name              -> MessagePack(TableSchema)`
//!     The catalog. One row per user table, recording its full typed schema.
//!   * `__sql_rows__`     `(table_name, rowid: u64) -> MessagePack(Vec<Cell>)`
//!     Every user table's rows live in ONE physical redb table, namespaced by the
//!     logical table name in the composite key (redb's `&'static str` table-name
//!     constraint rules out a per-table `TableDefinition`), keeping each logical
//!     table's rows contiguous for an efficient prefix range-scan.
//!   * `__sql_seq__`      `table_name              -> next rowid (u64)`
//!     A per-table monotonic rowid allocator — the physical row key (a `SERIAL` column draws from its own
//!     sequence, MEDULLA-ENGINE-PARITY-R013.2).
//!   * `__sql_sequences__` `\0seq\0scope\0name\0field -> u64` (named sequences; serial columns draw from `<table>_<column>_seq`)
//!   * `__sql_secondary_indexes__` / `__sql_secondary_index_entries__`
//!     owner-scoped scalar index definitions and schema-bound B-tree directory
//!     entries. These are optional row-reduction structures; a digest/version
//!     mismatch always falls back to the authoritative rows.
//!   * `__sql_source_authority__`  one tenant-wide `(authority_digest, epoch)`
//!     record advanced in the same owner write as every successful SQL mutation.
//!   * `__sql_mutation_*` batch/status, idempotency, SQL-domain version/fence,
//!     and immutable outbox tables. These are committed in the same transaction as
//!     table/catalog mutations, enabling exact retry and restart reconciliation.
//!
//! ## Durability + transactions (CONCEPT:MEDULLA-KG.query.register-each-user-table)
//! Every one-shot mutation runs in ONE redb `WriteTransaction` committed at
//! `Durability::Immediate` BEFORE the method returns (commit-before-ack). A
//! mid-transaction error drops the txn without `commit()`, so redb discards every
//! staged write (true rollback, no partial). A MULTI-statement transaction
//! (`BEGIN … COMMIT`) is modeled as a [`TableTxn`] op buffer applied via
//! [`TableStore::commit_txn`] in ONE redb `WriteTransaction`: the whole batch is
//! atomic and a constraint violation on ANY op aborts (and rolls back) the lot.
//!
//! ## Constraints (CONCEPT:MEDULLA-KG.query.register-each-user-table)
//! `NOT NULL` (rejected at coerce time), column `DEFAULT` (filled when a column is
//! omitted), `SERIAL`/`DEFAULT nextval` (auto-assigned from the per-table sequence),
//! `PRIMARY KEY`/`UNIQUE` uniqueness, column-level and rich table-level `CHECK`
//! expressions, and explicit FOREIGN KEY referential actions are all enforced on
//! the write path; a violation aborts the (one-shot or multi-statement) transaction.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, RwLock};

use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_mutation_types::mutation_scope::MutationOutboxRecord;
use medulla_mutation_types::mutation_scope::MutationScope;
use medulla_mutation_types::mutation_scope::MutationScopeIdentity;
use medulla_protocol_types::mutation_batch::MutationBatch;
use medulla_protocol_types::mutation_batch::MutationBatchCommit;
use medulla_protocol_types::mutation_batch::MutationBatchRecord;
use medulla_storage::ScopeGrantVerifier;
use medulla_table_catalog::matview_incremental::ViewRowChanges;
use medulla_transaction::Begin;
use medulla_types::row_change::{RowChange, RowChangeSink, ViewRowChange};

/// What one durable commit changed: the user-table rows, in the order its ops ran, and the rows
/// each SQL view gained and lost (MEDULLA-INCREMENTAL-VIEWS-R010.2).
#[derive(Default)]
struct CommittedChanges {
    rows: Vec<RowChange>,
    views: Vec<ViewRowChange>,
}
use redb::{ReadableTable, TableDefinition};
use serde_json::Value;

mod ann_durable;
mod ann_source;
mod authority;
mod column_blocks;
#[cfg(any(test, feature = "test-support"))]
mod commit_hook;
mod copied_rows;
mod deferred_fk;
#[cfg(any(test, feature = "dev-scope-grant"))]
pub mod dev_scope_grant;
mod edge_durable;
mod matview_maintain;
mod outbox;
mod row_insert;
mod secondary_ddl;
mod sequence;
mod source_batch;
mod trigger;
mod unique_keys;

use ann_durable::{drop_ann_index_in, drop_ann_indexes_for_column_in, put_ann_index_in};
pub use ann_durable::{GenerationWrite, StoredGeneration};
pub use ann_source::{AnnChangedRows, AnnRowReader, AnnSourceRows, ScanExtent};
use authority::{sql_scope_identity, SqlAuthority, SqlMutation};
pub use column_blocks::BuildBatch;
pub use copied_rows::{CopiedRow, CopiedRows};
use medulla_table_catalog::occ::{self, retry_on_conflict};
use medulla_table_catalog::row_log;
pub use trigger::{
    install_trigger_depth_max, install_trigger_machine_source, resolve_trigger_spec,
    TriggerMachineSource,
};

use medulla_table_catalog::entries::{
    create_extension_in, create_function_in, drop_extension_in, drop_function_in, drop_matview_in,
    drop_view_in, get_schema_in, get_schema_read, list_tables_in, put_hypertable_in,
    put_matview_in, relation_catalog_input_in,
};
use medulla_table_catalog::layout::{
    account_collection, decode_stored, encode_stored, map_err, RowsReadTable,
    SchemaCatalogOrderTable, SchemaCatalogTable, SchemaCatalogVersionsTable, SchemaOrderTable,
    SchemaRecordsTable, SchemaVersionsTable, SqlRead, SqlWrite, ANN_INDEXES, CATALOG, EXTENSIONS,
    FUNCTIONS, HYPERTABLES, MATVIEWS, MAX_SQL_SCAN_BYTES, MAX_SQL_SCAN_ROWS,
    MAX_SQL_STORED_VALUE_BYTES, ROWS, SCHEMA_CATALOG_ORDER, SCHEMA_CATALOG_VERSIONS,
    SCHEMA_MIGRATIONS, SCHEMA_MIGRATION_ORDER, SCHEMA_VERSIONS, SECONDARY_INDEXES,
    SECONDARY_INDEX_ENTRIES, SEQ, VIEWS,
};
use medulla_table_catalog::migration::{
    check_migration_replay_in, ensure_legacy_schema_ddl_allowed_in, finalize_migration_record_in,
    prepare_migration_projection_in, resolve_current_schema_state_in,
    validate_migration_identity_in, verify_migration_occ_state_in, verify_migration_record,
    write_migration_commit_in,
};
use medulla_table_catalog::property_graph::persist::{
    self as property_graph_persist, AlterRequest,
};
use medulla_table_catalog::property_graph::{
    AlterPropertyGraphAction, DropBehavior, PropertyGraphCatalogRecord, PropertyGraphDefinition,
    SqlName,
};
use medulla_table_catalog::secondary::{
    create_secondary_index_in, drop_secondary_index_in, drop_secondary_indexes_for_table_in,
    list_secondary_indexes_in, list_secondary_indexes_write, secondary_index_candidate_rowids_in,
    secondary_index_materialize_rows_in, secondary_index_ordered_rows_in, secondary_index_rows_in,
    secondary_value_prefix, unique_index_violation,
};
use medulla_table_catalog::{IndexCatalogTxnOp, PropertyGraphTxnOp, TableTxn, TxnOp};
use medulla_table_constraints::checks::{
    force_pk_not_null, row_map, typed_cells_equal, validate_column_checks_in, validate_not_null_in,
    validate_row_constraints_in, validate_table_checks_over_existing_in,
};
use medulla_table_constraints::coerce::coerce_cell;
use medulla_table_constraints::foreign_key::{
    row_exists_with_key_in, validate_existing_fk_children_in, validate_fk_target_in,
};
use medulla_table_constraints::unique::{
    composite_cell_key, unique_cell_key, validate_uniqueness_in,
};
use medulla_tables::{
    index::entry_key as secondary_entry_key, index::entry_range as secondary_entry_range,
    index::rowid_from_entry_key, index::validate_spec as validate_secondary_spec,
    index::SecondaryIndexLookup, index::SecondaryIndexOrder, index::SecondaryIndexSpec,
    index::MAX_SECONDARY_INDEX_CANDIDATES,
};
use medulla_tables::{
    migration::SchemaMigration, migration::SchemaMigrationApply,
    migration::SchemaMigrationOperation, migration::SchemaMigrationRecord,
};
use medulla_tables::{
    schema::Cell, schema::CheckExpr, schema::Column, schema::ColumnType, schema::RefAction,
    schema::StoredFunction, schema::TableConstraint, schema::TableSchema,
};
// CONCEPT:MEDULLA-KG.query.real-ann-top-k/MEDULLA-313 — the durable pgvector ANN index registration the exec
// pushdown consults to choose a real medulla-ann index over the brute-force scan.
use medulla_table_catalog::ann_plan::AnnIndexPlan;
use medulla_table_catalog::ann_plan::HypertablePlan;

/// One row's index-maintenance delta: `(row id, before cells, after cells)`.
/// Named rather than spelled inline so the tuple's meaning is stated once
/// (clippy::type_complexity).
type IndexChange = (u64, Option<Vec<Cell>>, Option<Vec<Cell>>);
/// One updated row as `(old cells, new cells)`.
type UpdatedRow = (Vec<Cell>, Vec<Cell>);

type SnapshotRows = (Vec<TableSnapshotRow>, Option<u64>, usize, usize);

/// Every table `verify_schema_migrations` needs, bundled so
/// `open_schema_migration_tables` can hand them back in one piece.
struct SchemaMigrationTables {
    versions: SchemaVersionsTable,
    order: SchemaOrderTable,
    records: SchemaRecordsTable,
    catalog_versions: SchemaCatalogVersionsTable,
    catalog_order: SchemaCatalogOrderTable,
    catalog: SchemaCatalogTable,
}

/// One semantic source page is deliberately small enough to move through the
/// later queue boundary without turning a read snapshot into an unbounded job.
pub const ROW_SNAPSHOT_MAX_RECORDS: usize = 256;
/// Maximum authorized text plus per-record identity bytes returned by the
/// server semantic projection.
pub const ROW_SNAPSHOT_MAX_BYTES: usize = 8 * 1024 * 1024;
/// Physical work remains bounded even when RLS makes every examined row hidden.
pub const ROW_SNAPSHOT_MAX_SCAN_BYTES: usize = MAX_SQL_STORED_VALUE_BYTES;

/// The `(tenant, resource)` version-key pair every SQL-domain mutation batch is
/// scoped by. `commit_txn_batch`/`commit_txn_batch_result` are SQL-catalog-only
/// (`verify_batch_is_sql_catalog_only`), and `MutationBatch::validate` (via
/// `validate_operations`) already rejects a `Graph`-scoped batch carrying a
/// `SqlCatalog` operation, so a batch reaching this store is always
/// `MutationScope::Native`. Matched explicitly (never assumed) so a batch that
/// somehow reached here with a graph scope fails closed instead of silently
/// borrowing a graph name as a native resource name.
fn sql_scope_key(batch: &MutationBatch) -> Result<(&str, &str), String> {
    match batch.identity.scope() {
        MutationScope::Native { resource, .. } => {
            Ok((batch.identity.tenant().as_str(), resource.as_str()))
        }
        MutationScope::Graph { .. } => {
            Err("SQL MutationBatch requires a native (non-graph) scope".to_string())
        }
    }
}

/// Failure-injection boundaries proving SQL rows/catalog and coordinator metadata
/// recover as one unit. Production always supplies `None`.
#[cfg(not(any(test, feature = "test-support")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SqlMutationCrashpoint {
    BeforeRows,
    AfterRowsBeforeMetadata,
    BeforeCommit,
    AfterCommitBeforeAck,
}

/// Failure-injection boundaries proving SQL rows/catalog and coordinator metadata
/// recover as one unit. Production always supplies `None`; the test build names
/// them from the store's test crate.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SqlMutationCrashpoint {
    BeforeRows,
    AfterRowsBeforeMetadata,
    BeforeCommit,
    AfterCommitBeforeAck,
}

/// Test seam: the native SQL scope identity of `tenant` over `resource`.
#[cfg(any(test, feature = "test-support"))]
pub fn sql_scope_identity_for_test(
    tenant: &str,
    resource: &str,
) -> Result<MutationScopeIdentity, String> {
    sql_scope_identity(tenant, resource)
}

/// Test seams over the store's private read and commit paths, for the store's
/// test crate. None of them exists in a build without `test-support`.
#[cfg(any(test, feature = "test-support"))]
impl TableStore {
    /// Commit `txn` as `batch` through the batch path with an injected crashpoint
    /// and an overridden result.
    pub fn commit_txn_batch_inner_for_test(
        &self,
        txn: &TableTxn,
        batch: &MutationBatch,
        committed_at_ms: u64,
        crashpoint: Option<SqlMutationCrashpoint>,
        result_override: Option<Vec<u8>>,
    ) -> Result<MutationBatchCommit, String> {
        self.commit_txn_batch_inner(txn, batch, committed_at_ms, crashpoint, result_override)
    }

    /// The bootstrap scope version of this store's authority.
    pub fn bootstrap_scope_version_for_test(&self) -> Result<u64, String> {
        self.authority.bootstrap_scope_version()
    }

    /// One kernel-issued scoped read over this store's owner file.
    pub fn read_for_test(&self) -> Result<SqlRead<'_>, String> {
        self.authority.read()
    }

    /// The schema snapshot of `table` under the read `rtx`.
    pub fn schema_snapshot_in_for_test(
        &self,
        rtx: &SqlRead<'_>,
        table: &str,
    ) -> Result<Option<medulla_tables::migration::SchemaSnapshot>, String> {
        self.schema_snapshot_in(rtx, table)
    }

    /// One bounded row page of `table` under the read `rtx`.
    pub fn row_snapshot_in_for_test(
        &self,
        rtx: &SqlRead<'_>,
        table: &str,
        after_row_id: Option<u64>,
        visibility: Option<&medulla_result_types::row_predicate::RowPredicate>,
    ) -> Result<TableRowSnapshot, String> {
        self.row_snapshot_in(rtx, table, after_row_id, visibility)
    }

    /// The authenticated owner scope schema migrations are bound to.
    pub fn scope_for_test(&self) -> &str {
        &self.scope
    }
}

/// The action an `ON CONFLICT` clause takes for a user-table insert (CONCEPT:MEDULLA-KG.query.delete-returning-sees-row).
/// The store-level mirror of `classify::OnConflictAction` (kept here so the store has
/// no dependency on the SQL classifier layer).
#[derive(Debug, Clone, PartialEq)]
pub enum ConflictAction {
    /// `DO NOTHING` — skip a row that would violate a UNIQUE/PK constraint.
    DoNothing,
    /// `DO UPDATE SET …` — merge these assignments into the conflicting row.
    DoUpdate(serde_json::Map<String, Value>),
}

/// One durable user-table catalog. Cheap to clone (`Arc<SqlAuthority>`), so the
/// served owner-scoped registry can hand the verified tenant+actor's handle to
/// each surface — including an `EdgesTableProvider`-style
/// lazy `TableProvider` (`crate::tables::provider::UserTableProvider`) that holds
/// its own owned handle instead of a borrow. `Debug` is derived because
/// `datafusion::catalog::TableProvider` requires it; the authority's own `Debug`
/// prints its physical identity and nothing that could leak a capability.
#[derive(Debug, Clone)]
pub struct TableStore {
    /// The store's ONE physical/mutation authority (RF-RULING-004). Every read is
    /// a `ScopedRead` it issued and every write an admitted mutation it admitted;
    /// there is no other path to the file.
    authority: Arc<SqlAuthority>,
    /// Process-local coordination seam for source metadata whose durable rows
    /// live in this exact store. Clones share the same lock, so the cached
    /// tenant ACL handle can serialize mutations and serve coherent snapshots
    /// without a second global lock registry.
    source_authority: Arc<RwLock<()>>,
    /// Owner/tenant namespace for secondary-index catalog keys. `open()` keeps
    /// legacy callers isolated to one stable default; multiplexed services use
    /// `open_scoped()` and must provide the authenticated tenant scope.
    index_scope: Arc<String>,
    /// The authenticated owner scope for schema migrations.  `open()` keeps the
    /// historical single-tenant behavior; served callers should use
    /// `open_scoped()` so a migration cannot be replayed against another tenant.
    scope: Arc<str>,
    /// The maintained ANN authority for this physical store (RF-019): the live
    /// generation of every registered `hnsw`/`ivfflat` index. Clones share it,
    /// exactly as they share `authority`, so one opened file has one owner.
    ann: Arc<super::ann_authority::UserAnnAuthority>,
    /// Reserved-but-unissued sequence values, per sequence name (R013.1). A
    /// crash drops them; issuing resumes from the persisted high mark.
    sequence_blocks: Arc<sequence::SequenceBlocks>,
    /// The commit sequence and the ring of recent write sets, shared by every
    /// clone of this store (R002.2).
    occ: Arc<occ::OccLog>,
    /// Test seam: runs inside a commit, see [`commit_hook::CommitHook`].
    #[cfg(any(test, feature = "test-support"))]
    commit_hook: Arc<commit_hook::CommitHook>,
    /// The rows recent commits wrote, by source epoch (R008.2), shared by every clone.
    row_log: Arc<row_log::RowLog>,
    /// The Arrow blocks full reads built (R008.2), shared by every clone.
    column_blocks: Arc<column_blocks::ColumnBlocks>,
    /// Where the row changes of each durable commit go (R015.1); set once by
    /// the server, shared by every clone.
    row_sink: Arc<std::sync::OnceLock<Arc<dyn RowChangeSink>>>,
    /// The pending bound and the metric of the deferred foreign-key pass
    /// (MEDULLA-ENGINE-PARITY-R011.1), shared by every clone.
    deferred_fk: Arc<deferred_fk::DeferredFkState>,
    /// Text-search usage of this tenant's columns (MEDULLA-FEDERATED-QUERY-R077.6.3);
    /// created when the tenant's handle is first opened and shared by every
    /// clone, including a per-read projection that adopts it.
    column_usage: Arc<medulla_table_catalog::column_advice::ColumnUsageCounters>,
    /// The nearest-neighbour ranking one projection carries for a `NEAREST` read
    /// (MEDULLA-FEDERATED-QUERY-R077.5); `None` on a tenant store and on every projection
    /// that serves no `NEAREST` statement.
    nearest: Option<Arc<super::nearest::NearestRanking>>,
    /// Where the SQL sequence functions of one statement over a projection draw from
    /// (MEDULLA-ENGINE-PARITY-R013.2); `None` means this store's own sequences.
    sequence_source: Option<Arc<dyn medulla_tables::sequence::SequenceSource>>,
    /// The relations the engine answers from its own records for one statement
    /// (MEDULLA-TYPED-PACKS-R106.17); `None` on a tenant store.
    system_relations: Option<Arc<dyn medulla_tables::system_relation::SystemRelations>>,
}

/// One row from an immutable redb read snapshot. The physical id is an ordering
/// cursor only; semantic consumers must derive durable identity from the row's
/// declared primary key rather than persisting this allocation detail.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TableSnapshotRow {
    pub row_id: u64,
    pub cells: Vec<Cell>,
}

/// A bounded, point-in-time table page. Schema, schema revision, source
/// authority/epoch, and rows all come from the same redb read transaction.
#[derive(Debug, Clone, PartialEq)]
pub struct TableRowSnapshot {
    pub schema: TableSchema,
    pub schema_revision: u64,
    pub schema_digest: String,
    /// Physical tenant SQL-source identity. A cursor must not cross an owner
    /// file adoption or replacement, even when the logical tenant is reused.
    pub source_authority_digest: [u8; 32],
    /// Tenant-wide SQL source epoch. It advances once in the same fresh owner
    /// write as a catalog mutation, regardless of the mutation's native scope.
    pub source_epoch: u64,
    pub rows: Vec<TableSnapshotRow>,
    /// Exclusive physical-row cursor for the next page. `None` means this read
    /// snapshot reached the end of the table.
    pub next_cursor: Option<u64>,
    /// Encoded bytes for visible rows returned to the caller.
    pub encoded_bytes: usize,
    /// Encoded bytes physically examined under this snapshot. This is never
    /// propagated through the authorized semantic result.
    pub scanned_bytes: usize,
}

/// Declare one legacy schema DDL entrypoint.
///
/// Each is the same three steps — refuse the call when the table is not on the
/// legacy DDL path, open one named maintenance write transaction, and apply the
/// `*_in` operation that owns the change — over a different label, operation and
/// parameter list.
macro_rules! legacy_schema_ddl {
    (
        $(#[$documentation:meta])*
        $name:ident, $label:literal, $apply:ident, $($parameter:ident: $parameter_type:ty),+
    ) => {
        $(#[$documentation])*
        pub fn $name(&self, table: &str, $($parameter: $parameter_type),+) -> Result<(), String> {
            self.ensure_legacy_schema_ddl_allowed(table)?;
            self.authority.maintain($label, table, |wtx| {
                $apply(wtx, self.index_scope(), table, $($parameter),+)?;
                Ok(())
            })
        }
    };
}

impl TableStore {
    /// Open (creating if absent) the user-table store at `path`.
    ///
    /// `verifier` is the composition root's proof authority (RF-RULING-004):
    /// only it may decide that `principal` is entitled to serve this store's
    /// scopes. The proof bytes are opaque here and are never inspected.
    pub fn open(
        path: impl AsRef<Path>,
        verifier: Arc<dyn ScopeGrantVerifier>,
        principal: &str,
        proof: &[u8],
    ) -> Result<Self, String> {
        Self::open_scoped(path, "__legacy_store__", verifier, principal, proof)
    }

    /// Open (creating if absent) a store whose file loses its name as soon as it is open, so that
    /// its rows end with this process (MEDULLA-DURABLE-KERNEL-R959).
    pub fn open_unnamed(
        path: impl AsRef<Path>,
        verifier: Arc<dyn ScopeGrantVerifier>,
        principal: &str,
        proof: &[u8],
    ) -> Result<Self, String> {
        let options = medulla_storage::StoreOpenOptions::default().unnamed();
        let scope = "__legacy_store__".to_string();
        Self::open_with(path.as_ref(), scope, verifier, principal, proof, options)
    }

    /// Copy the committed image of a store from [`Self::open_unnamed`] into the new file
    /// `destination`.
    pub fn copy_unnamed_into(&self, destination: &Path) -> Result<(), String> {
        self.authority.copy_unnamed_into(destination)
    }

    /// Open a store with an explicit owner scope for its secondary-index
    /// catalog. The scope is persisted in every index identity and is checked
    /// on CREATE/read/drop, preventing a cross-tenant name collision when a
    /// physical redb file is shared by more than one owner. It is also the
    /// tenant half of the bootstrap mutation scope every catalog read and every
    /// one-shot DDL/DML maintenance write of this store runs under.
    pub fn open_scoped(
        path: impl AsRef<Path>,
        tenant_scope: impl Into<String>,
        verifier: Arc<dyn ScopeGrantVerifier>,
        principal: &str,
        proof: &[u8],
    ) -> Result<Self, String> {
        let options = medulla_storage::StoreOpenOptions::default();
        let tenant_scope = tenant_scope.into();
        Self::open_with(
            path.as_ref(),
            tenant_scope,
            verifier,
            principal,
            proof,
            options,
        )
    }

    fn open_with(
        path: &Path,
        tenant_scope: String,
        verifier: Arc<dyn ScopeGrantVerifier>,
        principal: &str,
        proof: &[u8],
        options: medulla_storage::StoreOpenOptions,
    ) -> Result<Self, String> {
        // The owner scope is now the mutation TENANT of this store's bootstrap
        // scope, so it has to be a valid `ScopeTenantId` -- non-empty, NUL-free, and
        // free of the path- and address-shaped text `medulla-types` refuses to
        // persist. Checked here so the failure names the argument rather than
        // surfacing from inside the storage kernel.
        medulla_mutation_types::mutation_scope::ScopeTenantId::new(&tenant_scope)
            .map_err(|error| format!("SQL table-store tenant scope is invalid: {error}"))?;
        let authority =
            SqlAuthority::open(path, &tenant_scope, verifier, principal, proof, options)?;
        let opened_at = authority.source_snapshot(&authority.read()?)?.epoch;
        let store = Self {
            authority: Arc::new(authority),
            source_authority: Arc::new(RwLock::new(())),
            index_scope: Arc::new(tenant_scope.clone()),
            scope: Arc::from(tenant_scope),
            ann: Arc::default(),
            sequence_blocks: Arc::default(),
            occ: Arc::new(occ::OccLog::opened_at(opened_at)),
            #[cfg(any(test, feature = "test-support"))]
            commit_hook: Arc::default(),
            row_log: Arc::default(),
            column_blocks: Arc::default(),
            row_sink: Arc::default(),
            deferred_fk: Arc::default(),
            column_usage: Arc::default(),
            nearest: None,
            sequence_source: None,
            system_relations: None,
        };
        store.verify_schema_migrations()?;
        store.restore_ann_generations()?;
        Ok(store)
    }

    /// Copy this store's committed image into the fresh file `destination` for a backup
    /// bundle, returning the number of ledger batches copied.
    pub fn backup_into(&self, destination: &Path) -> Result<u64, String> {
        self.authority.backup_into(destination)
    }

    /// [`Self::backup_into`] for a store file at `path` that nothing in this process has open.
    pub fn backup_closed_file(path: &Path, destination: &Path) -> Result<u64, String> {
        let kernel = medulla_storage::StorageKernel::open_owner::<medulla_storage::SqlOwner>(
            path,
            medulla_storage::PhysicalStoreIdentity::new(
                medulla_storage_schema::sql_names::SQL_PHYSICAL_STORE,
            )?,
            None,
        )?;
        medulla_storage::backup_recovery_store(&kernel, destination).map(|kept| kept.batches)
    }

    /// Open a fresh store at a unique temp path — for tests and ephemeral use.
    ///
    /// Compiled only under `cfg(test)` or the off-by-default `dev-scope-grant`
    /// feature: it supplies its own [`dev_scope_grant`] composition root, and a
    /// production build of this crate must not be able to link one.
    #[cfg(any(test, feature = "dev-scope-grant"))]
    pub fn open_temp() -> Result<(Self, std::path::PathBuf), String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static CTR: AtomicU64 = AtomicU64::new(0);
        let n = CTR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "medulla_sql_tables_{}_{}_{n}.redb",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        ));
        let store = Self::open(
            &path,
            dev_scope_grant::dev_verifier(),
            dev_scope_grant::DEV_PRINCIPAL,
            dev_scope_grant::DEV_PROOF,
        )?;
        Ok((store, path))
    }

    /// The text-search usage counters this store (and every clone) records into.
    pub fn column_usage(&self) -> &Arc<medulla_table_catalog::column_advice::ColumnUsageCounters> {
        &self.column_usage
    }

    /// This store, recording text-search usage into `counters` instead of its own.
    /// A per-read projection adopts its tenant's counters this way.
    #[must_use]
    pub fn with_column_usage(
        mut self,
        counters: Arc<medulla_table_catalog::column_advice::ColumnUsageCounters>,
    ) -> Self {
        self.column_usage = counters;
        self
    }

    /// A handle on this store for ONE statement: it shares the physical store (and so every
    /// row) with `self`, but carries its own maintained-ANN status and receipts and no
    /// nearest ranking. A read projection built once and shared by many statements hands
    /// each of them one of these, so what a statement adopts or ranks stays its own.
    #[must_use]
    pub fn per_call_view(&self) -> Self {
        let mut view = self.clone();
        view.ann = Arc::new(self.ann.fork());
        view.nearest = None;
        view.sequence_source = None;
        view.system_relations = None;
        view
    }

    /// This handle, for a statement that also reads `relations`.
    #[must_use]
    pub fn with_system_relations(
        mut self,
        relations: Arc<dyn medulla_tables::system_relation::SystemRelations>,
    ) -> Self {
        self.system_relations = Some(relations);
        self
    }

    /// The relations of the engine a statement over this handle reads beside the tables.
    pub fn system_relations(
        &self,
    ) -> Option<&Arc<dyn medulla_tables::system_relation::SystemRelations>> {
        self.system_relations.as_ref()
    }

    /// This handle, with the SQL sequence functions drawing from `source`: a projection is a
    /// copy, so a value taken or set in it would never reach the store it copies.
    #[must_use]
    pub fn with_sequence_source(
        mut self,
        source: Arc<dyn medulla_tables::sequence::SequenceSource>,
    ) -> Self {
        self.sequence_source = Some(source);
        self
    }

    /// What `nextval` and `setval` of a statement over this handle draw from.
    pub fn sequence_source(&self) -> Arc<dyn medulla_tables::sequence::SequenceSource> {
        match &self.sequence_source {
            Some(source) => Arc::clone(source),
            None => Arc::new(self.clone()),
        }
    }

    /// What a cached read projection of this store is keyed on: the catalog fingerprint
    /// (the version of every mutation scope and schema catalog the store has bound) and the
    /// SQL source epoch (advanced by every owner-row write, ACL grants included). Either
    /// moving means a commit landed since the projection was built.
    pub fn projection_version(&self) -> Result<(u64, u64), String> {
        let fingerprint = self.catalog_fingerprint()?;
        let rtx = self.authority.read()?;
        let epoch = self.authority.source_snapshot(&rtx)?.epoch;
        Ok((fingerprint, epoch))
    }

    /// The nearest-neighbour ranking this projection carries, if it serves a `NEAREST` read.
    pub fn nearest(&self) -> Option<&Arc<super::nearest::NearestRanking>> {
        self.nearest.as_ref()
    }

    /// This projection, carrying `ranking` for the statement's `NEAREST` calls.
    #[must_use]
    pub fn with_nearest(mut self, ranking: Arc<super::nearest::NearestRanking>) -> Self {
        self.nearest = Some(ranking);
        self
    }

    /// The authenticated owner namespace used by secondary-index DDL. This is
    /// intentionally not derived from an untrusted SQL identifier.
    pub fn index_scope(&self) -> &str {
        self.index_scope.as_str()
    }

    /// Shared process-local coordination for source metadata in this store.
    ///
    /// This is deliberately a lock, not an authorization or ordering claim.
    /// Callers that require cluster-wide serialization must fail closed until
    /// this store is committed through a replicated authority.
    pub fn source_authority_lock(&self) -> Arc<RwLock<()>> {
        Arc::clone(&self.source_authority)
    }

    // ── one-shot DDL (each opens + commits its own txn) ───────────────────────

    /// `CREATE TABLE`: record `schema` in the catalog. `Ok(true)` when created,
    /// `Ok(false)` when it already existed and `if_not_exists` was set.
    pub fn create_table(&self, schema: &TableSchema, if_not_exists: bool) -> Result<bool, String> {
        self.authority
            .maintain("create-table", &schema.name, |wtx| {
                create_in(wtx, self.index_scope(), schema, if_not_exists, true)
            })
    }

    /// Create every table of `schemas`, or none, in one commit.
    pub fn create_tables<'a>(
        &self,
        schemas: impl IntoIterator<Item = &'a TableSchema>,
    ) -> Result<(), String> {
        let mut schemas = schemas.into_iter().peekable();
        let Some(first) = schemas.peek().map(|schema| schema.name.clone()) else {
            return Ok(());
        };
        self.authority.maintain("create-tables", &first, |wtx| {
            for schema in schemas {
                create_in(wtx, self.index_scope(), schema, false, true)?;
            }
            Ok(())
        })
    }

    /// Record an already-validated `schema` in the catalog without re-validating its
    /// foreign-key targets. For internal copies of a store's own schemas into an
    /// ephemeral store (the served-read projection): the copy keeps every constraint,
    /// and the source store validated the schemas when its DDL ran. User DDL goes
    /// through [`Self::create_table`], whose target validation stays fail-closed
    /// (NE-001).
    pub fn create_table_copy(
        &self,
        schema: &TableSchema,
        if_not_exists: bool,
    ) -> Result<bool, String> {
        self.authority
            .maintain("create-table-copy", &schema.name, |wtx| {
                create_in(wtx, self.index_scope(), schema, if_not_exists, false)
            })
    }

    /// `DROP TABLE`: remove the catalog entry, the sequence, and EVERY row.
    pub fn drop_table(&self, name: &str, if_exists: bool) -> Result<bool, String> {
        self.ensure_legacy_schema_ddl_allowed(name)?;
        let dropped = self.authority.maintain("drop-table", name, |wtx| {
            drop_in(wtx, self.index_scope(), name, if_exists)
        })?;
        self.forget_all_sequence_blocks()?;
        Ok(dropped)
    }

    /// `ALTER TABLE ADD COLUMN`: append `column` to the table's schema.
    pub fn add_column(&self, table: &str, column: Column) -> Result<(), String> {
        self.ensure_legacy_schema_ddl_allowed(table)?;
        self.authority.maintain("add-column", table, |wtx| {
            add_column_in(wtx, self.index_scope(), table, &column)?;
            Ok(())
        })
    }

    // Every legacy schema DDL entrypoint is the same three steps — refuse the
    // call when the table is not on the legacy path, open one maintenance write
    // transaction under a named label, and apply the `*_in` operation that owns
    // the change. Only the label, the operation and its extra parameters differ,
    // so the entrypoints are declared rather than written out six times.
    legacy_schema_ddl! {
        /// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `ALTER TABLE DROP COLUMN`: remove `column` from the schema and
        /// drop its cell from every stored row, atomically in one write txn. Errors if the
        /// column (or table) does not exist unless `if_exists`.
        drop_column, "drop-column", drop_column_in, column: &str, if_exists: bool
    }
    legacy_schema_ddl! {
        /// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `ALTER TABLE RENAME COLUMN a TO b`: rename a column in place.
        /// Stored rows are positional so they need no migration. Errors if `from` is absent
        /// or `to` already exists.
        rename_column, "rename-column", rename_column_in, from: &str, to: &str
    }
    legacy_schema_ddl! {
        /// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `ALTER TABLE RENAME TO newtable`: move the table's catalog entry,
        /// sequence, and every stored row's key to `new_name`, atomically. Errors if the
        /// table is absent or `new_name` already exists.
        rename_table, "rename-table", rename_table_in, new_name: &str
    }
    legacy_schema_ddl! {
        /// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `ALTER TABLE ALTER COLUMN col TYPE newtype`: change a column's
        /// declared type and best-effort coerce every stored cell to it, atomically. A cell
        /// that cannot be coerced aborts (and rolls back) the whole change.
        alter_column_type, "alter-column-type", alter_column_type_in, column: &str, new_type: ColumnType
    }
    legacy_schema_ddl! {
        /// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `ALTER TABLE DROP CONSTRAINT name`: drop the named constraint
        /// (matched against Postgres's synthesized names — `<table>_pkey`, `<table>_<col>_key`,
        /// `<table>_<col>_check`, `<table>_<col>_fkey`). Errors if no such constraint
        /// exists unless `if_exists`.
        drop_constraint, "drop-constraint", drop_constraint_in, constraint: &str, if_exists: bool
    }
    legacy_schema_ddl! {
        /// CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001 — `ALTER TABLE ADD CONSTRAINT`: append a table-level
        /// constraint (composite PK/UNIQUE, FOREIGN KEY, or general CHECK) to an
        /// already-created table, atomically. Runs the SAME structural + cross-table
        /// validation `CREATE TABLE` runs (FK target existence/uniqueness, at most one
        /// PK, …) and, for PK/UNIQUE/CHECK, re-validates every EXISTING row against the
        /// new constraint before committing — matching Postgres's `ADD CONSTRAINT`
        /// behavior of refusing to add a constraint the current data already violates.
        add_constraint, "add-constraint", add_constraint_in, constraint: TableConstraint
    }

    // ── catalog reads (own read txn) ──────────────────────────────────────────

    /// The schema of `name`, or `None` if no such user table exists.
    pub fn get_schema(&self, name: &str) -> Result<Option<TableSchema>, String> {
        let rtx = self.authority.read()?;
        let cat = rtx.open_owner_table(CATALOG)?;
        match cat.get(name).map_err(map_err)? {
            Some(v) => {
                let schema: TableSchema = decode_stored(v.value(), "schema")?;
                schema.validate()?;
                Ok(Some(schema))
            }
            None => Ok(None),
        }
    }

    /// The current schema version and digest for a table.  Callers should carry
    /// this snapshot into [`Self::apply_schema_migration`]; the migration's
    /// version/digest pair is an in-transaction CAS precondition that rejects a
    /// stale reader rather than guessing how to merge two schema writers.
    pub fn schema_snapshot(
        &self,
        table: &str,
    ) -> Result<Option<medulla_tables::migration::SchemaSnapshot>, String> {
        let rtx = self.authority.read()?;
        self.schema_snapshot_in(&rtx, table)
    }

    fn schema_snapshot_in(
        &self,
        rtx: &SqlRead<'_>,
        table: &str,
    ) -> Result<Option<medulla_tables::migration::SchemaSnapshot>, String> {
        Ok(self
            .schema_and_snapshot_in(rtx, table)?
            .map(|(_, snapshot)| snapshot))
    }

    fn schema_and_snapshot_in(
        &self,
        rtx: &SqlRead<'_>,
        table: &str,
    ) -> Result<Option<(TableSchema, medulla_tables::migration::SchemaSnapshot)>, String> {
        let catalog = rtx.open_owner_table(CATALOG)?;
        let Some(encoded) = catalog.get(table).map_err(map_err)? else {
            return Ok(None);
        };
        let schema: TableSchema = decode_stored(encoded.value(), "schema")?;
        schema.validate()?;
        let version = rtx
            .open_owner_table(SCHEMA_VERSIONS)?
            .get((self.scope.as_ref(), table))
            .map_err(map_err)?
            .map(|value| value.value())
            .unwrap_or(0);
        let snapshot = medulla_tables::migration::SchemaSnapshot {
            tenant_scope: self.scope.to_string(),
            table: schema.name.clone(),
            version,
            schema_digest: schema.schema_digest()?,
        };
        Ok(Some((schema, snapshot)))
    }

    /// Read one bounded physical-row page together with its exact schema state.
    /// `after_row_id` is exclusive. Every returned id is strictly increasing;
    /// `next_cursor` is the final examined id only when another row exists.
    /// An optional already-authorized visibility predicate is applied inside the
    /// same read transaction before row/byte output accounting, while the hard
    /// physical scan cap still bounds sparse-visibility work.
    pub fn row_snapshot(
        &self,
        table: &str,
        after_row_id: Option<u64>,
        visibility: Option<&medulla_result_types::row_predicate::RowPredicate>,
    ) -> Result<TableRowSnapshot, String> {
        let rtx = self.authority.read()?;
        self.row_snapshot_in(&rtx, table, after_row_id, visibility)
    }

    fn row_snapshot_in(
        &self,
        rtx: &SqlRead<'_>,
        table: &str,
        after_row_id: Option<u64>,
        visibility: Option<&medulla_result_types::row_predicate::RowPredicate>,
    ) -> Result<TableRowSnapshot, String> {
        let (schema, snapshot) = self
            .schema_and_snapshot_in(rtx, table)?
            .ok_or_else(|| format!("table `{table}` does not exist"))?;
        let source = self.authority.source_snapshot(rtx)?;
        let Some(first_row_id) = after_row_id.map_or(Some(0), |row_id| row_id.checked_add(1))
        else {
            return Ok(TableRowSnapshot {
                schema,
                schema_revision: snapshot.version,
                schema_digest: snapshot.schema_digest,
                source_authority_digest: source.authority_digest,
                source_epoch: source.epoch,
                rows: Vec::new(),
                next_cursor: None,
                encoded_bytes: 0,
                scanned_bytes: 0,
            });
        };
        let rows_table = rtx.open_owner_table(ROWS)?;
        let (rows, next_cursor, encoded_bytes, scanned_bytes) =
            read_snapshot_rows(&rows_table, table, &schema, first_row_id, visibility)?;
        Ok(TableRowSnapshot {
            schema,
            schema_revision: snapshot.version,
            schema_digest: snapshot.schema_digest,
            source_authority_digest: source.authority_digest,
            source_epoch: source.epoch,
            rows,
            next_cursor,
            encoded_bytes,
            scanned_bytes,
        })
    }

    /// Current authoritative schema version for one table.  Tables created by
    /// older engine versions have an implicit version zero until their first
    /// governed migration commits.
    pub fn schema_version(&self, table: &str) -> Result<u64, String> {
        let rtx = self.authority.read()?;
        let versions = rtx.open_owner_table(SCHEMA_VERSIONS)?;
        Ok(versions
            .get((self.scope.as_ref(), table))
            .map_err(map_err)?
            .map(|value| value.value())
            .unwrap_or(0))
    }

    /// Current catalog-wide schema version for this store scope.  It advances
    /// exactly once for every committed migration and is suitable as a cache
    /// invalidation token for readers that materialize more than one table.
    pub fn schema_catalog_version(&self) -> Result<u64, String> {
        let rtx = self.authority.read()?;
        let versions = rtx.open_owner_table(SCHEMA_CATALOG_VERSIONS)?;
        Ok(versions
            .get(self.scope.as_ref())
            .map_err(map_err)?
            .map(|value| value.value())
            .unwrap_or(0))
    }

    fn ensure_legacy_schema_ddl_allowed(&self, table: &str) -> Result<(), String> {
        let version = self.schema_version(table)?;
        if version > 0 {
            return Err(format!(
                "table `{table}` has governed schema version {version}; use apply_schema_migration instead of legacy ALTER/DROP DDL"
            ));
        }
        Ok(())
    }

    /// Apply one forward-only schema migration as one redb transaction.  The
    /// schema/catalog, row coercions, dependency checks, migration record, and
    /// version CAS all commit together or none of them commit.
    pub fn apply_schema_migration(
        &self,
        migration: &SchemaMigration,
    ) -> Result<SchemaMigrationApply, String> {
        self.authority
            .maintain("schema-migration", &migration.migration_id, |wtx| {
                apply_schema_migration_in(wtx, self.scope.as_ref(), migration)
            })
    }

    /// Return the durable ordered migration chain for `table`, oldest first.
    /// The records are immutable; callers can use the checksums as a compact
    /// audit/provenance proof without retrieving row data.
    pub fn schema_migrations(&self, table: &str) -> Result<Vec<SchemaMigrationRecord>, String> {
        let rtx = self.authority.read()?;
        let order = rtx.open_owner_table(SCHEMA_MIGRATION_ORDER)?;
        let records = rtx.open_owner_table(SCHEMA_MIGRATIONS)?;
        let mut out = Vec::new();
        for row in order
            .range((self.scope.as_ref(), table, 0u64)..=(self.scope.as_ref(), table, u64::MAX))
            .map_err(map_err)?
        {
            let (_, id) = row.map_err(map_err)?;
            let id = id.value();
            let bytes = records
                .get((self.scope.as_ref(), table, id))
                .map_err(map_err)?
                .ok_or_else(|| {
                    format!("schema migration order points to missing record `{table}/{id}`")
                })?;
            out.push(decode_stored::<SchemaMigrationRecord>(
                bytes.value(),
                "schema migration record",
            )?);
        }
        Ok(out)
    }

    /// Verify the complete schema migration chain after opening a database.
    /// The chain must have
    /// contiguous versions, matching checksums, matching tenant/table bindings,
    /// and a final digest equal to the catalog schema.  This is intentionally
    /// fail-closed: a corrupt or partially copied migration catalog prevents a
    /// store from serving stale schema state.
    pub fn verify_schema_migrations(&self) -> Result<(), String> {
        let rtx = self.authority.read()?;
        let tables = self.open_schema_migration_tables(&rtx)?;
        let catalog_records = self.build_schema_migration_record_map(&tables.records)?;
        self.verify_schema_catalog_order_chain(
            &tables.catalog_versions,
            &tables.catalog_order,
            &catalog_records,
        )?;
        self.verify_schema_version_chains(
            &tables.versions,
            &tables.catalog,
            &tables.order,
            &tables.records,
        )?;
        Ok(())
    }

    /// Opens every table `verify_schema_migrations` needs.
    ///
    /// It used to tolerate any of the six being absent, with a per-table
    /// fallback that decided whether the absence was an old store or
    /// corruption. The storage kernel materializes the whole declared
    /// `OwnerLayout::Sql` census when the file is created and re-validates it on
    /// every open (`validate_live_recovery_store`), so a missing owner table now
    /// fails closed before any SQL code runs: the orphan-catalog reasoning has
    /// exactly one owner, and it is no longer here.
    fn open_schema_migration_tables(
        &self,
        rtx: &SqlRead<'_>,
    ) -> Result<SchemaMigrationTables, String> {
        Ok(SchemaMigrationTables {
            versions: rtx.open_owner_table(SCHEMA_VERSIONS)?,
            order: rtx.open_owner_table(SCHEMA_MIGRATION_ORDER)?,
            records: rtx.open_owner_table(SCHEMA_MIGRATIONS)?,
            catalog_versions: rtx.open_owner_table(SCHEMA_CATALOG_VERSIONS)?,
            catalog_order: rtx.open_owner_table(SCHEMA_CATALOG_ORDER)?,
            catalog: rtx.open_owner_table(CATALOG)?,
        })
    }

    /// Validates every migration record's scope binding, identity, and
    /// digest chain (CONCEPT unchanged), returning the `(scope, table,
    /// migration_id) -> catalog_version` map the two verification passes
    /// below need. The transient duplicate-catalog-version detector
    /// (`catalog_identities` in the pre-extraction code) stays local: it is
    /// consulted nowhere after this loop, exactly as before.
    fn build_schema_migration_record_map(
        &self,
        records: &SchemaRecordsTable,
    ) -> Result<HashMap<(String, String, String), u64>, String> {
        let mut catalog_records: HashMap<(String, String, String), u64> = HashMap::new();
        let mut catalog_identities: HashMap<(String, u64), (String, String)> = HashMap::new();
        for row in records.iter().map_err(map_err)? {
            let (key, value) = row.map_err(map_err)?;
            let (scope, table, migration_id) = key.value();
            if scope != self.scope.as_ref() {
                return Err(format!(
                    "schema migration record `{scope}/{table}/{migration_id}` is bound to another scope"
                ));
            }
            let record: SchemaMigrationRecord =
                decode_stored(value.value(), "schema migration record")?;
            verify_migration_record(
                &record,
                scope,
                table,
                record.migration.target_schema_version,
            )?;
            if record.migration.migration_id != migration_id {
                return Err(format!(
                    "schema migration record key `{migration_id}` does not match its immutable identity"
                ));
            }
            let record_key = (
                scope.to_string(),
                table.to_string(),
                migration_id.to_string(),
            );
            if catalog_records
                .insert(record_key.clone(), record.catalog_version)
                .is_some()
            {
                return Err(format!(
                    "duplicate schema migration record identity `{scope}/{table}/{migration_id}`"
                ));
            }
            if catalog_identities
                .insert(
                    (scope.to_string(), record.catalog_version),
                    (table.to_string(), migration_id.to_string()),
                )
                .is_some()
            {
                return Err(format!(
                    "duplicate schema catalog version {} in scope `{scope}`",
                    record.catalog_version
                ));
            }
        }
        Ok(catalog_records)
    }

    /// Validates that every scope's catalog-version chain in
    /// `catalog_order`/`catalog_versions` is contiguous from 1 and each
    /// entry resolves back to a record in `catalog_records`.
    fn verify_schema_catalog_order_chain(
        &self,
        catalog_versions: &SchemaCatalogVersionsTable,
        catalog_order: &SchemaCatalogOrderTable,
        catalog_records: &HashMap<(String, String, String), u64>,
    ) -> Result<(), String> {
        for row in catalog_versions.iter().map_err(map_err)? {
            let (scope, version) = row.map_err(map_err)?;
            if scope.value() != self.scope.as_ref() {
                return Err(format!(
                    "schema catalog version is bound to scope `{}`, not `{}`",
                    scope.value(),
                    self.scope
                ));
            }
            let current_catalog_version = version.value();
            if current_catalog_version == 0
                && catalog_records
                    .keys()
                    .any(|(record_scope, _, _)| record_scope == scope.value())
            {
                return Err(format!(
                    "schema catalog scope `{}` has records but remains at version zero",
                    scope.value()
                ));
            }
            Self::verify_schema_catalog_order_chain_for_scope(
                scope.value(),
                current_catalog_version,
                catalog_order,
                catalog_records,
            )?;
        }
        Ok(())
    }

    /// The inner per-scope walk of `verify_schema_catalog_order_chain`:
    /// every catalog version from 1 to `current_catalog_version` must chain
    /// to a real, matching migration record.
    fn verify_schema_catalog_order_chain_for_scope(
        scope: &str,
        current_catalog_version: u64,
        catalog_order: &SchemaCatalogOrderTable,
        catalog_records: &HashMap<(String, String, String), u64>,
    ) -> Result<(), String> {
        for expected_catalog_version in 1..=current_catalog_version {
            let identity = catalog_order
                .get((scope, expected_catalog_version))
                .map_err(map_err)?
                .ok_or_else(|| {
                    format!("schema catalog version chain has a gap at {expected_catalog_version}")
                })?;
            let (table, migration_id) = identity
                .value()
                .split_once('\0')
                .ok_or_else(|| "schema catalog order contains an invalid identity".to_string())?;
            let record_key = (
                scope.to_string(),
                table.to_string(),
                migration_id.to_string(),
            );
            if catalog_records.get(&record_key) != Some(&expected_catalog_version) {
                return Err(format!(
                    "schema catalog order points to missing or mismatched migration `{table}/{migration_id}`"
                ));
            }
        }
        Ok(())
    }

    /// Validates every table's per-column schema-version chain: contiguous
    /// versions walking backward from `current_version`, each migration's
    /// digest linking to the next, and the chain terminating at the live
    /// catalog schema's digest.
    fn verify_schema_version_chains(
        &self,
        versions: &SchemaVersionsTable,
        catalog: &SchemaCatalogTable,
        order: &SchemaOrderTable,
        records: &SchemaRecordsTable,
    ) -> Result<(), String> {
        for row in versions.iter().map_err(map_err)? {
            let (key, version) = row.map_err(map_err)?;
            let (scope, table) = key.value();
            if scope != self.scope.as_ref() {
                return Err(format!(
                    "schema version catalog is bound to scope `{scope}`, not `{}`",
                    self.scope
                ));
            }
            Self::verify_schema_version_chain_for_table(
                scope,
                table,
                version.value(),
                catalog,
                order,
                records,
            )?;
        }
        Ok(())
    }

    /// The inner per-`(scope, table)` check of `verify_schema_version_chains`:
    /// resolve the live catalog schema's starting digest, walk the migration
    /// chain backward against it, then confirm the chain begins at version 0.
    fn verify_schema_version_chain_for_table(
        scope: &str,
        table: &str,
        current_version: u64,
        catalog: &SchemaCatalogTable,
        order: &SchemaOrderTable,
        records: &SchemaRecordsTable,
    ) -> Result<(), String> {
        let schema_bytes = catalog
            .get(table)
            .map_err(map_err)?
            .ok_or_else(|| format!("schema version references missing table `{table}`"))?;
        let schema = decode_stored::<TableSchema>(schema_bytes.value(), "schema")?;
        schema.validate()?;
        let previous_digest = schema.schema_digest()?;
        Self::verify_schema_migration_digest_chain(
            scope,
            table,
            current_version,
            previous_digest,
            order,
            records,
        )?;
        Self::verify_schema_chain_starts_at_zero(scope, table, current_version, order, records)
    }

    /// Walks the migration chain for `(scope, table)` backward from
    /// `current_version` to 1, confirming versions are contiguous and each
    /// migration's target digest links to the previous step (ending at the
    /// live catalog schema's digest, passed in as the initial
    /// `previous_digest`).
    fn verify_schema_migration_digest_chain(
        scope: &str,
        table: &str,
        current_version: u64,
        mut previous_digest: String,
        order: &SchemaOrderTable,
        records: &SchemaRecordsTable,
    ) -> Result<(), String> {
        for expected_version in (1..=current_version).rev() {
            previous_digest = Self::verify_one_schema_migration_step(
                scope,
                table,
                expected_version,
                previous_digest,
                order,
                records,
            )?;
        }
        Ok(())
    }

    /// One step of `verify_schema_migration_digest_chain`: resolve the
    /// migration recorded at `expected_version`, confirm its identity, and
    /// confirm its target digest links to `previous_digest`. Returns the
    /// next `previous_digest` for the walk to continue with.
    fn verify_one_schema_migration_step(
        scope: &str,
        table: &str,
        expected_version: u64,
        previous_digest: String,
        order: &SchemaOrderTable,
        records: &SchemaRecordsTable,
    ) -> Result<String, String> {
        let record =
            Self::resolve_schema_migration_record(scope, table, expected_version, order, records)?;
        if record.migration.target_schema_digest != previous_digest {
            return Err(format!(
                "schema migration chain for `{table}` does not terminate at the catalog digest"
            ));
        }
        Ok(record.migration.expected_schema_digest.clone())
    }

    /// Resolves and identity-checks the migration recorded for `(scope,
    /// table, expected_version)`: the order chain must point to a record
    /// that exists and whose own migration_id matches.
    fn resolve_schema_migration_record(
        scope: &str,
        table: &str,
        expected_version: u64,
        order: &SchemaOrderTable,
        records: &SchemaRecordsTable,
    ) -> Result<SchemaMigrationRecord, String> {
        let migration_id = order
            .get((scope, table, expected_version))
            .map_err(map_err)?
            .ok_or_else(|| {
                format!(
                    "schema migration chain for `{table}` has a version gap at {expected_version}"
                )
            })?;
        let migration_id = migration_id.value();
        let bytes = records
            .get((scope, table, migration_id))
            .map_err(map_err)?
            .ok_or_else(|| {
                format!("schema migration order for `{table}` points to missing `{migration_id}`")
            })?;
        let record: SchemaMigrationRecord =
            decode_stored(bytes.value(), "schema migration record")?;
        verify_migration_record(&record, scope, table, expected_version)?;
        if record.migration.migration_id != migration_id {
            return Err(format!(
                "schema migration order for `{table}` maps version {expected_version} to a different record identity"
            ));
        }
        Ok(record)
    }

    /// The `current_version == 0` case is trivially valid (no chain to
    /// check); otherwise the first migration in the chain must start at
    /// schema version 0.
    fn verify_schema_chain_starts_at_zero(
        scope: &str,
        table: &str,
        current_version: u64,
        order: &SchemaOrderTable,
        records: &SchemaRecordsTable,
    ) -> Result<(), String> {
        if current_version == 0 {
            return Ok(());
        }
        let first = order
            .get((scope, table, 1u64))
            .map_err(map_err)?
            .ok_or_else(|| format!("schema migration chain for `{table}` starts with a gap"))?;
        let record = records
            .get((scope, table, first.value()))
            .map_err(map_err)?
            .ok_or_else(|| format!("schema migration chain for `{table}` has no first record"))?;
        let first: SchemaMigrationRecord =
            decode_stored(record.value(), "schema migration record")?;
        if first.migration.expected_schema_version != 0 {
            return Err(format!(
                "schema migration chain for `{table}` does not begin at version zero"
            ));
        }
        Ok(())
    }

    /// Every key of one owner catalog table, sorted, under the collection budget.
    ///
    /// The catalogs that are pure name sets (`__sql_catalog__`,
    /// `__sql_extensions__`) are enumerated identically; only the table differs.
    fn list_owner_keys<V: redb::Value + 'static>(
        &self,
        definition: TableDefinition<'static, &'static str, V>,
    ) -> Result<Vec<String>, String> {
        let rtx = self.authority.read()?;
        let catalog = rtx.open_owner_table(definition)?;
        let mut names = Vec::new();
        let mut count = 0usize;
        let mut bytes = 0usize;
        for row in catalog.iter().map_err(map_err)? {
            let (key, _) = row.map_err(map_err)?;
            account_collection(&mut count, &mut bytes, key.value().len())?;
            names.push(key.value().to_string());
        }
        names.sort();
        Ok(names)
    }

    /// Every decoded value of one owner catalog table, in stable key order,
    /// under the collection budget.
    ///
    /// The catalogs that store an encoded plan per name (ANN indexes,
    /// hypertables) are enumerated identically; only the table, the stored type
    /// and the decode label differ.
    fn list_owner_values<T: serde::de::DeserializeOwned>(
        &self,
        definition: TableDefinition<'static, &'static str, &'static [u8]>,
        kind: &'static str,
    ) -> Result<Vec<T>, String> {
        let rtx = self.authority.read()?;
        let catalog = rtx.open_owner_table(definition)?;
        let mut rows = Vec::new();
        let mut count = 0usize;
        let mut bytes = 0usize;
        for row in catalog.iter().map_err(map_err)? {
            let (key, value) = row.map_err(map_err)?;
            let added = key
                .value()
                .len()
                .checked_add(value.value().len())
                .ok_or_else(|| "SQL collection byte limit exceeded".to_string())?;
            account_collection(&mut count, &mut bytes, added)?;
            rows.push((
                key.value().to_string(),
                decode_stored::<T>(value.value(), kind)?,
            ));
        }
        rows.sort_by(|left, right| left.0.cmp(&right.0));
        Ok(rows.into_iter().map(|(_, plan)| plan).collect())
    }

    /// The names of every user table (sorted for determinism).
    pub fn list_tables(&self) -> Result<Vec<String>, String> {
        self.list_owner_keys(CATALOG)
    }

    /// Every row of `table`, each a schema-aligned `Vec<Cell>` (NULL-padded to the
    /// current schema width). Errors if the table does not exist.
    pub fn scan(&self, table: &str) -> Result<Vec<Vec<Cell>>, String> {
        let rows = self.scan_rows(table)?;
        Ok(rows.into_iter().map(|(_, cells)| cells).collect())
    }

    /// [`Self::scan`] with each row's physical row id.
    pub fn scan_rows(&self, table: &str) -> Result<Vec<(u64, Vec<Cell>)>, String> {
        let schema = self
            .get_schema(table)?
            .ok_or_else(|| format!("table `{table}` does not exist"))?;
        let width = schema.columns().len();
        let rtx = self.authority.read()?;
        // The physical row table is created lazily on the first committed INSERT; a
        // table that only ever had its schema created (or whose inserts rolled back)
        // has no `__sql_rows__` table yet → an empty scan, not an error.
        let rows = rtx.open_owner_table(ROWS)?;
        let mut out = Vec::new();
        let mut encoded_bytes = 0usize;
        for r in rows
            .range((table, 0u64)..=(table, u64::MAX))
            .map_err(map_err)?
        {
            let (key, v) = r.map_err(map_err)?;
            encoded_bytes = encoded_bytes
                .checked_add(v.value().len())
                .filter(|bytes| *bytes <= MAX_SQL_SCAN_BYTES)
                .ok_or_else(|| "SQL scan response exceeds resource limits".to_string())?;
            if out.len() >= MAX_SQL_SCAN_ROWS {
                return Err("SQL scan row limit exceeded".to_string());
            }
            let mut cells: Vec<Cell> = decode_stored(v.value(), "row")?;
            if cells.len() < width {
                cells.resize(width, Cell::Null);
            }
            out.push((key.value().1, cells));
        }
        Ok(out)
    }

    /// A single row by its PHYSICAL rowid — a true redb POINT GET (CONCEPT:MEDULLA-KG.query.register-user-tables-alongside),
    /// O(log n) via the B-tree rather than [`Self::scan`]'s full O(n) table walk.
    /// `Ok(None)` when no row lives at `rowid` (never allocated, or since removed —
    /// rowids are never reused, see the module doc). NULL-padded to the current
    /// schema width, exactly like `scan`.
    ///
    /// The only place a caller computes a TARGET `rowid` from a SQL value is
    /// `crate::tables::provider::UserTableProvider`, which maps a `SERIAL` column's
    /// value back to `rowid` (`value - 1`, CONCEPT:MEDULLA-KG.query.register-each-user-table) and then RE-CHECKS the
    /// fetched row's own cell before trusting it — a caller MAY supply (INSERT) or
    /// later (UPDATE) an explicit value into a nominally-`SERIAL` column, same as
    /// Postgres, which would otherwise silently diverge that mapping for one row.
    /// This method itself makes no such assumption; it is a plain point lookup.
    pub fn get_row(&self, table: &str, rowid: u64) -> Result<Option<Vec<Cell>>, String> {
        let schema = self
            .get_schema(table)?
            .ok_or_else(|| format!("table `{table}` does not exist"))?;
        let width = schema.columns().len();
        let rtx = self.authority.read()?;
        // Mirrors `scan`: no committed INSERT yet ⇒ no physical row table ⇒ no row.
        let rows = rtx.open_owner_table(ROWS)?;
        match rows.get((table, rowid)).map_err(map_err)? {
            Some(v) => {
                let mut cells: Vec<Cell> = decode_stored(v.value(), "row")?;
                if cells.len() < width {
                    cells.resize(width, Cell::Null);
                }
                Ok(Some(cells))
            }
            None => Ok(None),
        }
    }

    // ── one-shot DML (each opens + commits its own txn) ───────────────────────

    /// `INSERT INTO table (cols...) VALUES ...` with constraints (CONCEPT:MEDULLA-KG.query.register-each-user-table):
    /// NOT NULL, DEFAULT, SERIAL, PK/UNIQUE uniqueness, CHECK. Returns the row count.
    pub fn insert_rows(
        &self,
        table: &str,
        col_order: &[String],
        rows: &[Vec<Value>],
    ) -> Result<usize, String> {
        Ok(self.insert_rows_returning(table, col_order, rows)?.len())
    }

    /// `INSERT …` returning the inserted rows' typed cells (CONCEPT:MEDULLA-KG.query.delete-returning-sees-row RETURNING).
    pub fn insert_rows_returning(
        &self,
        table: &str,
        col_order: &[String],
        rows: &[Vec<Value>],
    ) -> Result<Vec<Vec<Cell>>, String> {
        self.authority.maintain("insert-rows", table, |wtx| {
            let inserted = insert_in(wtx, self.index_scope(), table, col_order, rows)?;
            let mut pending = deferred_fk::DeferredFkPending::default();
            pending.record_insert(&self.deferred_fk, wtx, table, &inserted)?;
            pending.finish(&self.deferred_fk, wtx, self.index_scope())?;
            Ok(inserted)
        })
    }

    /// `INSERT … ON CONFLICT (…) DO NOTHING|DO UPDATE` (CONCEPT:MEDULLA-KG.query.delete-returning-sees-row). Returns the
    /// rows inserted-or-updated (for `RETURNING`).
    pub fn insert_rows_on_conflict(
        &self,
        table: &str,
        col_order: &[String],
        rows: &[Vec<Value>],
        action: &ConflictAction,
    ) -> Result<Vec<Vec<Cell>>, String> {
        self.authority
            .maintain("insert-rows-on-conflict", table, |wtx| {
                let written =
                    insert_on_conflict_in(wtx, self.index_scope(), table, col_order, rows, action)?;
                let mut pending = deferred_fk::DeferredFkPending::default();
                pending.record_insert(&self.deferred_fk, wtx, table, &written)?;
                pending.finish(&self.deferred_fk, wtx, self.index_scope())?;
                Ok(written)
            })
    }

    /// `UPDATE table SET <set> WHERE <predicate>` with constraint re-validation
    /// (CONCEPT:MEDULLA-KG.query.compound-predicate-decode — a compound predicate evaluated per row inside the txn).
    pub fn update_where(
        &self,
        table: &str,
        set: &serde_json::Map<String, Value>,
        selector: &medulla_result_types::row_predicate::RowPredicate,
    ) -> Result<usize, String> {
        Ok(self.update_where_returning(table, set, selector)?.len())
    }

    /// `UPDATE … WHERE …` returning the post-update rows (CONCEPT:MEDULLA-KG.query.delete-returning-sees-row RETURNING).
    pub fn update_where_returning(
        &self,
        table: &str,
        set: &serde_json::Map<String, Value>,
        selector: &medulla_result_types::row_predicate::RowPredicate,
    ) -> Result<Vec<Vec<Cell>>, String> {
        self.authority.maintain("update-rows", table, |wtx| {
            let changes = update_rows_in(wtx, self.index_scope(), table, set, selector)?;
            let mut pending = deferred_fk::DeferredFkPending::default();
            pending.record_update(&self.deferred_fk, wtx, table, &changes)?;
            pending.finish(&self.deferred_fk, wtx, self.index_scope())?;
            Ok(changes.into_iter().map(|(_, new)| new).collect())
        })
    }

    /// `DELETE FROM table WHERE <predicate>` (CONCEPT:MEDULLA-KG.query.compound-predicate-decode). Returns rows removed.
    pub fn delete_where(
        &self,
        table: &str,
        selector: &medulla_result_types::row_predicate::RowPredicate,
    ) -> Result<usize, String> {
        Ok(self.delete_where_returning(table, selector)?.len())
    }

    /// `DELETE … WHERE …` returning the removed rows as they were BEFORE removal
    /// (CONCEPT:MEDULLA-KG.query.delete-returning-sees-row RETURNING).
    pub fn delete_where_returning(
        &self,
        table: &str,
        selector: &medulla_result_types::row_predicate::RowPredicate,
    ) -> Result<Vec<Vec<Cell>>, String> {
        self.authority.maintain("delete-rows", table, |wtx| {
            let removed = delete_in(wtx, self.index_scope(), table, selector)?;
            let mut pending = deferred_fk::DeferredFkPending::default();
            pending.record_delete(&self.deferred_fk, wtx, table, &removed)?;
            pending.finish(&self.deferred_fk, wtx, self.index_scope())?;
            Ok(removed)
        })
    }

    // ── SQL:2023 SQL/PGQ property-graph catalog ──────────────────────────────
    //
    // A property graph is a catalog object of THIS relational catalog, so its
    // durable record is written by the same SQL catalog write transaction as a
    // table or a view — never by a second database, store, or authority. The
    // graph name shares the table/view namespace, and an admitted graph fences
    // DDL on every base relation it pins.

    /// `CREATE PROPERTY GRAPH`: admit `definition` against this store's exact
    /// relation snapshot and persist the resulting catalog record. `owner` is
    /// the already-resolved concrete owner, never `CURRENT_USER` text.
    pub fn create_property_graph(
        &self,
        tenant_scope: &str,
        definition: &PropertyGraphDefinition,
        owner: &str,
    ) -> Result<PropertyGraphCatalogRecord, String> {
        if definition.tenant_scope != tenant_scope {
            return Err("property graph operation scope does not match its definition".to_string());
        }
        self.authority
            .maintain("create-property-graph", owner, |wtx| {
                let input = relation_catalog_input_in(wtx, self.index_scope())?;
                let record = property_graph_persist::create_property_graph_in(
                    wtx, owner, &input, definition,
                )?;
                Ok(record)
            })
    }

    /// `ALTER PROPERTY GRAPH`: rebuild the definition and re-admit it under the
    /// same stable object id. `actor` resolves `OWNER TO CURRENT_USER` and
    /// `OWNER TO SESSION_USER`. `Ok(None)` only for `IF EXISTS` on an absent
    /// graph.
    pub fn alter_property_graph(
        &self,
        tenant_scope: &str,
        name: &SqlName,
        if_exists: bool,
        action: &AlterPropertyGraphAction,
        actor: &str,
    ) -> Result<Option<PropertyGraphCatalogRecord>, String> {
        self.authority
            .maintain("alter-property-graph", actor, |wtx| {
                let input = relation_catalog_input_in(wtx, self.index_scope())?;
                let record = property_graph_persist::alter_property_graph_in(
                    wtx,
                    actor,
                    &input,
                    AlterRequest {
                        tenant_scope,
                        name,
                        if_exists,
                        action,
                    },
                )?;
                Ok(record)
            })
    }

    /// `DROP PROPERTY GRAPH`: remove the named graphs, returning how many rows
    /// were removed.
    pub fn drop_property_graph(
        &self,
        tenant_scope: &str,
        names: &[SqlName],
        if_exists: bool,
        behavior: DropBehavior,
    ) -> Result<usize, String> {
        self.authority
            .maintain("drop-property-graph", tenant_scope, |wtx| {
                property_graph_persist::drop_property_graphs_in(
                    wtx,
                    tenant_scope,
                    names,
                    if_exists,
                    behavior,
                )
            })
    }

    /// The admitted catalog record for `name`, or `None` when no such graph
    /// exists in this tenant catalog. This is the authoritative resolution a
    /// `GRAPH_TABLE` read lowers against.
    pub fn property_graph(
        &self,
        tenant_scope: &str,
        name: &SqlName,
    ) -> Result<Option<PropertyGraphCatalogRecord>, String> {
        let rtx = self.authority.read()?;
        property_graph_persist::property_graph_snapshot(&rtx, tenant_scope, name)
    }

    /// Re-verify that every base relation a record pins still carries EXACTLY
    /// the schema digest it was admitted against.
    ///
    /// The base-DDL fence already prevents that drift, so this is defence in
    /// depth rather than the primary control: it is what makes a read fail
    /// closed if the fence is ever bypassed, and it is the only check that does
    /// not trust the pinned `catalog_revision`, which is a weak signal for a
    /// table that has never been through a governed migration.
    pub fn verify_property_graph_dependencies(
        &self,
        record: &PropertyGraphCatalogRecord,
    ) -> Result<(), String> {
        for dependency in &record.dependencies {
            let relation = dependency.name.object.value();
            let schema = self
                .get_schema(relation)?
                .ok_or_else(|| format!("base relation `{relation}` no longer exists"))?;
            if schema.schema_digest()? != dependency.schema_digest {
                return Err(format!(
                    "base relation `{relation}` changed since the property graph was admitted"
                ));
            }
        }
        Ok(())
    }

    /// Every admitted property-graph name (sorted for determinism).
    pub fn list_property_graphs(&self) -> Result<Vec<String>, String> {
        let rtx = self.authority.read()?;
        property_graph_persist::list_property_graphs_snapshot(&rtx)
    }

    /// Complete internal graph catalog for one verified tenant scope. Serving
    /// surfaces must filter these records before exposing metadata.
    pub fn list_property_graph_records(
        &self,
        tenant_scope: &str,
    ) -> Result<Vec<PropertyGraphCatalogRecord>, String> {
        let rtx = self.authority.read()?;
        property_graph_persist::list_property_graph_records_snapshot(&rtx, tenant_scope)
    }

    // ── view catalog (CONCEPT:MEDULLA-KG.query.create-drop-view) ─────────────────────────────────────────

    /// `CREATE [OR REPLACE] VIEW name AS <select>`: record `select_sql` in the view
    /// catalog. Errors if the name already exists and `or_replace` is false, or if a
    /// user table already claims the name (a view and a table cannot share a name).
    pub fn create_view(
        &self,
        name: &str,
        select_sql: &str,
        or_replace: bool,
    ) -> Result<(), String> {
        self.authority.maintain("create-view", name, |wtx| {
            create_view_in(wtx, name, select_sql, or_replace)?;
            Ok(())
        })
    }

    /// `DROP VIEW [IF EXISTS] name`: remove the view catalog entry. `Ok(true)` when a
    /// view was removed, `Ok(false)` when absent and `if_exists` was set.
    pub fn drop_view(&self, name: &str, if_exists: bool) -> Result<bool, String> {
        self.authority
            .maintain("drop-view", name, |wtx| drop_view_in(wtx, name, if_exists))
    }

    /// The stored SELECT text of view `name`, or `None` if no such view exists.
    pub fn get_view(&self, name: &str) -> Result<Option<String>, String> {
        let rtx = self.authority.read()?;
        let views = rtx.open_owner_table(VIEWS)?;
        Ok(views
            .get(name)
            .map_err(map_err)?
            .map(|v| v.value().to_string()))
    }

    /// The materialized view `name`, or `None` when no such view exists
    /// (MEDULLA-ENGINE-PARITY-R014.1).
    pub fn get_matview(
        &self,
        name: &str,
    ) -> Result<Option<medulla_table_catalog::matview::MatViewSpec>, String> {
        let rtx = self.authority.read()?;
        let matviews = rtx.open_owner_table(MATVIEWS)?;
        match matviews.get(name).map_err(map_err)? {
            Some(v) => decode_stored(v.value(), "matview").map(Some),
            None => Ok(None),
        }
    }

    /// Every view as `(name, select_sql)` (sorted by name for determinism).
    pub fn list_views(&self) -> Result<Vec<(String, String)>, String> {
        let rtx = self.authority.read()?;
        let views = rtx.open_owner_table(VIEWS)?;
        let mut out = Vec::new();
        let mut count = 0usize;
        let mut bytes = 0usize;
        for row in views.iter().map_err(map_err)? {
            let (key, value) = row.map_err(map_err)?;
            let added = key
                .value()
                .len()
                .checked_add(value.value().len())
                .ok_or_else(|| "SQL collection byte limit exceeded".to_string())?;
            account_collection(&mut count, &mut bytes, added)?;
            out.push((key.value().to_string(), value.value().to_string()));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    // ── extension catalog (CONCEPT:MEDULLA-KG.query.create-drop-extension-over) ────────────────────────────────────

    /// `CREATE EXTENSION [IF NOT EXISTS] name`: record `name` as enabled. `Ok(true)`
    /// when newly enabled, `Ok(false)` when it was already enabled (idempotent — no
    /// error even without `IF NOT EXISTS`, matching Postgres' `CREATE EXTENSION`
    /// which errors only on a genuine re-create; the wire shim treats an existing
    /// extension as a benign success so a re-run setup script proceeds).
    pub fn create_extension(&self, name: &str, _if_not_exists: bool) -> Result<bool, String> {
        self.authority.maintain("create-extension", name, |wtx| {
            create_extension_in(wtx, name, _if_not_exists)
        })
    }

    /// `DROP EXTENSION [IF EXISTS] name`: remove the catalog entry. `Ok(true)` when an
    /// extension was removed, `Ok(false)` when absent and `if_exists` was set (else Err).
    pub fn drop_extension(&self, name: &str, if_exists: bool) -> Result<bool, String> {
        self.authority.maintain("drop-extension", name, |wtx| {
            drop_extension_in(wtx, name, if_exists)
        })
    }

    /// Whether extension `name` is currently enabled.
    pub fn has_extension(&self, name: &str) -> Result<bool, String> {
        let rtx = self.authority.read()?;
        let exts = rtx.open_owner_table(EXTENSIONS)?;
        Ok(exts.get(name).map_err(map_err)?.is_some())
    }

    /// Every enabled extension name (sorted for determinism).
    pub fn list_extensions(&self) -> Result<Vec<String>, String> {
        self.list_owner_keys(EXTENSIONS)
    }

    // ── function catalog (CONCEPT:MEDULLA-KG.query.create-drop-function) ──────────────────────────────────────

    /// `CREATE [OR REPLACE] FUNCTION name(...) RETURNS … AS $$ … $$ LANGUAGE sql`:
    /// record `func` in the durable function catalog. Errors if the name already exists
    /// and `or_replace` is false, or if a user table already claims the name (a function
    /// and a table cannot share a name — a call `name(args)` would be ambiguous).
    pub fn create_function(&self, func: &StoredFunction, or_replace: bool) -> Result<(), String> {
        self.authority
            .maintain("create-function", &func.name, |wtx| {
                create_function_in(wtx, func, or_replace)?;
                Ok(())
            })
    }

    /// `DROP FUNCTION [IF EXISTS] name`: remove the function catalog entry. `Ok(true)`
    /// when a function was removed, `Ok(false)` when absent and `if_exists` was set.
    pub fn drop_function(&self, name: &str, if_exists: bool) -> Result<bool, String> {
        self.authority.maintain("drop-function", name, |wtx| {
            drop_function_in(wtx, name, if_exists)
        })
    }

    /// The stored definition of function `name`, or `None` if no such function exists.
    pub fn get_function(&self, name: &str) -> Result<Option<StoredFunction>, String> {
        let rtx = self.authority.read()?;
        let funcs = rtx.open_owner_table(FUNCTIONS)?;
        match funcs.get(name).map_err(map_err)? {
            Some(v) => {
                let f: StoredFunction = decode_stored(v.value(), "function")?;
                Ok(Some(f))
            }
            None => Ok(None),
        }
    }

    /// Every stored function (sorted by name for determinism) — the set the SQL exec
    /// path expands into a query at plan time (CONCEPT:MEDULLA-KG.query.create-drop-function).
    pub fn list_functions(&self) -> Result<Vec<StoredFunction>, String> {
        let rtx = self.authority.read()?;
        let funcs = rtx.open_owner_table(FUNCTIONS)?;
        let mut out = Vec::new();
        let mut count = 0usize;
        let mut bytes = 0usize;
        for row in funcs.iter().map_err(map_err)? {
            let (_, value) = row.map_err(map_err)?;
            account_collection(&mut count, &mut bytes, value.value().len())?;
            out.push(decode_stored::<StoredFunction>(value.value(), "function")?);
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    // ── pgvector ANN index catalog (CONCEPT:MEDULLA-KG.query.real-ann-top-k/MEDULLA-313) ─────────────────────

    /// The catalog key for an ANN index: `"<table>.<column>.<metric>"` (lower-cased),
    /// so one column may register a separate index per distance metric.
    pub fn ann_index_key(plan: &AnnIndexPlan) -> String {
        format!(
            "{}.{}.{:?}",
            plan.table.to_ascii_lowercase(),
            plan.column.to_ascii_lowercase(),
            plan.metric
        )
    }

    /// `CREATE INDEX … USING hnsw|ivfflat (col opclass)` (CONCEPT:MEDULLA-KG.query.real-ann-top-k): register the
    /// [`AnnIndexPlan`] so a matching `ORDER BY col <-> $1 LIMIT k` pushes down to a real
    /// medulla-ann index (CONCEPT:MEDULLA-KG.query.real-pgvector-ann-top). Idempotent on `if_not_exists` (a re-register of the
    /// same key is a benign success); an existing key without `if_not_exists` is replaced
    /// (the newest DDL wins — pgvector's `CREATE INDEX` build is idempotent in practice).
    pub fn put_ann_index(&self, plan: &AnnIndexPlan) -> Result<(), String> {
        self.authority
            .maintain("put-ann-index", &plan.table, |wtx| {
                put_ann_index_in(wtx, plan)?;
                Ok(())
            })
    }

    /// `DROP INDEX name` (CONCEPT:MEDULLA-KG.query.real-ann-top-k): remove every ANN index registered for
    /// `table`.`column` (all metrics). `Ok(n)` = number of entries removed.
    pub fn drop_ann_indexes_for_column(&self, table: &str, column: &str) -> Result<usize, String> {
        self.authority.maintain("drop-ann-indexes", table, |wtx| {
            drop_ann_indexes_for_column_in(wtx, table, column)
        })
    }

    /// Every registered ANN index (sorted by key for determinism) — the set the SQL
    /// exec path consults to decide the pgvector pushdown (CONCEPT:MEDULLA-KG.query.real-pgvector-ann-top).
    pub fn list_ann_indexes(&self) -> Result<Vec<AnnIndexPlan>, String> {
        self.list_owner_values(ANN_INDEXES, "ANN index")
    }

    // ── ordinary scalar secondary-index catalog ─────────────────────────────

    /// Build a schema-bound definition in the store's authenticated owner
    /// scope. SQL adapters should use this helper rather than accepting a scope
    /// from the request body.
    pub fn secondary_index_spec(
        &self,
        table: &str,
        name: &str,
        columns: Vec<medulla_tables::index::SecondaryIndexColumn>,
        schema: &TableSchema,
    ) -> Result<SecondaryIndexSpec, String> {
        SecondaryIndexSpec::btree(self.index_scope(), table, name, columns, schema)
    }

    /// `CREATE INDEX` for ordinary scalar equality/range/order support. The
    /// catalog entry and all initial directory rows are committed atomically;
    /// a request exceeding the bounded build budget is rejected rather than
    /// silently creating a partial index. `Ok(false)` is the deterministic
    /// `IF NOT EXISTS` result.
    pub fn create_secondary_index(
        &self,
        spec: &SecondaryIndexSpec,
        if_not_exists: bool,
    ) -> Result<bool, String> {
        self.authority
            .maintain("create-secondary-index", &spec.table, |wtx| {
                create_secondary_index_in(wtx, self.index_scope(), spec, if_not_exists)
            })
    }

    /// `DROP INDEX` by owner scope, table, and index name. The physical entry
    /// directory is removed in the same transaction as the catalog row.
    pub fn drop_secondary_index(
        &self,
        table: &str,
        name: &str,
        if_exists: bool,
    ) -> Result<bool, String> {
        self.authority
            .maintain("drop-secondary-index", table, |wtx| {
                drop_secondary_index_in(wtx, self.index_scope(), table, name, if_exists)
            })
    }

    /// List ordinary indexes in deterministic catalog order. A table filter is
    /// useful to providers and prevents exposing another table's definitions to
    /// an index-planning request.
    pub fn list_secondary_indexes(
        &self,
        table: Option<&str>,
    ) -> Result<Vec<SecondaryIndexSpec>, String> {
        let rtx = self.authority.read()?;
        list_secondary_indexes_in(&rtx, self.index_scope(), table)
    }

    /// Resolve a simple first-column equality/range lookup through the durable
    /// directory and fetch rows in ONE redb read transaction. Returning `None`
    /// means no current, schema-valid index can prove a narrowing; callers must
    /// use the ordinary scan. `Some(empty)` is a valid indexed result.
    pub fn secondary_index_rows(
        &self,
        table: &str,
        lookup: &SecondaryIndexLookup,
    ) -> Result<Option<Vec<Vec<Cell>>>, String> {
        let rtx = self.authority.read()?;
        secondary_index_rows_in(&rtx, self.index_scope(), table, lookup)
    }

    /// Deterministic ordered/paginated read over a named ordinary index. This
    /// is the explicit planner seam for callers that know an ORDER BY and
    /// LIMIT/OFFSET; DataFusion's generic `TableProvider::scan` does not carry
    /// those expressions, so it intentionally does not guess here. A stale or
    /// missing index returns `None` and the caller must plan a scan+sort.
    pub fn secondary_index_ordered_rows(
        &self,
        table: &str,
        index_name: &str,
        order: SecondaryIndexOrder,
        offset: usize,
        limit: Option<usize>,
    ) -> Result<Option<Vec<Vec<Cell>>>, String> {
        let rtx = self.authority.read()?;
        secondary_index_ordered_rows_in(
            &rtx,
            self.index_scope(),
            table,
            index_name,
            order,
            offset,
            limit,
        )
    }

    /// The rows a named index covers, in index order. For a partial index these
    /// are exactly the rows where its predicate held when they were written; a
    /// planner uses them only for a query that implies the predicate
    /// (MEDULLA-ENGINE-PARITY-R010.1). `None` means no current index of that name.
    pub fn secondary_index_covered_rows(
        &self,
        table: &str,
        index_name: &str,
    ) -> Result<Option<Vec<Vec<Cell>>>, String> {
        let rtx = self.authority.read()?;
        let Some(schema) = get_schema_read(&rtx, table)? else {
            return Err(format!("table `{table}` does not exist"));
        };
        let Some(spec) = list_secondary_indexes_in(&rtx, self.index_scope(), Some(table))?
            .into_iter()
            .find(|spec| spec.name == index_name)
        else {
            return Ok(None);
        };
        if validate_secondary_spec(&spec, &schema).is_err() {
            return Ok(None);
        }
        let Some(rowids) = secondary_index_candidate_rowids_in(&rtx, &spec)? else {
            return Ok(None);
        };
        secondary_index_materialize_rows_in(&rtx, table, schema.columns().len(), &rowids)
    }

    // ── Timescale-compatible hypertable catalog ──────────────────────────────

    /// Persist a hypertable declaration after validating its table and time
    /// column against the current catalog.
    pub fn put_hypertable(&self, plan: &HypertablePlan) -> Result<(), String> {
        self.authority
            .maintain("put-hypertable", &plan.table, |wtx| {
                put_hypertable_in(wtx, plan)?;
                Ok(())
            })
    }

    /// Return every native hypertable declaration in stable table-name order.
    pub fn list_hypertables(&self) -> Result<Vec<HypertablePlan>, String> {
        self.list_owner_values(HYPERTABLES, "hypertable")
    }

    // ── multi-statement transaction (CONCEPT:MEDULLA-KG.query.register-each-user-table) ──────────────────────────

    /// Apply a [`TableTxn`]'s buffered ops in ONE redb `WriteTransaction`
    /// (`BEGIN … COMMIT`). Atomic: a constraint violation (or any error) on ANY op
    /// returns `Err` and the whole transaction is rolled back (the txn drops without
    /// `commit()`, so redb discards every staged write). Returns the total affected
    /// row count of the DML ops. The read-your-writes semantics of a single redb
    /// write txn mean later ops in the batch SEE earlier ops' staged writes (e.g. a
    /// later UNIQUE check sees an earlier insert in the same transaction).
    pub fn commit_txn(&self, txn: &TableTxn) -> Result<usize, String> {
        self.authority
            .maintain("commit-txn", self.index_scope(), |wtx| {
                let mut affected = 0usize;
                let mut pending = deferred_fk::DeferredFkPending::default();
                for op in &txn.ops {
                    affected = affected.saturating_add(apply_txn_op_recording(
                        wtx,
                        self.index_scope(),
                        op,
                        &self.deferred_fk,
                        &mut pending,
                    )?);
                }
                pending.finish(&self.deferred_fk, wtx, self.index_scope())?;
                Ok(affected)
            })
    }

    /// A DDL op that drops, renames or recreates a sequence invalidates the
    /// in-memory blocks of every sequence: the unused part of a block is a gap,
    /// never a repeated value (MEDULLA-ENGINE-PARITY-R013.2).
    fn forget_blocks_after_ddl(&self, txn: &TableTxn) -> Result<(), String> {
        let ddl = txn.ops.iter().any(|op| {
            matches!(
                op,
                TxnOp::CreateSequence { .. }
                    | TxnOp::DropSequence { .. }
                    | TxnOp::DropTable { .. }
                    | TxnOp::DropColumn { .. }
                    | TxnOp::RenameTable { .. }
                    | TxnOp::RenameColumn { .. }
            )
        });
        if ddl {
            self.forget_all_sequence_blocks()?;
        }
        Ok(())
    }

    /// Commit a SQL table/catalog transaction together with the universal durable
    /// MutationBatch record, OCC/fence, idempotency result and immutable outbox.
    /// One redb `WriteTransaction` is the only commit point; a retry after an
    /// acknowledgement-lost crash returns the stored affected-row count without
    /// executing the SQL mutation again.
    pub fn commit_txn_batch(
        &self,
        txn: &TableTxn,
        batch: &MutationBatch,
        committed_at_ms: u64,
    ) -> Result<MutationBatchCommit, String> {
        self.commit_txn_batch_inner(txn, batch, committed_at_ms, None, None)
    }

    /// Commit one statement, retrying an auto-commit `UPDATE` or `DELETE` that
    /// loses a `TXN_CONFLICT` (MEDULLA-ENGINE-PARITY-R004.2). Each attempt pins
    /// a fresh snapshot and re-applies the statement; after `max_retries`
    /// retries it refuses `TXN_RETRY_EXHAUSTED`. A transaction that carries a
    /// pinned snapshot (an explicit client transaction) and any statement that
    /// is not an `UPDATE` or `DELETE` commit once and never retry.
    pub fn commit_txn_batch_retrying(
        &self,
        txn: &TableTxn,
        batch: &MutationBatch,
        committed_at_ms: u64,
        max_retries: u32,
    ) -> Result<MutationBatchCommit, String> {
        let auto_dml = txn.footprint.is_none()
            && !txn.ops.is_empty()
            && txn
                .ops
                .iter()
                .all(|op| matches!(op, TxnOp::Update { .. } | TxnOp::Delete { .. }));
        if !auto_dml {
            return self.commit_txn_batch(txn, batch, committed_at_ms);
        }
        retry_on_conflict(max_retries, || {
            let mut attempt = txn.clone();
            attempt.pin(self.commit_seq());
            self.commit_txn_batch(&attempt, batch, committed_at_ms)
        })
    }

    /// Variant for native adapters whose terminal result is richer than the SQL
    /// affected-row count (for example a whole SQLite-file import report).
    pub fn commit_txn_batch_result(
        &self,
        txn: &TableTxn,
        batch: &MutationBatch,
        result_msgpack: Vec<u8>,
        committed_at_ms: u64,
    ) -> Result<MutationBatchCommit, String> {
        self.commit_txn_batch_inner(txn, batch, committed_at_ms, None, Some(result_msgpack))
    }

    /// Commit like [`Self::commit_txn_batch_result`] and also return the row
    /// changes of the committed transaction, in the order its ops ran. A replay
    /// returns none (its rows were reported by the original commit).
    pub fn commit_txn_batch_result_changes(
        &self,
        txn: &TableTxn,
        batch: &MutationBatch,
        result_msgpack: Vec<u8>,
        committed_at_ms: u64,
    ) -> Result<(MutationBatchCommit, Vec<RowChange>), String> {
        let (commit, changes) =
            self.commit_with_changes(txn, batch, committed_at_ms, None, Some(result_msgpack))?;
        self.publish_row_changes(batch, &changes);
        Ok((commit, changes.rows))
    }

    /// Install the bound on the deferred foreign keys one transaction may touch
    /// (registry knob `tables.deferred_fk_pending_max`, MEDULLA-ENGINE-PARITY-R011.1).
    /// Set once by the composition root; a second install is ignored. A store
    /// without an install uses the knob's registry default.
    pub fn install_deferred_fk_pending_max(&self, max: usize) {
        self.deferred_fk.install_max_pending(max);
    }

    /// Deferred foreign keys the end-of-transaction pass has checked since this
    /// store opened (MEDULLA-ENGINE-PARITY-R011.1). An engine metric: a commit
    /// that touches one key of a large table advances it by one.
    pub fn deferred_fk_keys_checked(&self) -> u64 {
        self.deferred_fk.keys_checked()
    }

    /// Install the sink that receives the row changes of every durable commit.
    /// Set once; a second install is ignored.
    pub fn install_row_change_sink(&self, sink: Arc<dyn RowChangeSink>) {
        let _ = self.row_sink.set(sink);
    }

    /// Hand the committed changes to the installed sink. Runs only after the
    /// commit is durable; a rolled-back transaction never reaches it.
    ///
    /// The rows the commit's SQL views changed ride with it (MEDULLA-INCREMENTAL-VIEWS-R010.2):
    /// they were computed inside the commit's write transaction, and reach the sink only once
    /// that transaction is durable.
    fn publish_row_changes(&self, batch: &MutationBatch, changes: &CommittedChanges) {
        if changes.rows.is_empty() && changes.views.is_empty() {
            return;
        }
        if let (Some(sink), Ok((_, graph))) = (self.row_sink.get(), sql_scope_key(batch)) {
            if !changes.rows.is_empty() {
                sink.publish(graph, changes.rows.clone());
            }
            if !changes.views.is_empty() {
                sink.publish_views(graph, changes.views.clone());
            }
        }
    }

    /// Resolve a retry before an external source is reopened.
    ///
    /// A replay is committed through the mutation kernel so its fresh attempt
    /// nonce is consumed atomically with the replay decision. A fresh attempt
    /// is aborted without touching owner rows; the caller must acquire its
    /// source and submit the complete transaction through the normal commit
    /// entry point, which re-admits it and therefore closes any intervening
    /// writer race.
    pub fn probe_txn_batch_replay<T>(
        &self,
        batch: &MutationBatch,
        validate_result: impl FnOnce(&MutationBatchCommit) -> Result<T, String>,
    ) -> Result<Option<T>, String> {
        batch.validate_write_budget()?;
        verify_batch_is_sql_catalog_only(batch)?;
        sql_scope_key(batch)?;
        let (mutation, begun) = self.authority.begin_operation(batch)?;
        let Begin::Replay(record) = begun else {
            mutation.abort()?;
            return Ok(None);
        };
        let commit = match sql_batch_commit(*record, true) {
            Ok(commit) => commit,
            Err(error) => {
                mutation.abort()?;
                return Err(error);
            }
        };
        let result = match validate_result(&commit) {
            Ok(result) => result,
            Err(error) => {
                mutation.abort()?;
                return Err(error);
            }
        };
        mutation.commit_finished()?;
        Ok(Some(result))
    }

    /// Admit, apply and commit one SQL statement batch through the mutation
    /// kernel (RF-RULING-006).
    ///
    /// Idempotency, OCC version fencing, route fencing, the durable receipt and
    /// the outbox rows are all the kernel ledger's: this method admits the
    /// batch, changes owner rows inside the admitted write, and finishes.
    ///
    /// **Replay identity.** The operation envelope already carries the verified
    /// authority, attempt nonce, method identity and canonical payload digest.
    /// `begin_operation` hands that envelope to the kernel, which alone resolves
    /// the operation replay and nonce identities before this method changes owner
    /// rows. There is no private SQL replay ledger or second identity derivation
    /// here.
    fn commit_txn_batch_inner(
        &self,
        txn: &TableTxn,
        batch: &MutationBatch,
        committed_at_ms: u64,
        crashpoint: Option<SqlMutationCrashpoint>,
        result_override: Option<Vec<u8>>,
    ) -> Result<MutationBatchCommit, String> {
        let (commit, changes) =
            self.commit_with_changes(txn, batch, committed_at_ms, crashpoint, result_override)?;
        self.forget_blocks_after_ddl(txn)?;
        self.publish_row_changes(batch, &changes);
        Ok(commit)
    }

    /// The commit itself: the receipt and the row changes it made.
    fn commit_with_changes(
        &self,
        txn: &TableTxn,
        batch: &MutationBatch,
        committed_at_ms: u64,
        crashpoint: Option<SqlMutationCrashpoint>,
        result_override: Option<Vec<u8>>,
    ) -> Result<(MutationBatchCommit, CommittedChanges), String> {
        batch.validate_write_budget()?;
        verify_batch_is_sql_catalog_only(batch)?;
        // Rejects a graph-scoped batch before anything is admitted; the kernel
        // would bind the scope first and only then refuse the domain.
        sql_scope_key(batch)?;
        let (mut mutation, begun) = self.authority.begin_operation(batch)?;
        let source_version = match begun {
            Begin::Replay(record) => {
                // Validate the stored result before acknowledging it, then
                // commit the kernel's replay finalization. This writes only
                // the fresh attempt nonce; owner rows, version and outbox stay
                // exactly as the original receipt recorded them.
                let commit = match sql_batch_commit(*record, true) {
                    Ok(commit) => commit,
                    Err(error) => {
                        mutation.abort()?;
                        return Err(error);
                    }
                };
                mutation.commit_finished()?;
                return Ok((commit, CommittedChanges::default()));
            }
            Begin::Apply { source_version } => source_version,
        };
        mutation.set_source_version(source_version);
        let mut recorded: Option<u64> = None;
        let mut row_changes: Vec<RowChange> = Vec::new();
        let mut view_changes: Vec<ViewRowChange> = Vec::new();
        let mut newly_stale: Vec<String> = Vec::new();
        let mut epoch = 0;
        let apply = |wtx: &SqlWrite<'_>| -> Result<usize, String> {
            epoch = authority::staged_source_epoch(wtx)?;
            let mut accum = occ::FootprintAccum::default();
            let affected = apply_mutation_txn_ops_with_crashpoints(
                wtx,
                self.index_scope(),
                txn,
                batch,
                crashpoint,
                &mut accum,
                &self.deferred_fk,
            )?;
            // Validate inside the write transaction, after the ops are staged
            // and before the commit point: a conflict returns here, the caller
            // aborts, and redb discards every staged row.
            if let Some(pinned) = &txn.footprint {
                self.occ
                    .validate(&medulla_transaction_occ::occ::TxnFootprint {
                        snapshot_seq: pinned.snapshot_seq,
                        reads: accum.reads,
                        writes: accum.writes.clone(),
                    })?;
            }
            // MEDULLA-INCREMENTAL-VIEWS-R009.3: the view rows change in this same write
            // transaction, so a rolled-back commit leaves every view unchanged.
            let programs = matview_maintain::load_programs(wtx)?;
            if !programs.is_empty() {
                view_changes = matview_maintain::maintain_views(
                    wtx,
                    self.index_scope(),
                    &accum.changes,
                    &programs,
                )?
                .into_iter()
                .map(ViewRowChanges::into_view_row_change)
                .collect::<Result<_, _>>()?;
            }
            newly_stale = mark_matviews_stale_in(wtx, txn)?;
            recorded = self.occ.record(accum.writes);
            row_changes = std::mem::take(&mut accum.changes);
            Ok(affected)
        };
        let (applied, written) = row_log::recording_rows(|| mutation.owner_rows(apply));
        let affected = match applied {
            Ok(affected) => affected,
            Err(error) => {
                mutation.abort()?;
                return Err(error);
            }
        };
        let result_msgpack = match result_override {
            Some(result) => result,
            None => rmp_serde::to_vec_named(&affected).map_err(|e| e.to_string())?,
        };
        #[cfg(any(test, feature = "test-support"))]
        self.commit_hook.run(SqlMutationCrashpoint::BeforeCommit);
        let committed = finish_and_commit_sql_mutation(
            mutation,
            batch,
            result_msgpack,
            committed_at_ms,
            crashpoint,
        );
        #[cfg(any(test, feature = "test-support"))]
        self.commit_hook
            .run(SqlMutationCrashpoint::AfterCommitBeforeAck);
        if let Some(seq) = recorded {
            // A snapshot may name this commit only once its rows are readable. A failure
            // before the commit point leaves no commit behind; one after it (the injected
            // acknowledgement loss) keeps its write set.
            match &committed {
                Err(error) if !error.contains("after SQL mutation commit") => self.occ.retract(seq),
                _ => self.occ.publish(seq),
            }
        }
        committed.map(|commit| {
            if row_log::only_row_statements(txn) {
                self.row_log.record(epoch, written);
            }
            // MEDULLA-INCREMENTAL-VIEWS-R009.7: the status board's `stale` column follows the
            // catalog record, flipped only once the commit that marked it is durable.
            medulla_core::view_status::mark_stale(&newly_stale);
            (
                commit,
                CommittedChanges {
                    rows: row_changes,
                    views: view_changes,
                },
            )
        })
    }

    /// The commit sequence a `BEGIN` pins as its snapshot (R002.2).
    pub fn commit_seq(&self) -> u64 {
        self.occ.commit_seq()
    }

    /// Current authoritative mutation version of one SQL scope, for batch
    /// planning.
    ///
    /// The version is the mutation kernel's, keyed by the scope's binding
    /// digest, so `(tenant, graph)` is resolved through
    /// `COMPILED_BATCH_INCARNATION` -- the incarnation the server's batch
    /// compiler stamps on every `SqlCatalog` batch, and therefore the only one a
    /// served statement can carry. A scope reached for the first time is bound
    /// here (idempotently) at version 0, which is what the retired counter
    /// returned for an absent row.
    pub fn mutation_version(&self, tenant: &str, graph: &str) -> Result<u64, String> {
        let identity = sql_scope_identity(tenant, graph)?;
        let owner = self
            .authority
            .scope_handle(&identity, self.authority.principal())?;
        self.authority.scope_version(owner.as_ref())
    }

    /// A single fingerprint over EVERY SQL mutation scope this store has bound
    /// plus every durable schema/catalog version it holds -- not just one
    /// caller-named scope.
    ///
    /// [`Self::mutation_version`] reads ONE `(tenant, graph)` counter; a served
    /// SQL write always advances SOME scope's authoritative version on commit
    /// (`commit_txn`/`commit_txn_batch`/`commit_txn_batch_result`, the
    /// SQL-catalog gateway every `CREATE|DROP|ALTER TABLE|VIEW|FUNCTION|
    /// EXTENSION`, `CREATE INDEX`, `CREATE HYPERTABLE`, and user-table
    /// `INSERT|UPDATE|DELETE` route through) -- but NOT always under the literal
    /// `graph` name a caller happens to be asking about: the sqlite-import
    /// gateway (`src/server/handlers/sqlite_file.rs::compile_import_batch`)
    /// commits under a FIXED cross-graph scope
    /// (`authority.namespace("sqlite-import", "global-user-tables")`),
    /// independent of whichever graph issued the import. A cache keyed on
    /// `mutation_version(tenant, graph)` alone would miss that commit and serve
    /// a stale (pre-import) user-table batch.
    ///
    /// The version table is now the mutation kernel's, and a scoped read may not
    /// address another scope's rows, so this walks the scopes this store has
    /// BOUND rather than iterating the whole table. That is the same set: a
    /// commit is only reachable through a bound scope handle, and redb permits
    /// exactly one process to hold the file, so no write this fingerprint must
    /// see can have happened through any other binding. It is still future-proof
    /// -- a write path introduced later that picks yet another scope string
    /// binds it here first and is covered automatically.
    ///
    /// Cheap: distinct scopes per store are small (one per graph the tenant has
    /// run `Method::Sql`/pgwire DDL/DML against, plus a handful of fixed
    /// cross-graph scopes like the sqlite-import one) -- reading one version row
    /// each is a tiny fraction of the cost `register_views`/
    /// `register_system_catalogs` amortize away. Deterministic: the scope list
    /// is sorted by ledger key and redb's `iter()` yields keys in sorted order,
    /// so the same stored state always hashes to the same fingerprint, and ANY
    /// row added or changed changes it (a scope version only ever increases,
    /// and scopes are only ever added, never removed, so the fingerprint can
    /// never coincidentally repeat a prior value after a real commit).
    pub fn catalog_fingerprint(&self) -> Result<u64, String> {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for (scope_key, version) in self.authority.bound_scope_versions()? {
            b"mutation".hash(&mut hasher);
            scope_key.hash(&mut hasher);
            version.hash(&mut hasher);
        }
        let rtx = self.authority.read()?;
        let table = rtx.open_owner_table(SCHEMA_CATALOG_VERSIONS)?;
        for row in table.iter().map_err(map_err)? {
            let (scope, value) = row.map_err(map_err)?;
            b"schema".hash(&mut hasher);
            scope.value().hash(&mut hasher);
            value.value().hash(&mut hasher);
        }
        Ok(hasher.finish())
    }

    /// Read durable SQL-domain batch status/result for retry and restart recovery.
    pub fn mutation_batch(
        &self,
        identity: &MutationScopeIdentity,
        batch_id: &str,
    ) -> Result<Option<MutationBatchRecord>, String> {
        let owner = self
            .authority
            .scope_handle(identity, self.authority.principal())?;
        let read = self.authority.read_scope(owner.as_ref())?;
        medulla_transaction::read_ledger(&read, batch_id)
    }

    /// Read the SQL-domain transactional outbox for one committed batch.
    pub fn mutation_outbox(
        &self,
        identity: &MutationScopeIdentity,
        batch_id: &str,
    ) -> Result<Vec<MutationOutboxRecord>, String> {
        let owner = self
            .authority
            .scope_handle(identity, self.authority.principal())?;
        let read = self.authority.read_scope(owner.as_ref())?;
        medulla_transaction::read_outbox(&read, batch_id)
    }
}

// ── commit_txn_batch_inner phase helpers ───────────────────────────────────
// Purely mechanical extraction of commit_txn_batch_inner's sequential
// phases -- validate/OCC/idempotency/fence, apply ops (with crash-injection
// points, CONCEPT: chaos/durability certification), build + write the
// durable MutationBatch record, commit (with crash-injection points). No
// behaviour change: every helper's body is the original code verbatim.

/// The caller-facing commit envelope around one durable kernel receipt.
fn sql_batch_commit(
    record: MutationBatchRecord,
    replayed: bool,
) -> Result<MutationBatchCommit, String> {
    let identity = record.identity.clone();
    let commit = MutationBatchCommit {
        record,
        identity,
        replayed,
    };
    commit.validate()?;
    Ok(commit)
}

fn verify_batch_is_sql_catalog_only(batch: &MutationBatch) -> Result<(), String> {
    if batch
        .operations
        .iter()
        .any(|operation| operation.domain != DurabilityDomain::SqlCatalog)
    {
        return Err("SQL MutationBatch contains a non-SqlCatalog operation".to_string());
    }
    Ok(())
}

/// Applies every op in `txn` inside `wtx`, honoring the two crash-injection
/// points either side of the row work (CONCEPT: chaos/durability
/// certification -- production always calls this with `crashpoint: None`).
fn apply_mutation_txn_ops_with_crashpoints(
    wtx: &SqlWrite<'_>,
    index_scope: &str,
    txn: &TableTxn,
    batch: &MutationBatch,
    crashpoint: Option<SqlMutationCrashpoint>,
    accum: &mut occ::FootprintAccum,
    deferred_fk: &deferred_fk::DeferredFkState,
) -> Result<usize, String> {
    if crashpoint == Some(SqlMutationCrashpoint::BeforeRows) {
        return Err("injected crash before SQL mutation rows".to_string());
    }
    medulla_protocol_types::mutation_batch::apply_certification_fault(
        batch,
        medulla_protocol_types::mutation_batch::MutationCommitPhase::BeforeRows,
    )?;

    let mut affected = 0usize;
    let mut pending = deferred_fk::DeferredFkPending::default();
    for op in &txn.ops {
        affected = affected.saturating_add(apply_txn_op_tracked(
            wtx,
            index_scope,
            op,
            accum,
            deferred_fk,
            &mut pending,
        )?);
    }
    pending.finish(deferred_fk, wtx, index_scope)?;

    if crashpoint == Some(SqlMutationCrashpoint::AfterRowsBeforeMetadata) {
        return Err("injected crash after SQL mutation rows".to_string());
    }
    medulla_protocol_types::mutation_batch::apply_certification_fault(
        batch,
        medulla_protocol_types::mutation_batch::MutationCommitPhase::AfterRowsBeforeMetadata,
    )?;
    Ok(affected)
}

/// Finishes `mutation` with its terminal result and commits it, honoring the
/// two crash-injection points either side of the actual kernel commit
/// (CONCEPT: chaos/durability certification). A failed finish aborts the
/// admitted mutation.
///
/// An injected crash BEFORE the commit returns without committing, and dropping
/// the unconsumed mutation drops its write transaction, so redb discards every
/// staged row -- the same true rollback the raw transaction gave.
fn finish_and_commit_sql_mutation(
    mutation: SqlMutation<'_>,
    batch: &MutationBatch,
    result_msgpack: Vec<u8>,
    committed_at_ms: u64,
    crashpoint: Option<SqlMutationCrashpoint>,
) -> Result<MutationBatchCommit, String> {
    let record = match mutation.finish(Some(result_msgpack), committed_at_ms) {
        Ok(record) => record,
        Err(error) => {
            mutation.abort()?;
            return Err(error);
        }
    };
    let commit = sql_batch_commit(record, false)?;
    if crashpoint == Some(SqlMutationCrashpoint::BeforeCommit) {
        return Err("injected crash before SQL mutation commit".to_string());
    }
    medulla_protocol_types::mutation_batch::apply_certification_fault(
        batch,
        medulla_protocol_types::mutation_batch::MutationCommitPhase::BeforeCommit,
    )?;
    mutation.commit_finished()?;
    if crashpoint == Some(SqlMutationCrashpoint::AfterCommitBeforeAck) {
        return Err("injected crash after SQL mutation commit before ack".to_string());
    }
    medulla_protocol_types::mutation_batch::apply_certification_fault(
        batch,
        medulla_protocol_types::mutation_batch::MutationCommitPhase::AfterCommitBeforeAck,
    )?;
    Ok(commit)
}

// ── txn-scoped helpers (operate on an OPEN WriteTransaction) ──────────────────
//
// These are the single source of truth for every mutation. A one-shot public method
// wraps one in its own begin/commit; `commit_txn` chains several in ONE txn. Reading
// the catalog/rows THROUGH the same `wtx` (read-your-writes) is what lets a later op
// in a multi-statement transaction see an earlier op's staged writes.

/// [`apply_txn_op`] that also records the table keys the op read and wrote
/// (MEDULLA-ENGINE-PARITY-R002.2): DML adds point keys by primary key, DDL adds
/// the full-table range.
fn apply_txn_op_tracked(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    op: &TxnOp,
    accum: &mut occ::FootprintAccum,
    deferred_fk: &deferred_fk::DeferredFkState,
    pending: &mut deferred_fk::DeferredFkPending,
) -> Result<usize, String> {
    match op {
        TxnOp::Insert {
            table,
            col_order,
            rows,
        } => {
            let inserted = insert_in(wtx, tenant_scope, table, col_order, rows)?;
            pending.record_insert(deferred_fk, wtx, table, &inserted)?;
            if let Some(schema) = get_schema_in(wtx, table)? {
                accum.inserted(table, &schema, &inserted);
            }
            Ok(inserted.len())
        }
        TxnOp::Update {
            table,
            set,
            selector,
        } => {
            let changes = update_rows_in(wtx, tenant_scope, table, set, selector)?;
            pending.record_update(deferred_fk, wtx, table, &changes)?;
            if let Some(schema) = get_schema_in(wtx, table)? {
                accum.updated(table, &schema, &changes);
            }
            Ok(changes.len())
        }
        TxnOp::Delete { table, selector } => {
            let removed = delete_in(wtx, tenant_scope, table, selector)?;
            pending.record_delete(deferred_fk, wtx, table, &removed)?;
            if let Some(schema) = get_schema_in(wtx, table)? {
                accum.deleted(table, &schema, &removed);
            }
            Ok(removed.len())
        }
        other => {
            let affected = apply_txn_op(wtx, tenant_scope, other)?;
            for table in ddl_tables(other) {
                accum.ddl(table);
            }
            Ok(affected)
        }
    }
}

/// [`apply_txn_op`] that also records the deferred foreign keys the op touched
/// (MEDULLA-ENGINE-PARITY-R011.1).
fn apply_txn_op_recording(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    op: &TxnOp,
    deferred_fk: &deferred_fk::DeferredFkState,
    pending: &mut deferred_fk::DeferredFkPending,
) -> Result<usize, String> {
    match op {
        TxnOp::Insert {
            table,
            col_order,
            rows,
        } => {
            let inserted = insert_in(wtx, tenant_scope, table, col_order, rows)?;
            pending.record_insert(deferred_fk, wtx, table, &inserted)?;
            Ok(inserted.len())
        }
        TxnOp::Update {
            table,
            set,
            selector,
        } => {
            let changes = update_rows_in(wtx, tenant_scope, table, set, selector)?;
            pending.record_update(deferred_fk, wtx, table, &changes)?;
            Ok(changes.len())
        }
        TxnOp::Delete { table, selector } => {
            let removed = delete_in(wtx, tenant_scope, table, selector)?;
            pending.record_delete(deferred_fk, wtx, table, &removed)?;
            Ok(removed.len())
        }
        other => apply_txn_op(wtx, tenant_scope, other),
    }
}

/// The tables a DDL op rewrites.
fn ddl_tables(op: &TxnOp) -> Vec<&str> {
    match op {
        TxnOp::CreateTable { schema, .. } => vec![schema.name.as_str()],
        TxnOp::DropTable { name, .. } => vec![name.as_str()],
        TxnOp::AddColumn { table, .. }
        | TxnOp::DropColumn { table, .. }
        | TxnOp::RenameColumn { table, .. }
        | TxnOp::AlterColumnType { table, .. }
        | TxnOp::DropConstraint { table, .. }
        | TxnOp::AddConstraint { table, .. } => vec![table.as_str()],
        TxnOp::RenameTable { table, new_name } => vec![table.as_str(), new_name.as_str()],
        TxnOp::CreateView { name, .. } | TxnOp::DropView { name, .. } => vec![name.as_str()],
        TxnOp::PutMatView { spec } => vec![spec.name.as_str()],
        TxnOp::DropMatView { name } => vec![name.as_str()],
        TxnOp::CreateTrigger { spec } => vec![spec.table.as_str()],
        TxnOp::DropTrigger { table, .. } => vec![table.as_str()],
        _ => Vec::new(),
    }
}

/// Refuse an operation that gives a table or a view of the tenant the name of a relation of the
/// engine (MEDULLA-TYPED-PACKS-R106.17). Every statement, import and copy into the store of a
/// tenant is made of these operations, whatever language it came from.
fn refuse_reserved_target(op: &TxnOp) -> Result<(), String> {
    use medulla_tables::system_relation::refuse_reserved_relation;
    match op {
        TxnOp::CreateTable { schema, .. } => refuse_reserved_relation(&schema.name),
        TxnOp::RenameTable { new_name, .. } => refuse_reserved_relation(new_name),
        TxnOp::CreateView { name, .. } => refuse_reserved_relation(name),
        TxnOp::PutMatView { spec } => refuse_reserved_relation(&spec.name),
        _ => Ok(()),
    }
}

fn apply_txn_op(wtx: &SqlWrite<'_>, tenant_scope: &str, op: &TxnOp) -> Result<usize, String> {
    refuse_reserved_target(op)?;
    match op {
        TxnOp::CreateTable {
            schema,
            if_not_exists,
        } => apply_txn_op_create_table(wtx, tenant_scope, schema, *if_not_exists),
        TxnOp::DropTable { name, if_exists } => {
            apply_txn_op_drop_table(wtx, tenant_scope, name, *if_exists)
        }
        TxnOp::AddColumn { table, column } => {
            apply_txn_op_add_column(wtx, tenant_scope, table, column)
        }
        TxnOp::DropColumn {
            table,
            column,
            if_exists,
        } => apply_txn_op_drop_column(wtx, tenant_scope, table, column, *if_exists),
        TxnOp::RenameColumn { table, from, to } => {
            apply_txn_op_rename_column(wtx, tenant_scope, table, from, to)
        }
        TxnOp::RenameTable { table, new_name } => {
            apply_txn_op_rename_table(wtx, tenant_scope, table, new_name)
        }
        TxnOp::AlterColumnType {
            table,
            column,
            new_type,
        } => apply_txn_op_alter_column_type(wtx, tenant_scope, table, column, *new_type),
        TxnOp::DropConstraint {
            table,
            constraint,
            if_exists,
        } => apply_txn_op_drop_constraint(wtx, tenant_scope, table, constraint, *if_exists),
        TxnOp::AddConstraint { table, constraint } => {
            apply_txn_op_add_constraint(wtx, tenant_scope, table, constraint.clone())
        }
        TxnOp::Insert {
            table,
            col_order,
            rows,
        } => Ok(insert_in(wtx, tenant_scope, table, col_order, rows)?.len()),
        TxnOp::Update {
            table,
            set,
            selector,
        } => Ok(update_in(wtx, tenant_scope, table, set, selector)?.len()),
        TxnOp::Delete { table, selector } => {
            Ok(delete_in(wtx, tenant_scope, table, selector)?.len())
        }
        TxnOp::CreateView {
            name,
            select_sql,
            or_replace,
        } => apply_txn_op_create_view(wtx, name, select_sql, *or_replace),
        TxnOp::DropView { name, if_exists } => apply_txn_op_drop_view(wtx, name, *if_exists),
        TxnOp::PutMatView { spec } => put_matview_in(wtx, spec).map(|()| 0),
        TxnOp::DropMatView { name } => drop_matview_in(wtx, name).map(|()| 0),
        TxnOp::CreateExtension {
            name,
            if_not_exists,
        } => apply_txn_op_create_extension(wtx, name, *if_not_exists),
        TxnOp::DropExtension { name, if_exists } => {
            apply_txn_op_drop_extension(wtx, name, *if_exists)
        }
        TxnOp::CreateSequence { def, if_not_exists } => {
            apply_txn_op_create_sequence(wtx, tenant_scope, def, *if_not_exists)
        }
        TxnOp::DropSequence { name, if_exists } => {
            apply_txn_op_drop_sequence(wtx, tenant_scope, name, *if_exists)
        }
        TxnOp::CreateTrigger { spec } => trigger::create_trigger_in(wtx, spec).map(|()| 0),
        TxnOp::DropTrigger { table, name } => {
            trigger::drop_trigger_in(wtx, table, name).map(|()| 0)
        }
        TxnOp::CreateFunction {
            function,
            or_replace,
        } => apply_txn_op_create_function(wtx, function, *or_replace),
        TxnOp::DropFunction { name, if_exists } => {
            apply_txn_op_drop_function(wtx, name, *if_exists)
        }
        TxnOp::IndexCatalog(index) => apply_txn_op_index_catalog(wtx, tenant_scope, index),
        // `tenant_scope` here is the STORE's schema-version namespace, not a
        // verified request tenant; the property-graph family carries its own.
        TxnOp::PropertyGraphDdl(graph) => apply_txn_op_property_graph(wtx, tenant_scope, graph),
    }
}

/// The index/hypertable registration family of [`apply_txn_op`].
fn apply_txn_op_index_catalog(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    op: &IndexCatalogTxnOp,
) -> Result<usize, String> {
    match op {
        IndexCatalogTxnOp::PutAnnIndex { plan } => apply_txn_op_put_ann_index(wtx, plan),
        IndexCatalogTxnOp::PutHypertable { plan } => apply_txn_op_put_hypertable(wtx, plan),
        IndexCatalogTxnOp::DropAnnIndexesForColumn { table, column } => {
            drop_ann_indexes_for_column_in(wtx, table, column)
        }
        IndexCatalogTxnOp::PutSecondaryIndex { plan } => {
            secondary_ddl::put_secondary_index_in(wtx, tenant_scope, plan)
        }
        IndexCatalogTxnOp::DropIndex { table, name } => {
            secondary_ddl::drop_index_in(wtx, tenant_scope, table, name)
        }
    }
}

/// The SQL/PGQ property-graph family of [`apply_txn_op`]. Every action resolves
/// against the relation namespace read through THIS transaction, so a graph can
/// be admitted over a table created earlier in the same transaction.
fn apply_txn_op_property_graph(
    wtx: &SqlWrite<'_>,
    store_scope: &str,
    op: &PropertyGraphTxnOp,
) -> Result<usize, String> {
    let tenant_scope = op.tenant_scope();
    let input = relation_catalog_input_in(wtx, store_scope)?;
    match op {
        PropertyGraphTxnOp::Create {
            definition, owner, ..
        } => {
            // The definition's own scope is what the record is admitted under,
            // so a payload whose declared scope disagrees with it is refused
            // rather than silently admitted under whichever one is read first.
            if definition.tenant_scope != tenant_scope {
                return Err(
                    "property graph operation scope does not match its definition".to_string(),
                );
            }
            property_graph_persist::create_property_graph_in(wtx, owner, &input, definition)?;
        }
        PropertyGraphTxnOp::Alter {
            name,
            if_exists,
            action,
            actor,
            ..
        } => {
            property_graph_persist::alter_property_graph_in(
                wtx,
                actor,
                &input,
                AlterRequest {
                    tenant_scope,
                    name,
                    if_exists: *if_exists,
                    action,
                },
            )?;
        }
        PropertyGraphTxnOp::Drop {
            names,
            if_exists,
            behavior,
            ..
        } => {
            property_graph_persist::drop_property_graphs_in(
                wtx,
                tenant_scope,
                names,
                *if_exists,
                *behavior,
            )?;
        }
        PropertyGraphTxnOp::GrantSelect {
            name,
            expected_object_id,
            principal,
            ..
        } => {
            property_graph_persist::grant_property_graph_select_in(
                wtx,
                tenant_scope,
                name,
                expected_object_id,
                principal,
            )?;
        }
        PropertyGraphTxnOp::RevokeSelect {
            name,
            expected_object_id,
            principal,
            ..
        } => {
            property_graph_persist::revoke_property_graph_select_in(
                wtx,
                tenant_scope,
                name,
                expected_object_id,
                principal,
            )?;
        }
    }
    Ok(0)
}

fn apply_txn_op_create_table(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    schema: &TableSchema,
    if_not_exists: bool,
) -> Result<usize, String> {
    create_in(wtx, tenant_scope, schema, if_not_exists, true)?;
    Ok(0)
}

fn apply_txn_op_drop_table(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    name: &str,
    if_exists: bool,
) -> Result<usize, String> {
    ensure_legacy_schema_ddl_allowed_in(wtx, tenant_scope, name)?;
    drop_in(wtx, tenant_scope, name, if_exists)?;
    Ok(0)
}

fn apply_txn_op_add_column(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    column: &Column,
) -> Result<usize, String> {
    ensure_legacy_schema_ddl_allowed_in(wtx, tenant_scope, table)?;
    add_column_in(wtx, tenant_scope, table, column)?;
    Ok(0)
}

fn apply_txn_op_drop_column(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    column: &str,
    if_exists: bool,
) -> Result<usize, String> {
    ensure_legacy_schema_ddl_allowed_in(wtx, tenant_scope, table)?;
    drop_column_in(wtx, tenant_scope, table, column, if_exists)?;
    Ok(0)
}

fn apply_txn_op_rename_column(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    from: &str,
    to: &str,
) -> Result<usize, String> {
    ensure_legacy_schema_ddl_allowed_in(wtx, tenant_scope, table)?;
    rename_column_in(wtx, tenant_scope, table, from, to)?;
    Ok(0)
}

fn apply_txn_op_rename_table(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    new_name: &str,
) -> Result<usize, String> {
    ensure_legacy_schema_ddl_allowed_in(wtx, tenant_scope, table)?;
    rename_table_in(wtx, tenant_scope, table, new_name)?;
    Ok(0)
}

fn apply_txn_op_alter_column_type(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    column: &str,
    new_type: ColumnType,
) -> Result<usize, String> {
    ensure_legacy_schema_ddl_allowed_in(wtx, tenant_scope, table)?;
    alter_column_type_in(wtx, tenant_scope, table, column, new_type)?;
    Ok(0)
}

fn apply_txn_op_drop_constraint(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    constraint: &str,
    if_exists: bool,
) -> Result<usize, String> {
    ensure_legacy_schema_ddl_allowed_in(wtx, tenant_scope, table)?;
    drop_constraint_in(wtx, tenant_scope, table, constraint, if_exists)?;
    Ok(0)
}

fn apply_txn_op_add_constraint(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    constraint: TableConstraint,
) -> Result<usize, String> {
    ensure_legacy_schema_ddl_allowed_in(wtx, tenant_scope, table)?;
    add_constraint_in(wtx, tenant_scope, table, constraint)?;
    Ok(0)
}

fn apply_txn_op_create_view(
    wtx: &SqlWrite<'_>,
    name: &str,
    select_sql: &str,
    or_replace: bool,
) -> Result<usize, String> {
    create_view_in(wtx, name, select_sql, or_replace)?;
    Ok(0)
}

fn apply_txn_op_drop_view(
    wtx: &SqlWrite<'_>,
    name: &str,
    if_exists: bool,
) -> Result<usize, String> {
    drop_view_in(wtx, name, if_exists)?;
    Ok(0)
}

fn apply_txn_op_create_sequence(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    def: &medulla_tables::sequence::Sequence,
    if_not_exists: bool,
) -> Result<usize, String> {
    def.validate()?;
    if get_schema_in(wtx, &def.name)?.is_some() {
        return Err(format!(
            "`{}` is a table; cannot create a sequence",
            def.name
        ));
    }
    sequence::create_in(wtx, tenant_scope, def, if_not_exists)?;
    Ok(0)
}

fn apply_txn_op_drop_sequence(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    name: &str,
    if_exists: bool,
) -> Result<usize, String> {
    sequence::drop_in(wtx, tenant_scope, name, if_exists)?;
    Ok(0)
}

fn apply_txn_op_create_extension(
    wtx: &SqlWrite<'_>,
    name: &str,
    if_not_exists: bool,
) -> Result<usize, String> {
    create_extension_in(wtx, name, if_not_exists)?;
    Ok(0)
}

fn apply_txn_op_drop_extension(
    wtx: &SqlWrite<'_>,
    name: &str,
    if_exists: bool,
) -> Result<usize, String> {
    drop_extension_in(wtx, name, if_exists)?;
    Ok(0)
}

fn apply_txn_op_create_function(
    wtx: &SqlWrite<'_>,
    function: &StoredFunction,
    or_replace: bool,
) -> Result<usize, String> {
    create_function_in(wtx, function, or_replace)?;
    Ok(0)
}

fn apply_txn_op_drop_function(
    wtx: &SqlWrite<'_>,
    name: &str,
    if_exists: bool,
) -> Result<usize, String> {
    drop_function_in(wtx, name, if_exists)?;
    Ok(0)
}

fn apply_txn_op_put_hypertable(wtx: &SqlWrite<'_>, plan: &HypertablePlan) -> Result<usize, String> {
    put_hypertable_in(wtx, plan)?;
    Ok(0)
}

fn apply_txn_op_put_ann_index(wtx: &SqlWrite<'_>, plan: &AnnIndexPlan) -> Result<usize, String> {
    put_ann_index_in(wtx, plan)?;
    Ok(0)
}

/// Apply one migration under the same write transaction that records its
/// version/order/identity.  This is the only write path for governed schema
/// transitions; no server handler or SQL parser may partially apply a plan.
fn apply_schema_migration_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    migration: &SchemaMigration,
) -> Result<SchemaMigrationApply, String> {
    validate_migration_identity_in(migration, tenant_scope)?;
    let (current, current_digest, current_version, current_catalog_version) =
        resolve_current_schema_state_in(wtx, tenant_scope, migration)?;

    // The identity lookup comes before all operation work.  A retry after a
    // lost acknowledgement is a no-op only when the immutable bytes and the
    // resulting catalog state match exactly.
    if let Some(replay) = check_migration_replay_in(
        wtx,
        tenant_scope,
        migration,
        current_version,
        &current_digest,
        current_catalog_version,
    )? {
        return Ok(replay);
    }

    verify_migration_occ_state_in(migration, &current, current_version, &current_digest)?;
    let next_catalog_version =
        prepare_migration_projection_in(wtx, migration, &current, current_catalog_version)?;

    // Apply the exact ordered operations through the existing row/catalog
    // helpers.  Any coercion, FK check, or schema error returns before commit,
    // and redb drops the whole write transaction (failure atomicity).
    apply_migration_operations_in(wtx, tenant_scope, migration)?;

    let (resulting_digest, record_bytes) =
        finalize_migration_record_in(wtx, migration, next_catalog_version)?;
    write_migration_commit_in(
        wtx,
        tenant_scope,
        migration,
        &record_bytes,
        next_catalog_version,
    )?;

    Ok(SchemaMigrationApply {
        migration_id: migration.migration_id.clone(),
        schema_version: migration.target_schema_version,
        catalog_version: next_catalog_version,
        schema_digest: resulting_digest,
        replayed: false,
    })
}

fn apply_migration_operations_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    migration: &SchemaMigration,
) -> Result<(), String> {
    for operation in &migration.operations {
        match operation {
            SchemaMigrationOperation::AddColumn { column } => {
                apply_migration_add_column_in(wtx, tenant_scope, &migration.table, column)?;
            }
            SchemaMigrationOperation::DropColumn { column } => {
                drop_column_in(wtx, tenant_scope, &migration.table, column, false)?;
            }
            SchemaMigrationOperation::RenameColumn { from, to } => {
                rename_column_in(wtx, tenant_scope, &migration.table, from, to)?;
            }
            SchemaMigrationOperation::AlterColumnType {
                column, new_type, ..
            } => {
                alter_column_type_in(wtx, tenant_scope, &migration.table, column, *new_type)?;
            }
            SchemaMigrationOperation::AddConstraint { constraint } => {
                add_constraint_in(wtx, tenant_scope, &migration.table, constraint.clone())?;
            }
            SchemaMigrationOperation::DropConstraint { constraint } => {
                drop_constraint_in(wtx, tenant_scope, &migration.table, constraint, false)?;
            }
        }
    }
    Ok(())
}

fn apply_migration_add_column_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    column: &Column,
) -> Result<(), String> {
    let mut column = column.clone();
    if column.primary_key {
        column.nullable = false;
    }
    add_column_in(wtx, tenant_scope, table, &column)
}

fn create_view_in(
    wtx: &SqlWrite<'_>,
    name: &str,
    select_sql: &str,
    or_replace: bool,
) -> Result<(), String> {
    property_graph_persist::ensure_relation_name_free_in(wtx, name)?;
    if get_schema_in(wtx, name)?.is_some() {
        return Err(format!(
            "`{name}` is a table; cannot create a view with that name"
        ));
    }
    let mut views = wtx.open_table(VIEWS)?;
    if !or_replace && views.get(name).map_err(map_err)?.is_some() {
        return Err(format!("view `{name}` already exists"));
    }
    views.insert(name, select_sql).map_err(map_err)?;
    Ok(())
}

/// Set `stale` on every materialized view that reads a table `txn` writes, in
/// the same write transaction (MEDULLA-ENGINE-PARITY-R014.2). Answers the names of the views
/// this commit newly marked, for the status board.
fn mark_matviews_stale_in(wtx: &SqlWrite<'_>, txn: &TableTxn) -> Result<Vec<String>, String> {
    let written = medulla_table_catalog::matview::written_tables(txn);
    if written.is_empty() {
        return Ok(Vec::new());
    }
    let mut matviews = wtx.open_table(MATVIEWS)?;
    let mut specs: Vec<medulla_table_catalog::matview::MatViewSpec> = Vec::new();
    for row in matviews.iter().map_err(map_err)? {
        let (_, value) = row.map_err(map_err)?;
        specs.push(decode_stored(value.value(), "matview")?);
    }
    let mut marked = Vec::new();
    for spec in medulla_table_catalog::matview::mark_matviews_stale(specs, &written) {
        let bytes = rmp_serde::to_vec_named(&spec).map_err(|e| format!("encode matview: {e}"))?;
        matviews
            .insert(spec.name.as_str(), bytes.as_slice())
            .map_err(map_err)?;
        marked.push(spec.name);
    }
    Ok(marked)
}

/// The index registrations of one table, read once for every row a statement writes to it:
/// no row write can change them.
struct TableIndexes {
    secondary: Vec<SecondaryIndexSpec>,
    has_ann: bool,
}

impl TableIndexes {
    fn read_in(wtx: &SqlWrite<'_>, tenant_scope: &str, table: &str) -> Result<Self, String> {
        Ok(Self {
            secondary: list_secondary_indexes_write(wtx, tenant_scope, table)?,
            has_ann: ann_durable::has_registration_in(wtx, table)?,
        })
    }
}

fn maintain_secondary_row_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    schema: &TableSchema,
    rowid: u64,
    old: Option<&[Cell]>,
    new: Option<&[Cell]>,
) -> Result<(), String> {
    let indexes = TableIndexes::read_in(wtx, tenant_scope, table)?;
    maintain_indexed_row_in(wtx, &indexes, table, schema, rowid, old, new)
}

/// The one row-write chokepoint: every index entry and change stamp of one row.
fn maintain_indexed_row_in(
    wtx: &SqlWrite<'_>,
    indexes: &TableIndexes,
    table: &str,
    schema: &TableSchema,
    rowid: u64,
    old: Option<&[Cell]>,
    new: Option<&[Cell]>,
) -> Result<(), String> {
    row_log::note_row(table, rowid);
    if indexes.has_ann {
        ann_durable::record_ann_change_in(wtx, table, rowid)?;
    }
    unique_keys::maintain_row_in(wtx, table, schema, rowid, old, new)?;
    let specs = &indexes.secondary;
    if specs.is_empty() {
        return Ok(());
    }
    let mut entries = wtx.open_table(SECONDARY_INDEX_ENTRIES)?;
    for spec in specs {
        // A stale definition is deliberately ignored. Its reader returns None
        // and scans; it must never block ordinary DML after a schema migration.
        if validate_secondary_spec(spec, schema).is_err() {
            continue;
        }
        if let Some(old) = old.filter(|cells| spec.covers_row(schema, cells)) {
            let key = secondary_entry_key(spec, schema, old, rowid)?;
            entries.remove(key.as_str()).map_err(map_err)?;
        }
        if let Some(new) = new.filter(|cells| spec.covers_row(schema, cells)) {
            let key = secondary_entry_key(spec, schema, new, rowid)?;
            if spec.unique && !spec.key_has_null(schema, new) {
                let value_prefix = secondary_value_prefix(&key);
                let high = format!("{value_prefix}\u{10ffff}");
                for item in entries
                    .range(value_prefix.as_str()..high.as_str())
                    .map_err(map_err)?
                {
                    let (existing, _) = item.map_err(map_err)?;
                    if rowid_from_entry_key(existing.value()) != Some(rowid) {
                        return Err(unique_index_violation(spec));
                    }
                }
            }
            entries.insert(key.as_str(), &[][..]).map_err(map_err)?;
        }
    }
    Ok(())
}

/// The parent side of ONE foreign-key cascade step: the row of `table` that just
/// changed, its schema, and the tenant scope the cascade stays inside. Bundled so
/// the recursive FK helpers below stay under the argument cap.
struct ParentChange<'a> {
    tenant_scope: &'a str,
    table: &'a str,
    schema: &'a TableSchema,
    old_row: &'a [Cell],
    /// `None` for a parent DELETE, `Some(..)` for a parent UPDATE.
    new_row: Option<&'a [Cell]>,
}

/// The child side of ONE foreign-key cascade step: the referencing table, its
/// schema, the `FOREIGN KEY` constraint being enforced, and that constraint's
/// column positions already resolved against `schema`.
struct FkChild<'a> {
    table: &'a str,
    schema: &'a TableSchema,
    constraint: &'a TableConstraint,
    idxs: &'a [usize],
}

/// ONE matched child row of a foreign-key cascade: its row id and its cells as
/// they stood BEFORE the cascade touched them.
#[derive(Clone, Copy)]
struct FkChildRow<'a> {
    rowid: u64,
    cells: &'a [Cell],
}

/// What a single `FOREIGN KEY` on a child table implies for the parent change:
/// the referential action to take, the child columns that participate, and the
/// old/new referenced key values. [`plan_fk_cascade`] returns `None` when the
/// constraint is unaffected (not a FK, references another table, or the
/// referenced columns did not change).
struct FkCascadePlan {
    action: RefAction,
    child_idxs: Vec<usize>,
    old_key: Vec<Cell>,
    new_key: Option<Vec<Cell>>,
}

/// `true` when a parent UPDATE left every FK-referenced column untouched, so this
/// constraint's children need no cascade at all. A parent DELETE (`new_key ==
/// None`) always counts as a change.
fn fk_ref_key_unchanged(
    parent_schema: &TableSchema,
    ref_idxs: &[usize],
    old_key: &[Cell],
    new_key: Option<&[Cell]>,
) -> bool {
    let Some(nk) = new_key else {
        return false;
    };
    nk.iter()
        .zip(old_key)
        .enumerate()
        .all(|(offset, (new, old))| {
            typed_cells_equal(new, old, parent_schema.columns()[ref_idxs[offset]].ty)
        })
}

/// Resolve ONE of a child table's constraints against the parent change, or
/// `None` when it implies no work. Pure — it reads no storage.
fn plan_fk_cascade(
    parent: &ParentChange<'_>,
    child_schema: &TableSchema,
    constraint: &TableConstraint,
) -> Option<FkCascadePlan> {
    let TableConstraint::ForeignKey {
        columns,
        ref_table,
        ref_columns,
        on_delete,
        on_update,
        ..
    } = constraint
    else {
        return None;
    };
    if ref_table != parent.table {
        return None;
    }
    let ref_idxs: Vec<usize> = ref_columns
        .iter()
        .map(|c| {
            parent
                .schema
                .column_index(c)
                .expect("FK ref column existence validated at DDL time")
        })
        .collect();
    let old_key: Vec<Cell> = ref_idxs
        .iter()
        .map(|&i| parent.old_row.get(i).cloned().unwrap_or(Cell::Null))
        .collect();
    let new_key: Option<Vec<Cell>> = parent.new_row.map(|nr| {
        ref_idxs
            .iter()
            .map(|&i| nr.get(i).cloned().unwrap_or(Cell::Null))
            .collect()
    });
    if fk_ref_key_unchanged(parent.schema, &ref_idxs, &old_key, new_key.as_deref()) {
        return None;
    }
    let action = if parent.new_row.is_some() {
        *on_update
    } else {
        *on_delete
    };
    let child_idxs: Vec<usize> = columns
        .iter()
        .map(|c| {
            child_schema
                .column_index(c)
                .expect("FK column existence validated at DDL time")
        })
        .collect();
    Some(FkCascadePlan {
        action,
        child_idxs,
        old_key,
        new_key,
    })
}

/// MATCH SIMPLE: a child row whose FK columns contain ANY NULL never references a
/// parent, so it is exempt. Otherwise it matches when every FK column equals the
/// parent's old referenced key under the column's type coercion.
fn fk_child_row_matches(child: &FkChild<'_>, old_key: &[Cell], cells: &[Cell]) -> bool {
    let any_null = child
        .idxs
        .iter()
        .any(|&i| !matches!(cells.get(i), Some(c) if !matches!(c, Cell::Null)));
    if any_null {
        return false;
    }
    child.idxs.iter().zip(old_key).all(|(&i, k)| {
        cells
            .get(i)
            .is_some_and(|cell| typed_cells_equal(cell, k, child.schema.columns()[i].ty))
    })
}

/// Snapshot every child row that references the parent's OLD key. The read table
/// is dropped before the caller mutates anything.
fn collect_fk_child_matches_in(
    wtx: &SqlWrite<'_>,
    child: &FkChild<'_>,
    old_key: &[Cell],
) -> Result<Vec<(u64, Vec<Cell>)>, String> {
    let width = child.schema.columns().len();
    let rows_t = wtx.open_table(ROWS)?;
    let mut out = Vec::new();
    let mut scanned_rows = 0usize;
    let mut scanned_bytes = 0usize;
    for r in rows_t
        .range((child.table, 0u64)..=(child.table, u64::MAX))
        .map_err(map_err)?
    {
        let (k, v) = r.map_err(map_err)?;
        account_collection(&mut scanned_rows, &mut scanned_bytes, v.value().len())?;
        let mut cells: Vec<Cell> = decode_stored(v.value(), "row")?;
        if cells.len() < width {
            cells.resize(width, Cell::Null);
        }
        if fk_child_row_matches(child, old_key, &cells) {
            out.push((k.value().1, cells));
        }
    }
    Ok(out)
}

/// Persist ONE cascaded child row: revalidate its constraints, encode it, write it
/// back, recheck uniqueness, and maintain its secondary-index entries. Shared by
/// the `CASCADE`-update and `SET NULL` paths, which differ only in how `updated`
/// was derived.
fn write_cascaded_child_row_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    child: &FkChild<'_>,
    row: FkChildRow<'_>,
    updated: &[Cell],
) -> Result<(), String> {
    validate_row_constraints_in(wtx, child.schema, updated)?;
    let blob = encode_stored(updated, "row")?;
    {
        let mut rows_t = wtx.open_table(ROWS)?;
        rows_t
            .insert((child.table, row.rowid), blob.as_slice())
            .map_err(map_err)?;
    }
    maintain_secondary_row_in(
        wtx,
        tenant_scope,
        child.table,
        child.schema,
        row.rowid,
        Some(row.cells),
        Some(updated),
    )?;
    unique_keys::check_rows_in(wtx, child.table, child.schema, [(row.rowid, updated)])
}

/// `ON UPDATE CASCADE` for ONE child row: rewrite its FK columns to the parent's
/// new key, then recurse so the child's OWN children see the change.
fn cascade_update_child_row_in(
    wtx: &SqlWrite<'_>,
    parent: &ParentChange<'_>,
    child: &FkChild<'_>,
    row: FkChildRow<'_>,
    new_key: &[Cell],
    visited: &mut HashSet<(String, u64)>,
) -> Result<(), String> {
    let mut updated = row.cells.to_vec();
    for (&i, v) in child.idxs.iter().zip(new_key) {
        updated[i] = v.clone();
    }
    write_cascaded_child_row_in(wtx, parent.tenant_scope, child, row, &updated)?;
    enforce_fk_on_parent_change_in(
        wtx,
        parent.tenant_scope,
        child.table,
        row.rowid,
        row.cells,
        Some(&updated),
        visited,
    )
}

/// `ON DELETE CASCADE` for ONE child row: remove it, drop its index entries, then
/// recurse so the child's OWN children are cascaded too.
fn cascade_delete_child_row_in(
    wtx: &SqlWrite<'_>,
    parent: &ParentChange<'_>,
    child: &FkChild<'_>,
    row: FkChildRow<'_>,
    visited: &mut HashSet<(String, u64)>,
) -> Result<(), String> {
    {
        let mut rows_t = wtx.open_table(ROWS)?;
        rows_t.remove((child.table, row.rowid)).map_err(map_err)?;
    }
    maintain_secondary_row_in(
        wtx,
        parent.tenant_scope,
        child.table,
        child.schema,
        row.rowid,
        Some(row.cells),
        None,
    )?;
    enforce_fk_on_parent_change_in(
        wtx,
        parent.tenant_scope,
        child.table,
        row.rowid,
        row.cells,
        None,
        visited,
    )
}

/// `CASCADE` over every matched child row — an UPDATE when the parent supplied a
/// new key, a DELETE otherwise.
fn cascade_fk_matches_in(
    wtx: &SqlWrite<'_>,
    parent: &ParentChange<'_>,
    child: &FkChild<'_>,
    new_key: Option<&[Cell]>,
    matches: Vec<(u64, Vec<Cell>)>,
    visited: &mut HashSet<(String, u64)>,
) -> Result<(), String> {
    for (child_rowid, child_cells) in matches {
        let row = FkChildRow {
            rowid: child_rowid,
            cells: &child_cells,
        };
        match new_key {
            Some(nk) => cascade_update_child_row_in(wtx, parent, child, row, nk, visited)?,
            None => cascade_delete_child_row_in(wtx, parent, child, row, visited)?,
        }
    }
    Ok(())
}

/// `SET NULL` requires every participating child column to be nullable — checked
/// BEFORE any row is rewritten, exactly as the pre-refactor code did.
fn ensure_fk_columns_nullable(child: &FkChild<'_>) -> Result<(), String> {
    for &i in child.idxs {
        if !child.schema.columns()[i].nullable {
            return Err(format!(
                "cannot SET NULL on non-nullable column `{}` of table `{}` for foreign key `{}`",
                child.schema.columns()[i].name,
                child.table,
                TableSchema::constraint_display_name(child.table, child.constraint)
            ));
        }
    }
    Ok(())
}

/// `SET NULL` over every matched child row.
fn set_null_fk_matches_in(
    wtx: &SqlWrite<'_>,
    parent: &ParentChange<'_>,
    child: &FkChild<'_>,
    matches: Vec<(u64, Vec<Cell>)>,
) -> Result<(), String> {
    for (child_rowid, child_cells) in matches {
        ensure_fk_columns_nullable(child)?;
        let mut updated = child_cells.clone();
        for &i in child.idxs {
            updated[i] = Cell::Null;
        }
        write_cascaded_child_row_in(
            wtx,
            parent.tenant_scope,
            child,
            FkChildRow {
                rowid: child_rowid,
                cells: &child_cells,
            },
            &updated,
        )?;
    }
    Ok(())
}

/// Enforce ONE constraint of ONE child table against the parent change: plan it,
/// snapshot the referencing rows, then take the referential action.
fn enforce_fk_constraint_on_child_in(
    wtx: &SqlWrite<'_>,
    parent: &ParentChange<'_>,
    child_table: &str,
    child_schema: &TableSchema,
    constraint: &TableConstraint,
    visited: &mut HashSet<(String, u64)>,
) -> Result<(), String> {
    let Some(plan) = plan_fk_cascade(parent, child_schema, constraint) else {
        return Ok(());
    };
    let child = FkChild {
        table: child_table,
        schema: child_schema,
        constraint,
        idxs: &plan.child_idxs,
    };
    let matches = collect_fk_child_matches_in(wtx, &child, &plan.old_key)?;
    if matches.is_empty() {
        return Ok(());
    }
    match plan.action {
        // A deferred key leaves a NO ACTION reference dangling for now; the
        // end-of-transaction pass refuses it if it is still unresolved.
        RefAction::NoAction if constraint.is_deferred_foreign_key() => Ok(()),
        RefAction::NoAction | RefAction::Restrict => {
            let cname = TableSchema::constraint_display_name(child_table, constraint);
            let table = parent.table;
            Err(format!(
                "FOREIGN_KEY_VIOLATION: update or delete on table `{table}` violates foreign key constraint `{cname}` on table `{child_table}`"
            ))
        }
        RefAction::Cascade => cascade_fk_matches_in(
            wtx,
            parent,
            &child,
            plan.new_key.as_deref(),
            matches,
            visited,
        ),
        RefAction::SetNull => set_null_fk_matches_in(wtx, parent, &child, matches),
    }
}

/// CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001 — enforce every OTHER table's `FOREIGN KEY` that references
/// `table` when ONE of `table`'s rows changes: `new_row = None` for a DELETE,
/// `Some(..)` for an UPDATE (a no-op for a FK whose referenced columns did not
/// change). `visited` guards a cascade across a cyclic FK (self-referencing OR a
/// cycle spanning two-or-more tables) from ever reprocessing the SAME `(table,
/// rowid)` twice, which is what makes an unbounded recursive cascade impossible.
fn enforce_fk_on_parent_change_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    rowid: u64,
    old_row: &[Cell],
    new_row: Option<&[Cell]>,
    visited: &mut HashSet<(String, u64)>,
) -> Result<(), String> {
    if !visited.insert((table.to_string(), rowid)) {
        return Ok(());
    }
    let parent_schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    let parent = ParentChange {
        tenant_scope,
        table,
        schema: &parent_schema,
        old_row,
        new_row,
    };
    for child_table in list_tables_in(wtx)? {
        let Some(child_schema) = get_schema_in(wtx, &child_table)? else {
            continue;
        };
        for c in child_schema.constraints().to_vec() {
            enforce_fk_constraint_on_child_in(
                wtx,
                &parent,
                &child_table,
                &child_schema,
                &c,
                visited,
            )?;
        }
    }
    Ok(())
}

fn create_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    schema: &TableSchema,
    if_not_exists: bool,
    validate_fk_targets: bool,
) -> Result<bool, String> {
    schema.validate()?;
    property_graph_persist::ensure_relation_name_free_in(wtx, &schema.name)?;
    if get_schema_in(wtx, &schema.name)?.is_some() {
        if if_not_exists {
            return Ok(false);
        }
        return Err(format!("table `{}` already exists", schema.name));
    }
    let mut schema = schema.clone();
    force_pk_not_null(&mut schema);
    // A caller that copies an already-validated schema into an ephemeral store (the
    // served-read projection, MEDULLA-ENGINE-PARITY-R008.2) sets `validate_fk_targets`
    // to false: the copy keeps every constraint, but re-validating an FK target against a
    // store that is still being filled would refuse a table whose parent sorts after it
    // (or whose parent the caller may not see at all). User DDL keeps the fail-closed
    // validation (NE-001).
    if validate_fk_targets {
        for c in schema.constraints().to_vec() {
            if let TableConstraint::ForeignKey {
                columns,
                ref_table,
                ref_columns,
                on_delete,
                on_update,
                ..
            } = &c
            {
                validate_fk_target_in(
                    wtx,
                    &schema,
                    columns,
                    ref_table,
                    ref_columns,
                    *on_delete,
                    *on_update,
                )?;
            }
        }
    }
    let schema = &schema;
    let blob = encode_stored(schema, "schema")?;
    {
        let mut cat = wtx.open_table(CATALOG)?;
        cat.insert(schema.name.as_str(), blob.as_slice())
            .map_err(map_err)?;
    }
    {
        let mut seq = wtx.open_table(SEQ)?;
        seq.insert(schema.name.as_str(), 0u64).map_err(map_err)?;
    }
    for column in schema.columns().iter().filter(|c| c.serial) {
        create_serial_sequence_in(wtx, tenant_scope, &schema.name, &column.name)?;
    }
    Ok(true)
}

fn drop_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    name: &str,
    if_exists: bool,
) -> Result<bool, String> {
    if get_schema_in(wtx, name)?.is_none() {
        if if_exists {
            return Ok(false);
        }
        return Err(format!("table `{name}` does not exist"));
    }
    ensure_no_child_fk_references_in(wtx, name)?;
    property_graph_persist::fence_base_relation_ddl_in(wtx, name)?;
    drop_serial_sequences_in(wtx, tenant_scope, name)?;
    {
        let mut cat = wtx.open_table(CATALOG)?;
        cat.remove(name).map_err(map_err)?;
    }
    {
        let mut seq = wtx.open_table(SEQ)?;
        seq.remove(name).map_err(map_err)?;
    }
    delete_all_rows_of_table_in(wtx, name)?;
    drop_secondary_indexes_for_table_in(wtx, tenant_scope, name)?;
    ann_durable::drop_registrations_in(wtx, name, &format!("{}.", name.to_ascii_lowercase()))?;
    {
        let mut hypertables = wtx.open_table(HYPERTABLES)?;
        hypertables.remove(name).map_err(map_err)?;
    }
    Ok(true)
}

/// One child table's `FOREIGN KEY` constraints must not reference `name`.
fn ensure_child_table_does_not_reference(
    child_table: &str,
    child_schema: &TableSchema,
    name: &str,
) -> Result<(), String> {
    for constraint in child_schema.constraints() {
        let TableConstraint::ForeignKey { ref_table, .. } = constraint else {
            continue;
        };
        if ref_table == name {
            let cname = TableSchema::constraint_display_name(child_table, constraint);
            return Err(format!(
                "cannot drop table `{name}` because foreign key `{cname}` on table `{child_table}` references it"
            ));
        }
    }
    Ok(())
}

/// Keep the catalog graph closed: dropping a referenced parent while a child FK
/// remains would leave a durable constraint that can no longer be checked. The
/// check is schema-only (no tenant row values are surfaced) and runs in the same
/// write transaction, so a failure cannot partially remove metadata.
fn ensure_no_child_fk_references_in(wtx: &SqlWrite<'_>, name: &str) -> Result<(), String> {
    for child_table in list_tables_in(wtx)? {
        if child_table == name {
            continue;
        }
        let Some(child_schema) = get_schema_in(wtx, &child_table)? else {
            continue;
        };
        ensure_child_table_does_not_reference(&child_table, &child_schema, name)?;
    }
    Ok(())
}

/// Remove every stored row of `table` inside the open write txn. Row ids are
/// collected first so the range borrow ends before the removals begin.
fn delete_all_rows_of_table_in(wtx: &SqlWrite<'_>, table: &str) -> Result<(), String> {
    unique_keys::forget_table_in(wtx, table)?;
    let mut rows = wtx.open_table(ROWS)?;
    let mut scanned_rows = 0usize;
    let mut scanned_bytes = 0usize;
    let keys: Vec<u64> = rows
        .range((table, 0u64)..=(table, u64::MAX))
        .map_err(map_err)?
        .map(|r| {
            let (k, v) = r.map_err(map_err)?;
            account_collection(&mut scanned_rows, &mut scanned_bytes, v.value().len())?;
            Ok::<u64, String>(k.value().1)
        })
        .collect::<Result<_, _>>()?;
    for rowid in keys {
        rows.remove((table, rowid)).map_err(map_err)?;
    }
    Ok(())
}

fn add_column_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    column: &Column,
) -> Result<(), String> {
    let mut schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    if schema.column(&column.name).is_some() {
        return Err(format!(
            "column `{}` already exists in table `{table}`",
            column.name
        ));
    }
    schema.columns_mut().push(column.clone());
    if column.serial {
        create_serial_sequence_in(wtx, tenant_scope, table, &column.name)?;
    }
    put_schema_in(wtx, tenant_scope, &schema)
}

/// Persist a (possibly renamed) schema back into the catalog under its `name` key.
/// The single place an ALTER rewrites the catalog entry (CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog).
fn put_schema_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    schema: &TableSchema,
) -> Result<(), String> {
    schema.validate()?;
    // Base-DDL fence: an admitted property graph pins this relation's revision
    // and schema digest, so its schema cannot change underneath it.
    property_graph_persist::fence_base_relation_ddl_in(wtx, &schema.name)?;
    drop_secondary_indexes_for_table_in(wtx, tenant_scope, &schema.name)?;
    let blob = encode_stored(schema, "schema")?;
    let mut cat = wtx.open_table(CATALOG)?;
    cat.insert(schema.name.as_str(), blob.as_slice())
        .map_err(map_err)?;
    Ok(())
}

/// Rewrite every stored row of `table` through `f` (which mutates the row's `Vec<Cell>`
/// in place), inside the open write txn — the atomic row-migration primitive shared by
/// DROP COLUMN and ALTER COLUMN TYPE (CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog). An error from `f` on ANY row
/// propagates so the whole ALTER rolls back (the txn drops without commit).
fn migrate_rows_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    mut f: impl FnMut(&mut Vec<Cell>) -> Result<(), String>,
) -> Result<(), String> {
    let mut rows_t = wtx.open_table(ROWS)?;
    // Decode every (rowid, cells) first; the range borrow ends before we mutate.
    let mut items: Vec<(u64, Vec<Cell>)> = Vec::new();
    let mut scanned_rows = 0usize;
    let mut scanned_bytes = 0usize;
    for r in rows_t
        .range((table, 0u64)..=(table, u64::MAX))
        .map_err(map_err)?
    {
        let (k, v) = r.map_err(map_err)?;
        account_collection(&mut scanned_rows, &mut scanned_bytes, v.value().len())?;
        let cells: Vec<Cell> = decode_stored(v.value(), "row")?;
        items.push((k.value().1, cells));
    }
    for (rowid, mut cells) in items {
        f(&mut cells)?;
        let blob = encode_stored(&cells, "row")?;
        rows_t
            .insert((table, rowid), blob.as_slice())
            .map_err(map_err)?;
    }
    Ok(())
}

/// A hypertable's time column is structural — `DROP COLUMN` may never remove it.
fn ensure_not_hypertable_time_column_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    column: &str,
) -> Result<(), String> {
    let hypertables = wtx.open_table(HYPERTABLES)?;
    let Some(value) = hypertables.get(table).map_err(map_err)? else {
        return Ok(());
    };
    let plan = decode_stored::<HypertablePlan>(value.value(), "hypertable")?;
    if plan.time_column == column {
        return Err(format!(
            "cannot drop hypertable time column `{table}.{column}`"
        ));
    }
    Ok(())
}

/// `column` must not participate in any of `schema`'s OWN `FOREIGN KEY`
/// constraints, on either side of a self-reference.
fn ensure_column_free_of_local_fks(
    schema: &TableSchema,
    table: &str,
    column: &str,
) -> Result<(), String> {
    for constraint in schema.constraints() {
        let TableConstraint::ForeignKey {
            columns,
            ref_table,
            ref_columns,
            ..
        } = constraint
        else {
            continue;
        };
        if columns.iter().any(|name| name == column)
            || (ref_table == table && ref_columns.iter().any(|name| name == column))
        {
            return Err(format!(
                "cannot drop column `{table}.{column}` while foreign key `{}` uses it",
                TableSchema::constraint_display_name(table, constraint)
            ));
        }
    }
    Ok(())
}

/// One child table's `FOREIGN KEY` constraints must not reference `table.column`.
fn ensure_child_table_fks_free_of_column(
    child_table: &str,
    child_schema: &TableSchema,
    table: &str,
    column: &str,
) -> Result<(), String> {
    for constraint in child_schema.constraints() {
        let TableConstraint::ForeignKey {
            ref_table,
            ref_columns,
            ..
        } = constraint
        else {
            continue;
        };
        if ref_table == table && ref_columns.iter().any(|name| name == column) {
            return Err(format!(
                "cannot drop column `{table}.{column}` because foreign key `{}` on table `{child_table}` references it",
                TableSchema::constraint_display_name(child_table, constraint)
            ));
        }
    }
    Ok(())
}

/// No OTHER table may reference `table.column` through a `FOREIGN KEY`.
fn ensure_column_free_of_child_fks_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    column: &str,
) -> Result<(), String> {
    for child_table in list_tables_in(wtx)? {
        if child_table == table {
            continue;
        }
        let Some(child_schema) = get_schema_in(wtx, &child_table)? else {
            continue;
        };
        ensure_child_table_fks_free_of_column(&child_table, &child_schema, table, column)?;
    }
    Ok(())
}

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `DROP COLUMN`: remove `column` from the schema and drop its cell
/// from every stored row (positional splice at the column's index). Refuses to drop the
/// only column of a table. `if_exists` turns an absent-column error into a no-op.
fn drop_column_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    column: &str,
    if_exists: bool,
) -> Result<(), String> {
    let mut schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    ensure_not_hypertable_time_column_in(wtx, table, column)?;
    let Some(idx) = schema.column_index(column) else {
        if if_exists {
            return Ok(());
        }
        return Err(format!(
            "column `{column}` does not exist in table `{table}`"
        ));
    };
    if schema.columns().len() == 1 {
        return Err(format!(
            "cannot drop the only column `{column}` of table `{table}`"
        ));
    }
    ensure_column_free_of_local_fks(&schema, table, column)?;
    ensure_column_free_of_child_fks_in(wtx, table, column)?;
    if schema.columns()[idx].serial {
        sequence::drop_in(
            wtx,
            tenant_scope,
            &medulla_storage_schema::sql_names::serial_sequence_name(table, column),
            true,
        )?;
    }
    schema.columns_mut().remove(idx);
    put_schema_in(wtx, tenant_scope, &schema)?;
    // Splice the dropped cell out of each stored row (rows may be short if written before
    // a later ADD COLUMN — guard the index).
    migrate_rows_in(wtx, table, |cells| {
        if idx < cells.len() {
            cells.remove(idx);
        }
        Ok(())
    })
}

/// Rewrite every `FOREIGN KEY` reference in `child_schema` that points at
/// `table.from` so it points at `table.to`. Returns `true` when anything changed.
fn rebind_child_fk_ref_columns(
    child_schema: &mut TableSchema,
    table: &str,
    from: &str,
    to: &str,
) -> bool {
    let mut changed = false;
    for constraint in child_schema.constraints_mut() {
        let TableConstraint::ForeignKey {
            ref_table,
            ref_columns,
            ..
        } = constraint
        else {
            continue;
        };
        if ref_table != table {
            continue;
        }
        for column in ref_columns {
            if column == from {
                *column = to.to_string();
                changed = true;
            }
        }
    }
    changed
}

/// Rebind and persist every OTHER table whose `FOREIGN KEY` referenced the column
/// being renamed. Collected first, written second, exactly as before.
fn rename_column_in_child_fks_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    from: &str,
    to: &str,
) -> Result<(), String> {
    rewrite_dependent_schemas_in(wtx, tenant_scope, table, |child| {
        rebind_child_fk_ref_columns(child, table, from, to)
    })
}

/// Rewrite every OTHER table's schema through `rebind` and persist only the ones it
/// changed. Collected first, written second, exactly as before.
fn rewrite_dependent_schemas_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    mut rebind: impl FnMut(&mut TableSchema) -> bool,
) -> Result<(), String> {
    let mut dependents = Vec::new();
    for child_table in list_tables_in(wtx)? {
        if child_table == table {
            continue;
        }
        let Some(mut child_schema) = get_schema_in(wtx, &child_table)? else {
            continue;
        };
        if rebind(&mut child_schema) {
            dependents.push(child_schema);
        }
    }
    for child_schema in &dependents {
        put_schema_in(wtx, tenant_scope, child_schema)?;
    }
    Ok(())
}

/// Rewrite the renamed column's name inside `schema`'s OWN table-level
/// constraints (PK/UNIQUE column lists, FK local and self-referencing lists, and
/// CHECK expressions).
fn rename_column_in_constraints(schema: &mut TableSchema, table: &str, from: &str, to: &str) {
    for constraint in schema.constraints_mut() {
        match constraint {
            TableConstraint::PrimaryKey { columns, .. }
            | TableConstraint::Unique { columns, .. } => {
                rename_constraint_column_list(columns, from, to);
            }
            TableConstraint::ForeignKey {
                columns,
                ref_table,
                ref_columns,
                ..
            } => {
                rename_constraint_column_list(columns, from, to);
                if ref_table == table {
                    rename_constraint_column_list(ref_columns, from, to);
                }
            }
            TableConstraint::Check { expr, .. } => rename_check_column(expr, from, to),
        }
    }
}

/// Follow the rename into the hypertable catalog when the renamed column WAS the
/// hypertable's time column.
fn rename_hypertable_time_column_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    from: &str,
    to: &str,
) -> Result<(), String> {
    let replacement = {
        let hypertables = wtx.open_table(HYPERTABLES)?;
        let plan = hypertables
            .get(table)
            .map_err(map_err)?
            .map(|value| decode_stored::<HypertablePlan>(value.value(), "hypertable"))
            .transpose()?
            .filter(|plan| plan.time_column == from);
        plan
    };
    if let Some(mut plan) = replacement {
        plan.time_column = to.to_string();
        let bytes =
            rmp_serde::to_vec_named(&plan).map_err(|e| format!("encode hypertable: {e}"))?;
        let mut hypertables = wtx.open_table(HYPERTABLES)?;
        hypertables
            .insert(table, bytes.as_slice())
            .map_err(map_err)?;
    }
    Ok(())
}

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `RENAME COLUMN a TO b`: rename in the schema only (rows are
/// positional). Errors if `from` is absent or `to` already exists.
fn rename_column_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    from: &str,
    to: &str,
) -> Result<(), String> {
    let mut schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    if from != to && schema.column(to).is_some() {
        return Err(format!("column `{to}` already exists in table `{table}`"));
    }
    let idx = schema
        .column_index(from)
        .ok_or_else(|| format!("column `{from}` does not exist in table `{table}`"))?;
    rename_column_in_child_fks_in(wtx, tenant_scope, table, from, to)?;
    rename_column_in_constraints(&mut schema, table, from, to);
    if schema.columns()[idx].serial && from != to {
        sequence::rename_in(
            wtx,
            tenant_scope,
            &medulla_storage_schema::sql_names::serial_sequence_name(table, from),
            &medulla_storage_schema::sql_names::serial_sequence_name(table, to),
        )?;
    }
    schema.columns_mut()[idx].name = to.to_string();
    put_schema_in(wtx, tenant_scope, &schema)?;
    rename_hypertable_time_column_in(wtx, table, from, to)
}

fn rename_constraint_column_list(columns: &mut [String], from: &str, to: &str) {
    for column in columns {
        if column == from {
            *column = to.to_string();
        }
    }
}

fn rename_check_column(expr: &mut CheckExpr, from: &str, to: &str) {
    match expr {
        CheckExpr::Cmp { column, .. }
        | CheckExpr::In { column, .. }
        | CheckExpr::IsNull { column, .. } => {
            if column == from {
                *column = to.to_string();
            }
        }
        CheckExpr::ColCmp { left, right, .. } => {
            if left == from {
                *left = to.to_string();
            }
            if right == from {
                *right = to.to_string();
            }
        }
        CheckExpr::And(left, right) | CheckExpr::Or(left, right) => {
            rename_check_column(left, from, to);
            rename_check_column(right, from, to);
        }
    }
}

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `RENAME TO newtable`: move the catalog entry, the sequence, and
/// every stored row's key from `table` to `new_name`. Errors if the table is absent or
/// `new_name` already exists.
fn rename_table_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    new_name: &str,
) -> Result<(), String> {
    if table == new_name {
        return Ok(());
    }
    let mut schema = load_schema_for_rename_in(wtx, table, new_name)?;
    // Update every inbound/self FK in the same redb transaction. Leaving a
    // child constraint pointing at the old catalog key would make a successful
    // rename create a permanently unenforceable relationship.
    retarget_inbound_foreign_keys_in(wtx, tenant_scope, table, new_name)?;
    retarget_schema_foreign_keys(&mut schema, table, new_name);
    rekey_table_catalog_entry_in(wtx, tenant_scope, table, new_name, &mut schema)?;
    // Sequence: carry the rowid allocator forward so SERIAL ids never collide/reuse.
    carry_forward_table_sequence_in(wtx, table, new_name)?;
    for column in schema.columns().iter().filter(|c| c.serial) {
        sequence::rename_in(
            wtx,
            tenant_scope,
            &medulla_storage_schema::sql_names::serial_sequence_name(table, &column.name),
            &medulla_storage_schema::sql_names::serial_sequence_name(new_name, &column.name),
        )?;
    }
    // Rows: re-key each (table, rowid) -> (new_name, rowid).
    rekey_table_rows_in(wtx, table, new_name)?;
    rename_hypertable_if_present_in(wtx, table, new_name)?;
    Ok(())
}

fn load_schema_for_rename_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    new_name: &str,
) -> Result<TableSchema, String> {
    let schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    if get_schema_in(wtx, new_name)?.is_some() {
        return Err(format!("table `{new_name}` already exists"));
    }
    Ok(schema)
}

fn retarget_inbound_foreign_keys_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    new_name: &str,
) -> Result<(), String> {
    rewrite_dependent_schemas_in(wtx, tenant_scope, table, |child| {
        retarget_schema_foreign_keys(child, table, new_name)
    })
}

/// Points every `FOREIGN KEY ... REFERENCES table(...)` constraint in
/// `schema` at `new_name` instead. Returns whether anything changed (used
/// by `retarget_inbound_foreign_keys_in` to decide which child schemas need
/// writing back).
fn retarget_schema_foreign_keys(schema: &mut TableSchema, table: &str, new_name: &str) -> bool {
    let mut changed = false;
    for constraint in schema.constraints_mut() {
        if let TableConstraint::ForeignKey { ref_table, .. } = constraint {
            if ref_table == table {
                *ref_table = new_name.to_string();
                changed = true;
            }
        }
    }
    changed
}

fn rekey_table_catalog_entry_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    new_name: &str,
    schema: &mut TableSchema,
) -> Result<(), String> {
    // Fence BEFORE any effect: an aborted transaction would roll the index drop
    // back, but a check must not run after the work it guards.
    property_graph_persist::fence_base_relation_ddl_in(wtx, table)?;
    property_graph_persist::ensure_relation_name_free_in(wtx, new_name)?;
    drop_secondary_indexes_for_table_in(wtx, tenant_scope, table)?;
    // Catalog: drop the old key, write the schema under the new name.
    schema.name = new_name.to_string();
    {
        let mut cat = wtx.open_table(CATALOG)?;
        cat.remove(table).map_err(map_err)?;
    }
    put_schema_in(wtx, tenant_scope, schema)
}

fn carry_forward_table_sequence_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    new_name: &str,
) -> Result<(), String> {
    let mut seq = wtx.open_table(SEQ)?;
    let val = seq.get(table).map_err(map_err)?.map(|g| g.value());
    seq.remove(table).map_err(map_err)?;
    if let Some(v) = val {
        seq.insert(new_name, v).map_err(map_err)?;
    }
    Ok(())
}

fn rekey_table_rows_in(wtx: &SqlWrite<'_>, table: &str, new_name: &str) -> Result<(), String> {
    unique_keys::forget_table_in(wtx, table)?;
    let mut rows = wtx.open_table(ROWS)?;
    let items = collect_table_rows_for_rekey_in(&rows, table)?;
    for (rowid, blob) in &items {
        rows.remove((table, *rowid)).map_err(map_err)?;
        rows.insert((new_name, *rowid), blob.as_slice())
            .map_err(map_err)?;
    }
    Ok(())
}

fn collect_table_rows_for_rekey_in(
    rows: &redb::Table<(&str, u64), &[u8]>,
    table: &str,
) -> Result<Vec<(u64, Vec<u8>)>, String> {
    let mut items: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut scanned_rows = 0usize;
    let mut scanned_bytes = 0usize;
    for r in rows
        .range((table, 0u64)..=(table, u64::MAX))
        .map_err(map_err)?
    {
        let (k, v) = r.map_err(map_err)?;
        account_collection(&mut scanned_rows, &mut scanned_bytes, v.value().len())?;
        items.push((k.value().1, v.value().to_vec()));
    }
    Ok(items)
}

fn rename_hypertable_if_present_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    new_name: &str,
) -> Result<(), String> {
    let renamed_hypertable = {
        let hypertables = wtx.open_table(HYPERTABLES)?;
        let plan = hypertables
            .get(table)
            .map_err(map_err)?
            .map(|value| decode_stored::<HypertablePlan>(value.value(), "hypertable"))
            .transpose()?;
        plan
    };
    let Some(mut plan) = renamed_hypertable else {
        return Ok(());
    };
    plan.table = new_name.to_string();
    let bytes = rmp_serde::to_vec_named(&plan).map_err(|e| format!("encode hypertable: {e}"))?;
    let mut hypertables = wtx.open_table(HYPERTABLES)?;
    hypertables.remove(table).map_err(map_err)?;
    hypertables
        .insert(new_name, bytes.as_slice())
        .map_err(map_err)?;
    Ok(())
}

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `ALTER COLUMN col TYPE newtype`: best-effort coerce every stored
/// cell at the column's index to `new_type`, then record the new type. A cell that
/// cannot be coerced returns `Err` so the whole ALTER rolls back (no partial migration).
fn alter_column_type_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    column: &str,
    new_type: ColumnType,
) -> Result<(), String> {
    let mut schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    let idx = schema
        .column_index(column)
        .ok_or_else(|| format!("column `{column}` does not exist in table `{table}`"))?;
    let nullable = schema.columns()[idx].nullable;
    // Migrate rows FIRST so an incompatible value aborts before the schema is touched.
    migrate_rows_in(wtx, table, |cells| {
        if let Some(cell) = cells.get_mut(idx) {
            *cell = coerce_cell(cell, new_type, nullable)
                .map_err(|e| format!("cannot ALTER COLUMN `{column}` TYPE: {e}"))?;
        }
        Ok(())
    })?;
    schema.columns_mut()[idx].ty = new_type;
    put_schema_in(wtx, tenant_scope, &schema)
}

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — `DROP CONSTRAINT name`: this catalog stores constraints per column
/// (PK / UNIQUE / CHECK) without user-visible names, so a dropped constraint is matched
/// against Postgres's synthesized names — `<table>_pkey`, `<table>_<col>_key`,
/// `<table>_<col>_check` — and the matching column flag is cleared. Errors if nothing
/// matches unless `if_exists`.
fn drop_constraint_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    constraint: &str,
    if_exists: bool,
) -> Result<(), String> {
    let mut schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    // CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001 — a table-level constraint (composite PK/UNIQUE/FK/CHECK)
    // is tried FIRST so an explicit `CONSTRAINT <name>` always takes precedence over
    // a same-named synthesized column-flag match. `||` short-circuits, so a later
    // rule only runs when no earlier one matched.
    let matched = schema.remove_constraint_named(constraint)
        || drop_synthesized_pkey_flags(&mut schema, table, constraint)
        || drop_synthesized_column_flags(&mut schema, table, constraint);
    if !matched {
        if if_exists {
            return Ok(());
        }
        return Err(format!(
            "constraint `{constraint}` does not exist on table `{table}`"
        ));
    }
    put_schema_in(wtx, tenant_scope, &schema)
}

/// Clear the per-column PRIMARY KEY flags addressed by Postgres's synthesized
/// `<table>_pkey` name. Returns whether anything matched.
fn drop_synthesized_pkey_flags(schema: &mut TableSchema, table: &str, constraint: &str) -> bool {
    if constraint != format!("{table}_pkey") {
        return false;
    }
    let mut matched = false;
    for c in schema.columns_mut() {
        if c.primary_key {
            c.primary_key = false;
            c.unique = false;
            matched = true;
        }
    }
    matched
}

/// Clear the per-column UNIQUE / CHECK flags addressed by Postgres's synthesized
/// `<table>_<col>_key` / `<table>_<col>_check` names. Returns whether anything
/// matched.
fn drop_synthesized_column_flags(schema: &mut TableSchema, table: &str, constraint: &str) -> bool {
    let mut matched = false;
    for c in schema.columns_mut() {
        if constraint == format!("{table}_{}_key", c.name) && c.is_unique() {
            c.unique = false;
            c.primary_key = false;
            matched = true;
        } else if constraint == format!("{table}_{}_check", c.name) && c.check.is_some() {
            c.check = None;
            matched = true;
        }
    }
    matched
}

/// CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001 — `ALTER TABLE … ADD CONSTRAINT`: validate `constraint`
/// against the table's schema AS IT WOULD BE with it added (structural + cross-table
/// FK checks, reusing exactly what `CREATE TABLE` runs), THEN re-validate every
/// EXISTING row against it (PK/UNIQUE uniqueness + implied NOT NULL, CHECK, or FK)
/// before persisting — a constraint the current data already violates is refused,
/// matching Postgres.
fn add_constraint_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    constraint: TableConstraint,
) -> Result<(), String> {
    let schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    let mut trial = schema.clone();
    trial.push_constraint(constraint.clone());
    force_pk_not_null(&mut trial);
    trial.validate()?;
    if let TableConstraint::ForeignKey {
        columns,
        ref_table,
        ref_columns,
        on_delete,
        on_update,
        ..
    } = &constraint
    {
        validate_fk_target_in(
            wtx,
            &trial,
            columns,
            ref_table,
            ref_columns,
            *on_delete,
            *on_update,
        )?;
    }
    match &constraint {
        TableConstraint::PrimaryKey { .. } => {
            validate_not_null_in(wtx, table, &trial)?;
            validate_uniqueness_in(wtx, table, &trial)?;
        }
        TableConstraint::Unique { .. } => {
            validate_uniqueness_in(wtx, table, &trial)?;
        }
        TableConstraint::Check { .. } => {
            validate_table_checks_over_existing_in(wtx, table, &trial, &[&constraint])?;
        }
        TableConstraint::ForeignKey { .. } => {
            validate_existing_fk_children_in(wtx, table, &trial, &constraint)?;
        }
    }
    put_schema_in(wtx, tenant_scope, &trial)
}

/// Create the sequence a `SERIAL` column allocates through
/// (MEDULLA-ENGINE-PARITY-R013.2): `<table>_<column>_seq`, start 1, increment 1.
fn create_serial_sequence_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    column: &str,
) -> Result<(), String> {
    let def = medulla_tables::sequence::Sequence {
        name: medulla_storage_schema::sql_names::serial_sequence_name(table, column),
        start: medulla_storage::SERIAL_SEQUENCE_START as i64,
        increment: medulla_storage::SERIAL_SEQUENCE_INCREMENT as i64,
        cache: medulla_storage::SERIAL_SEQUENCE_CACHE,
    };
    sequence::create_in(wtx, tenant_scope, &def, false)?;
    Ok(())
}

/// Drop every serial sequence of `table` with the table.
fn drop_serial_sequences_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
) -> Result<(), String> {
    let schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    for column in schema.columns().iter().filter(|c| c.serial) {
        sequence::drop_in(
            wtx,
            tenant_scope,
            &medulla_storage_schema::sql_names::serial_sequence_name(table, &column.name),
            true,
        )?;
    }
    Ok(())
}

/// One row's allocation: its physical rowid and one value per `SERIAL` column
/// (column index, value), drawn from that column's sequence in the same write
/// transaction (MEDULLA-ENGINE-PARITY-R013.2).
#[derive(Debug, Clone)]
struct RowAlloc {
    rowid: u64,
    serials: Vec<(usize, i64)>,
}

/// Allocate `count` rows: consecutive rowids plus, for every `SERIAL` column,
/// `count` values from its sequence. A refused statement rolls the advance back
/// with the transaction.
fn alloc_rows(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    schema: &TableSchema,
    count: u64,
) -> Result<Vec<RowAlloc>, String> {
    let first_rowid = alloc_rowids(wtx, table, count)?;
    let mut firsts = Vec::new();
    for (ci, column) in schema
        .columns()
        .iter()
        .enumerate()
        .filter(|(_, c)| c.serial)
    {
        let name = medulla_storage_schema::sql_names::serial_sequence_name(table, &column.name);
        let first = sequence::alloc_in(wtx, tenant_scope, &name, count)?;
        firsts.push((ci, first));
    }
    Ok((0..count)
        .map(|offset| RowAlloc {
            rowid: first_rowid + offset,
            serials: firsts
                .iter()
                .map(|(ci, first)| (*ci, first + offset as i64))
                .collect(),
        })
        .collect())
}

/// Read+advance the per-table rowid allocator (the physical row key) by `count`,
/// returning the FIRST allocated value. The rowids `[first, first+count)` are the new
/// rows' physical keys; a SERIAL column reads back `rowid + 1` (1-based, never reused).
fn alloc_rowids(wtx: &SqlWrite<'_>, table: &str, count: u64) -> Result<u64, String> {
    let mut seq = wtx.open_table(SEQ)?;
    let first = seq
        .get(table)
        .map_err(map_err)?
        .map(|g| g.value())
        .unwrap_or(0);
    seq.insert(table, first + count).map_err(map_err)?;
    Ok(first)
}

/// Bound caller-controlled JSON before it reaches a Cell or a redb write. This
/// is intentionally checked at every DML boundary (INSERT defaults/supplied
/// values and UPDATE assignments), not only by the eventual MessagePack decoder;
/// a tenant cannot make an unbounded value transiently occupy the write txn.
fn validate_mutation_value(value: &Value) -> Result<(), String> {
    let encoded = serde_json::to_vec(value)
        .map_err(|error| format!("SQL mutation value is not serializable: {error}"))?;
    if encoded.len() > MAX_SQL_STORED_VALUE_BYTES {
        return Err("SQL mutation value exceeds storage value limit".to_string());
    }
    Ok(())
}

fn insert_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    col_order: &[String],
    rows: &[Vec<Value>],
) -> Result<Vec<Vec<Cell>>, String> {
    insert_in_at(
        wtx,
        tenant_scope,
        trigger::Chain::top(),
        table,
        col_order,
        rows,
    )
}

/// [`insert_in`] at a position in a chain of nested trigger writes
/// (MEDULLA-ENGINE-PARITY-R012.2).
fn insert_in_at(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    chain: trigger::Chain,
    table: &str,
    col_order: &[String],
    rows: &[Vec<Value>],
) -> Result<Vec<Vec<Cell>>, String> {
    if rows.len() > MAX_SQL_SCAN_ROWS {
        return Err(format!(
            "INSERT contains {} rows; maximum is {MAX_SQL_SCAN_ROWS}",
            rows.len()
        ));
    }
    let schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    let positional = positional_columns(&schema, table, col_order, rows)?;
    let col_order = positional.as_deref().unwrap_or(col_order);
    if trigger::insert_has_triggers(&schema) {
        return trigger::insert_triggered_in(
            wtx,
            tenant_scope,
            chain,
            table,
            col_order,
            rows,
            &schema,
        );
    }
    insert_plain_in(wtx, tenant_scope, table, col_order, rows)
}

/// `INSERT` without trigger handling (MEDULLA-ENGINE-PARITY-R012.1 runs triggers
/// around it row by row).
fn insert_plain_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    col_order: &[String],
    rows: &[Vec<Value>],
) -> Result<Vec<Vec<Cell>>, String> {
    if rows.len() > MAX_SQL_SCAN_ROWS {
        return Err(format!(
            "INSERT contains {} rows; maximum is {MAX_SQL_SCAN_ROWS}",
            rows.len()
        ));
    }
    let schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;

    // Resolve each named insert column to a schema index.
    let targets = resolve_targets(&schema, table, col_order)?;

    let keys = row_insert::GivenKeys::read_in(wtx, tenant_scope, &schema, &targets)?;
    let inserted = row_insert::insert_rows_in(
        wtx,
        row_insert::InsertTarget {
            tenant_scope,
            table,
            schema,
        },
        rows,
        |schema, row, alloc| build_insert_cells(schema, col_order, &targets, row, alloc),
        |cells| rmp_serde::to_vec_named(cells).map_err(|e| format!("encode row: {e}")),
    )?;
    keys.note_doubles(&inserted);
    Ok(inserted)
}

/// Resolve a named insert column list to schema indices (shared by the plain and
/// ON CONFLICT insert paths).
/// The target columns of a positional `INSERT INTO t VALUES …` (no column list):
/// the table's leading columns in declaration order, one per value, as in
/// Postgres. `None` when the statement names its columns. More values than
/// columns refuses.
fn positional_columns(
    schema: &TableSchema,
    table: &str,
    col_order: &[String],
    rows: &[Vec<Value>],
) -> Result<Option<Vec<String>>, String> {
    if !col_order.is_empty() {
        return Ok(None);
    }
    let width = rows.first().map_or(0, Vec::len);
    let columns = schema.columns();
    if width > columns.len() {
        return Err(format!(
            "INSERT has more expressions than target columns: {width} values, table `{table}` has {} columns",
            columns.len()
        ));
    }
    Ok(Some(
        columns[..width]
            .iter()
            .map(|column| column.name.clone())
            .collect(),
    ))
}

fn resolve_targets(
    schema: &TableSchema,
    table: &str,
    col_order: &[String],
) -> Result<Vec<usize>, String> {
    let mut targets = Vec::with_capacity(col_order.len());
    for name in col_order {
        let idx = schema
            .column_index(name)
            .ok_or_else(|| format!("column `{name}` does not exist in table `{table}`"))?;
        targets.push(idx);
    }
    Ok(targets)
}

/// Build one row's typed, schema-aligned cells: place supplied values, fill omitted
/// columns (SERIAL → its sequence's allocated value; else DEFAULT; else NULL / reject if NOT
/// NULL), and enforce per-column CHECK constraints. Shared by the plain and ON CONFLICT
/// insert paths (CONCEPT:MEDULLA-KG.query.delete-returning-sees-row).
fn build_insert_cells(
    schema: &TableSchema,
    col_order: &[String],
    targets: &[usize],
    row: &[Value],
    alloc: &RowAlloc,
) -> Result<Vec<Cell>, String> {
    let width = schema.columns().len();
    if row.len() != col_order.len() {
        return Err(format!(
            "INSERT column/value count mismatch: {} columns, {} values",
            col_order.len(),
            row.len()
        ));
    }
    let mut cells: Vec<Cell> = vec![Cell::Null; width];
    let mut supplied = vec![false; width];
    for (val, &idx) in row.iter().zip(targets.iter()) {
        validate_mutation_value(val)?;
        let col = &schema.columns()[idx];
        cells[idx] = coerce_named(&col.name, val, col.ty, col.nullable)?;
        supplied[idx] = true;
    }
    fill_omitted_insert_cells(schema, &mut cells, &supplied, alloc)?;
    validate_column_checks_in(schema, &cells)?;
    Ok(cells)
}

/// Fill every column an INSERT omitted: SERIAL takes the allocated `rowid + 1`,
/// else the column DEFAULT, else NULL — and a NOT NULL column with neither is
/// rejected.
fn fill_omitted_insert_cells(
    schema: &TableSchema,
    cells: &mut [Cell],
    supplied: &[bool],
    alloc: &RowAlloc,
) -> Result<(), String> {
    for (ci, col) in schema.columns().iter().enumerate() {
        if supplied[ci] {
            continue;
        }
        if col.serial {
            let value = alloc
                .serials
                .iter()
                .find(|(index, _)| *index == ci)
                .map(|(_, value)| *value)
                .ok_or_else(|| format!("serial column `{}` has no allocated value", col.name))?;
            cells[ci] = Cell::coerce(&Value::Number(value.into()), col.ty, false)?;
        } else if let Some(def) = &col.default {
            validate_mutation_value(def)?;
            cells[ci] = Cell::coerce(def, col.ty, col.nullable)?;
        } else if !col.nullable {
            return Err(format!(
                "NOT_NULL_VIOLATION: column `{}` is NOT NULL and was not supplied",
                col.name
            ));
        }
    }
    Ok(())
}

/// `INSERT … ON CONFLICT (…) DO NOTHING|DO UPDATE` (CONCEPT:MEDULLA-KG.query.delete-returning-sees-row). For each row: if a
/// UNIQUE/PK column value already exists (in the committed OR same-batch state), apply
/// the conflict action — skip (DO NOTHING) or merge the SET assignments into the
/// existing row (DO UPDATE); otherwise insert a fresh row. Returns the rows that were
/// inserted-or-updated (for `RETURNING`). The key-directory check of every written row
/// is the final integrity gate, so a DO UPDATE that itself introduces a duplicate still
/// aborts.
fn insert_on_conflict_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    col_order: &[String],
    rows: &[Vec<Value>],
    action: &ConflictAction,
) -> Result<Vec<Vec<Cell>>, String> {
    if rows.len() > MAX_SQL_SCAN_ROWS {
        return Err(format!(
            "INSERT contains {} rows; maximum is {MAX_SQL_SCAN_ROWS}",
            rows.len()
        ));
    }
    let schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    let positional = positional_columns(&schema, table, col_order, rows)?;
    let col_order = positional.as_deref().unwrap_or(col_order);
    let ctx = prepare_insert_on_conflict_context(wtx, table, col_order)?;
    let mut state = build_conflict_scan_state_in(
        wtx,
        table,
        ctx.width,
        &ctx.schema,
        &ctx.unique_cols,
        &ctx.composite_cols,
    )?;

    let spec = ConflictRowSpec {
        tenant_scope,
        table,
        col_order,
        targets: &ctx.targets,
        target_position_by_col: &ctx.target_position_by_col,
        schema: &ctx.schema,
        unique_cols: &ctx.unique_cols,
        composite_cols: &ctx.composite_cols,
    };
    let mut out = ConflictInsertOutcome::default();
    let mut rows_t = wtx.open_table(ROWS)?;
    for row in rows {
        process_insert_on_conflict_row(wtx, &spec, action, row, &mut rows_t, &mut state, &mut out)?;
    }
    drop(rows_t);
    finalize_insert_on_conflict(
        wtx,
        tenant_scope,
        table,
        &ctx.schema,
        &out.index_changes,
        &out.affected,
    )?;
    row_insert::GivenKeys::read_in(wtx, tenant_scope, &ctx.schema, &ctx.targets)?
        .note_doubles(&out.affected);
    Ok(out.affected)
}

/// The immutable, per-`INSERT ... ON CONFLICT` resolution every row-level
/// helper needs: the target table's name and schema plus the resolved column
/// geometry. Borrowed, built once from [`InsertOnConflictContext`] in
/// [`insert_on_conflict_in`] and threaded down unchanged -- the same
/// bundle-the-parameters shape as `medulla_server::mutation::MutationCtx`.
struct ConflictRowSpec<'a> {
    tenant_scope: &'a str,
    table: &'a str,
    col_order: &'a [String],
    targets: &'a [usize],
    /// `column index -> first supplied position in the INSERT`, for conflict detection.
    target_position_by_col: &'a [Option<usize>],
    schema: &'a TableSchema,
    unique_cols: &'a [usize],
    composite_cols: &'a [Vec<usize>],
}

/// The two accumulators an `ON CONFLICT` row loop appends to: the
/// inserted-or-updated rows (for `RETURNING`) and the per-row secondary-index
/// deltas consumed by [`finalize_insert_on_conflict`].
#[derive(Default)]
struct ConflictInsertOutcome {
    affected: Vec<Vec<Cell>>,
    index_changes: Vec<IndexChange>,
}

/// Per-call setup for `insert_on_conflict_in`: the target schema, the
/// resolved target-column positions, the set of unique (single-column)
/// columns, a `col -> first-supplied-position` directory, and the set of
/// multi-column PRIMARY KEY/UNIQUE constraints (NE-001 composite keys).
/// Factored out purely to keep `insert_on_conflict_in`'s own CCN low; none
/// of this logic changed.
struct InsertOnConflictContext {
    schema: TableSchema,
    width: usize,
    targets: Vec<usize>,
    unique_cols: Vec<usize>,
    target_position_by_col: Vec<Option<usize>>,
    composite_cols: Vec<Vec<usize>>,
}

fn prepare_insert_on_conflict_context(
    wtx: &SqlWrite<'_>,
    table: &str,
    col_order: &[String],
) -> Result<InsertOnConflictContext, String> {
    let schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    let width = schema.columns().len();
    let targets = resolve_targets(&schema, table, col_order)?;
    let unique_cols: Vec<usize> = schema
        .columns()
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is_unique())
        .map(|(i, _)| i)
        .collect();
    let mut target_position_by_col = vec![None; width];
    for (position, &column) in targets.iter().enumerate() {
        // Preserve the historical `position` behavior if a malformed INSERT names
        // the same target column more than once: the first supplied value wins for
        // conflict detection (row construction still retains its existing rules).
        target_position_by_col[column].get_or_insert(position);
    }

    // Keep the existing per-column directory and add one bounded directory for each
    // composite table-level key; this lets ON CONFLICT honor NE-001 keys without
    // turning the final authoritative uniqueness scan into a second authority.
    let composite_cols: Vec<Vec<usize>> = schema
        .constraints()
        .iter()
        .filter_map(|constraint| match constraint {
            TableConstraint::PrimaryKey { columns, .. }
            | TableConstraint::Unique { columns, .. }
                if columns.len() > 1 =>
            {
                Some(
                    columns
                        .iter()
                        .map(|name| {
                            schema
                                .column_index(name)
                                .expect("constraint column existence validated at DDL time")
                        })
                        .collect(),
                )
            }
            _ => None,
        })
        .collect();
    Ok(InsertOnConflictContext {
        schema,
        width,
        targets,
        unique_cols,
        target_position_by_col,
        composite_cols,
    })
}

/// Current unique-value snapshot (committed + staged), rebuilt from the
/// store, for ON CONFLICT lookup during `insert_on_conflict_in`.
struct ConflictScanState {
    existing: Vec<(u64, Vec<Cell>)>,
    row_slot: HashMap<u64, usize>,
    unique_rows: Vec<HashMap<String, u64>>,
    composite_rows: Vec<HashMap<String, u64>>,
}

/// Builds the ON CONFLICT lookup snapshot by scanning every existing row of
/// `table`. When the physical row table does not exist yet there are simply
/// no existing rows (an empty, not missing, snapshot).
fn build_conflict_scan_state_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    width: usize,
    schema: &TableSchema,
    unique_cols: &[usize],
    composite_cols: &[Vec<usize>],
) -> Result<ConflictScanState, String> {
    let mut state = ConflictScanState {
        existing: Vec::new(),
        row_slot: HashMap::new(),
        unique_rows: (0..unique_cols.len()).map(|_| HashMap::new()).collect(),
        composite_rows: (0..composite_cols.len()).map(|_| HashMap::new()).collect(),
    };
    let rows_t = wtx.open_table(ROWS)?;
    let mut scanned_rows = 0usize;
    let mut scanned_bytes = 0usize;
    for r in rows_t
        .range((table, 0u64)..=(table, u64::MAX))
        .map_err(map_err)?
    {
        let (k, v) = r.map_err(map_err)?;
        account_collection(&mut scanned_rows, &mut scanned_bytes, v.value().len())?;
        let mut cells: Vec<Cell> = decode_stored(v.value(), "row")?;
        if cells.len() < width {
            cells.resize(width, Cell::Null);
        }
        let rowid = k.value().1;
        record_existing_row_in_conflict_index(
            rowid,
            cells,
            schema,
            unique_cols,
            composite_cols,
            &mut state,
        );
    }
    Ok(state)
}

/// Records one already-committed row (`rowid`, `cells`) into the ON
/// CONFLICT lookup snapshot: its slot in `existing`, and its unique/
/// composite key entries (first row wins a duplicate key, mirroring the
/// pre-extraction scan -- a written row that duplicates a stored key is still
/// rejected by the final key-directory check).
fn record_existing_row_in_conflict_index(
    rowid: u64,
    cells: Vec<Cell>,
    schema: &TableSchema,
    unique_cols: &[usize],
    composite_cols: &[Vec<usize>],
    state: &mut ConflictScanState,
) {
    state.row_slot.insert(rowid, state.existing.len());
    for (slot, &column) in unique_cols.iter().enumerate() {
        if let Some(key) = unique_cell_key(&cells[column], schema.columns()[column].ty) {
            state.unique_rows[slot].entry(key).or_insert(rowid);
        }
    }
    for (slot, columns) in composite_cols.iter().enumerate() {
        if let Some(key) = composite_cell_key(&cells, columns, schema) {
            state.composite_rows[slot].entry(key).or_insert(rowid);
        }
    }
    state.existing.push((rowid, cells));
}

/// Same insertion shape as `record_existing_row_in_conflict_index`, for a
/// row that was just written by this same `insert_on_conflict_in` call
/// (fresh insert or DO UPDATE) rather than found in the pre-scan.
fn insert_row_into_conflict_index(
    rowid: u64,
    cells: &[Cell],
    schema: &TableSchema,
    unique_cols: &[usize],
    composite_cols: &[Vec<usize>],
    state: &mut ConflictScanState,
) {
    for (map, &column) in state.unique_rows.iter_mut().zip(unique_cols) {
        if let Some(key) = unique_cell_key(&cells[column], schema.columns()[column].ty) {
            map.entry(key).or_insert(rowid);
        }
    }
    for (map, columns) in state.composite_rows.iter_mut().zip(composite_cols) {
        if let Some(key) = composite_cell_key(cells, columns, schema) {
            map.entry(key).or_insert(rowid);
        }
    }
}

/// Inverse of `insert_row_into_conflict_index`: removes `rid`'s prior
/// key entries before a DO UPDATE overwrites them, so a changed unique
/// value cannot leave a stale directory entry pointing at the same row.
fn remove_row_from_conflict_index(
    rid: u64,
    cells: &[Cell],
    schema: &TableSchema,
    unique_cols: &[usize],
    composite_cols: &[Vec<usize>],
    state: &mut ConflictScanState,
) {
    for (map, &column) in state.unique_rows.iter_mut().zip(unique_cols) {
        if let Some(key) = unique_cell_key(&cells[column], schema.columns()[column].ty) {
            if map.get(&key) == Some(&rid) {
                map.remove(&key);
            }
        }
    }
    for (map, columns) in state.composite_rows.iter_mut().zip(composite_cols) {
        if let Some(key) = composite_cell_key(cells, columns, schema) {
            if map.get(&key) == Some(&rid) {
                map.remove(&key);
            }
        }
    }
}

/// Whether `row` conflicts with an existing row on a single-column UNIQUE/PK
/// value, then (if not) on a composite UNIQUE/PK value. `Ok(None)` means no
/// conflict: `row` is a fresh insert.
fn detect_conflict_rowid(
    row: &[Value],
    target_position_by_col: &[Option<usize>],
    schema: &TableSchema,
    unique_cols: &[usize],
    composite_cols: &[Vec<usize>],
    state: &ConflictScanState,
) -> Result<Option<u64>, String> {
    if let Some(rowid) =
        detect_unique_conflict(row, target_position_by_col, schema, unique_cols, state)?
    {
        return Ok(Some(rowid));
    }
    detect_composite_conflict(row, target_position_by_col, schema, composite_cols, state)
}

fn detect_unique_conflict(
    row: &[Value],
    target_position_by_col: &[Option<usize>],
    schema: &TableSchema,
    unique_cols: &[usize],
    state: &ConflictScanState,
) -> Result<Option<u64>, String> {
    // Coerce the supplied unique-column values to detect a conflict.
    for (slot, &uci) in unique_cols.iter().enumerate() {
        // The value this row supplies for the unique column (if any).
        let Some(pos) = target_position_by_col[uci] else {
            continue;
        };
        let col = &schema.columns()[uci];
        let supplied = coerce_named(&col.name, &row[pos], col.ty, col.nullable)?;
        if let Some(key) = unique_cell_key(&supplied, col.ty) {
            if let Some(&rowid) = state.unique_rows[slot].get(&key) {
                return Ok(Some(rowid));
            }
        }
    }
    Ok(None)
}

fn detect_composite_conflict(
    row: &[Value],
    target_position_by_col: &[Option<usize>],
    schema: &TableSchema,
    composite_cols: &[Vec<usize>],
    state: &ConflictScanState,
) -> Result<Option<u64>, String> {
    // Composite conflict detection is possible when all key columns are
    // explicitly supplied. Omitted columns are left to build_insert_cells
    // and the final uniqueness pass, preserving DEFAULT/SERIAL behavior.
    for (slot, columns) in composite_cols.iter().enumerate() {
        let mut supplied = Vec::with_capacity(columns.len());
        let mut complete = true;
        for &column in columns {
            let Some(pos) = target_position_by_col[column] else {
                complete = false;
                break;
            };
            let col = &schema.columns()[column];
            let value = coerce_named(&col.name, &row[pos], col.ty, col.nullable)?;
            let Some(key) = unique_cell_key(&value, col.ty) else {
                complete = false;
                break;
            };
            supplied.push(key);
        }
        if complete {
            let key = serde_json::to_string(&supplied).expect("Vec<String> is serializable");
            if let Some(&rowid) = state.composite_rows[slot].get(&key) {
                return Ok(Some(rowid));
            }
        }
    }
    Ok(None)
}

/// Encodes `cells` and writes them at `(table, rowid)`, enforcing the
/// stored-value size limit shared by every write path in this module.
fn write_conflict_row(
    rows_t: &mut redb::Table<'_, (&'static str, u64), &'static [u8]>,
    table: &str,
    rowid: u64,
    cells: &[Cell],
) -> Result<(), String> {
    let blob = encode_stored(cells, "row")?;
    rows_t
        .insert((table, rowid), blob.as_slice())
        .map_err(map_err)?;
    Ok(())
}

fn apply_do_update_assignments(
    table: &str,
    schema: &TableSchema,
    set: &serde_json::Map<String, Value>,
    cells: &mut [Cell],
) -> Result<(), String> {
    for (col, val) in set {
        validate_mutation_value(val)?;
        let idx = schema
            .column_index(col)
            .ok_or_else(|| format!("column `{col}` does not exist in table `{table}`"))?;
        let c = &schema.columns()[idx];
        cells[idx] = coerce_named(&c.name, val, c.ty, c.nullable)?;
    }
    Ok(())
}

fn validate_do_update_check_constraints(
    schema: &TableSchema,
    cells: &[Cell],
) -> Result<(), String> {
    for (ci, col) in schema.columns().iter().enumerate() {
        if let Some(check) = &col.check {
            if !check.holds(&cells[ci].to_typed_json(col.ty)) {
                return Err(format!(
                    "CHECK_VIOLATION: updated row violates CHECK constraint on column `{}`",
                    col.name
                ));
            }
        }
    }
    Ok(())
}

/// Merges a `DO UPDATE SET ...` conflict resolution into the existing row
/// `rid`: removes its stale directory entries, applies the SET
/// assignments, re-checks CHECK constraints, re-indexes, and writes the
/// row. Returns `(old_cells, new_cells)` for the caller's `affected`/
/// `index_changes` bookkeeping.
fn apply_conflict_do_update(
    rows_t: &mut redb::Table<'_, (&'static str, u64), &'static [u8]>,
    spec: &ConflictRowSpec<'_>,
    rid: u64,
    set: &serde_json::Map<String, Value>,
    state: &mut ConflictScanState,
) -> Result<(Vec<Cell>, Vec<Cell>), String> {
    let ConflictRowSpec {
        table,
        schema,
        unique_cols,
        composite_cols,
        ..
    } = *spec;
    let index = *state.row_slot.get(&rid).expect("conflict rowid present");
    let old_cells = state.existing[index].1.clone();
    remove_row_from_conflict_index(rid, &old_cells, schema, unique_cols, composite_cols, state);
    let mut new_cells = old_cells.clone();
    apply_do_update_assignments(table, schema, set, &mut new_cells)?;
    validate_do_update_check_constraints(schema, &new_cells)?;
    insert_row_into_conflict_index(rid, &new_cells, schema, unique_cols, composite_cols, state);
    write_conflict_row(rows_t, table, rid, &new_cells)?;
    state.existing[index].1 = new_cells.clone();
    Ok((old_cells, new_cells))
}

/// A fresh insert (no conflict): allocate one rowid, build + write the row,
/// and index it. Returns the new `(rowid, cells)` for the caller's
/// `affected`/`index_changes` bookkeeping.
fn apply_conflict_fresh_insert(
    wtx: &SqlWrite<'_>,
    rows_t: &mut redb::Table<'_, (&'static str, u64), &'static [u8]>,
    spec: &ConflictRowSpec<'_>,
    row: &[Value],
    state: &mut ConflictScanState,
) -> Result<(u64, Vec<Cell>), String> {
    let ConflictRowSpec {
        tenant_scope,
        table,
        col_order,
        targets,
        schema,
        unique_cols,
        composite_cols,
        ..
    } = *spec;
    let alloc = alloc_rows(wtx, tenant_scope, table, schema, 1)?
        .pop()
        .ok_or_else(|| "row allocation produced no row".to_string())?;
    let rowid = alloc.rowid;
    let cells = build_insert_cells(schema, col_order, targets, row, &alloc)?;
    write_conflict_row(rows_t, table, rowid, &cells)?;
    state.row_slot.insert(rowid, state.existing.len());
    insert_row_into_conflict_index(rowid, &cells, schema, unique_cols, composite_cols, state);
    state.existing.push((rowid, cells.clone()));
    Ok((rowid, cells))
}

/// Processes one input row of an `INSERT ... ON CONFLICT`: validates its
/// values, detects a conflict, and dispatches to skip (DO NOTHING),
/// `apply_conflict_do_update` (DO UPDATE), or `apply_conflict_fresh_insert`
/// (no conflict) -- pushing the outcome into `out`.
fn process_insert_on_conflict_row(
    wtx: &SqlWrite<'_>,
    spec: &ConflictRowSpec<'_>,
    action: &ConflictAction,
    row: &[Value],
    rows_t: &mut redb::Table<'_, (&'static str, u64), &'static [u8]>,
    state: &mut ConflictScanState,
    out: &mut ConflictInsertOutcome,
) -> Result<(), String> {
    for value in row {
        validate_mutation_value(value)?;
    }
    let conflict_rowid = detect_conflict_rowid(
        row,
        spec.target_position_by_col,
        spec.schema,
        spec.unique_cols,
        spec.composite_cols,
        state,
    )?;
    match (conflict_rowid, action) {
        (Some(_), ConflictAction::DoNothing) => { /* skip */ }
        (Some(rid), ConflictAction::DoUpdate(set)) => {
            let (old_cells, new_cells) = apply_conflict_do_update(rows_t, spec, rid, set, state)?;
            out.affected.push(new_cells.clone());
            out.index_changes
                .push((rid, Some(old_cells), Some(new_cells)));
        }
        (None, _) => {
            let (rowid, cells) = apply_conflict_fresh_insert(wtx, rows_t, spec, row, state)?;
            out.affected.push(cells.clone());
            out.index_changes.push((rowid, None, Some(cells)));
        }
    }
    Ok(())
}

/// Post-loop bookkeeping shared by every `insert_on_conflict_in` call:
/// secondary-index maintenance for every changed row, then the
/// authoritative uniqueness pass, then per-row CHECK/FOREIGN KEY
/// validation (CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001 --
/// fresh insert AND DO UPDATE merges both land in `affected`).
fn finalize_insert_on_conflict(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    schema: &TableSchema,
    index_changes: &[IndexChange],
    affected: &[Vec<Cell>],
) -> Result<(), String> {
    let indexes = TableIndexes::read_in(wtx, tenant_scope, table)?;
    for (rowid, old, new) in index_changes {
        maintain_indexed_row_in(
            wtx,
            &indexes,
            table,
            schema,
            *rowid,
            old.as_deref(),
            new.as_deref(),
        )?;
    }
    unique_keys::check_rows_in(
        wtx,
        table,
        schema,
        index_changes
            .iter()
            .filter_map(|(rowid, _, new)| new.as_deref().map(|cells| (*rowid, cells))),
    )?;
    for cells in affected {
        validate_row_constraints_in(wtx, schema, cells)?;
    }
    Ok(())
}

fn read_snapshot_rows(
    rows_table: &RowsReadTable,
    table: &str,
    schema: &TableSchema,
    first_row_id: u64,
    visibility: Option<&medulla_result_types::row_predicate::RowPredicate>,
) -> Result<SnapshotRows, String> {
    let width = schema.columns().len();
    let mut page = Vec::new();
    let mut encoded_bytes = 0usize;
    let mut scanned_bytes = 0usize;
    let mut last_processed_row_id = None;
    let mut has_more = false;
    // `scanned_rows` is the loop index by construction: both `break`s below
    // precede the point where a row counts as scanned.
    for (scanned_rows, row) in rows_table
        .range((table, first_row_id)..=(table, u64::MAX))
        .map_err(map_err)?
        .enumerate()
    {
        let (key, value) = row.map_err(map_err)?;
        if scanned_rows == ROW_SNAPSHOT_MAX_RECORDS {
            has_more = true;
            break;
        }
        let row_bytes = value.value().len();
        if scanned_bytes
            .checked_add(row_bytes)
            .is_none_or(|bytes| bytes > ROW_SNAPSHOT_MAX_SCAN_BYTES)
        {
            if scanned_rows == 0 {
                return Err("SQL row exceeds semantic snapshot scan limit".to_string());
            }
            has_more = true;
            break;
        }
        let mut cells: Vec<Cell> = decode_stored(value.value(), "row")?;
        scanned_bytes += row_bytes;
        if visibility.is_some_and(|predicate| !predicate.eval(&row_map(schema, &cells))) {
            last_processed_row_id = Some(key.value().1);
            continue;
        }
        if cells.len() > width {
            return Err("stored SQL row is wider than its schema".to_string());
        }
        cells.resize(width, Cell::Null);
        encoded_bytes += row_bytes;
        last_processed_row_id = Some(key.value().1);
        page.push(TableSnapshotRow {
            row_id: key.value().1,
            cells,
        });
    }
    let next_cursor = if has_more {
        last_processed_row_id
    } else {
        None
    };
    Ok((page, next_cursor, encoded_bytes, scanned_bytes))
}

/// [`Cell::coerce`] that names the column in a `NOT_NULL_VIOLATION`.
fn coerce_named(
    column: &str,
    value: &Value,
    ty: ColumnType,
    nullable: bool,
) -> Result<Cell, String> {
    Cell::coerce(value, ty, nullable).map_err(|error| {
        if error.starts_with("NOT_NULL_VIOLATION: ") {
            format!(
                "NOT_NULL_VIOLATION: null value in column `{column}` violates not-null constraint"
            )
        } else {
            error
        }
    })
}

/// Resolve an UPDATE's `SET` map into `(column index, coerced cell)` pairs,
/// validating each supplied value against the column's declared type/nullability.
fn resolve_update_assignments(
    schema: &TableSchema,
    table: &str,
    set: &serde_json::Map<String, Value>,
) -> Result<Vec<(usize, Cell)>, String> {
    let mut assigns: Vec<(usize, Cell)> = Vec::with_capacity(set.len());
    for (col, val) in set {
        validate_mutation_value(val)?;
        let idx = schema
            .column_index(col)
            .ok_or_else(|| format!("column `{col}` does not exist in table `{table}`"))?;
        let c = &schema.columns()[idx];
        assigns.push((idx, coerce_named(&c.name, val, c.ty, c.nullable)?));
    }
    Ok(assigns)
}

/// Per-column CHECK constraints on a row an UPDATE has just rewritten.
fn validate_updated_row_checks(schema: &TableSchema, cells: &[Cell]) -> Result<(), String> {
    for (ci, col) in schema.columns().iter().enumerate() {
        let Some(check) = &col.check else {
            continue;
        };
        if !check.holds(&cells[ci].to_typed_json(col.ty)) {
            return Err(format!(
                "CHECK_VIOLATION: updated row violates CHECK constraint on column `{}`",
                col.name
            ));
        }
    }
    Ok(())
}

/// CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001 — everything an UPDATE owes AFTER its row writes are
/// staged: secondary-index maintenance, uniqueness, then table-level CHECK +
/// outgoing FOREIGN KEY and the parent-side referential action for every OTHER
/// table whose FK references a column this UPDATE changed
/// (NO ACTION/RESTRICT/CASCADE/SET NULL).
fn finish_update_pass_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    schema: &TableSchema,
    changed: &[(u64, Vec<Cell>, Vec<Cell>)],
) -> Result<(), String> {
    let indexes = TableIndexes::read_in(wtx, tenant_scope, table)?;
    for (rowid, old_cells, new_cells) in changed {
        maintain_indexed_row_in(
            wtx,
            &indexes,
            table,
            schema,
            *rowid,
            Some(old_cells),
            Some(new_cells),
        )?;
    }
    unique_keys::check_rows_in(
        wtx,
        table,
        schema,
        changed
            .iter()
            .map(|(rowid, _, new_cells)| (*rowid, new_cells.as_slice())),
    )?;
    let mut visited = HashSet::new();
    for (rowid, old_cells, new_cells) in changed {
        validate_row_constraints_in(wtx, schema, new_cells)?;
        enforce_fk_on_parent_change_in(
            wtx,
            tenant_scope,
            table,
            *rowid,
            old_cells,
            Some(new_cells),
            &mut visited,
        )?;
    }
    Ok(())
}

fn update_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    set: &serde_json::Map<String, Value>,
    selector: &medulla_result_types::row_predicate::RowPredicate,
) -> Result<Vec<Vec<Cell>>, String> {
    Ok(update_rows_in(wtx, tenant_scope, table, set, selector)?
        .into_iter()
        .map(|(_, new)| new)
        .collect())
}

/// Every matched row as `(old cells, new cells)`.
fn update_rows_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    set: &serde_json::Map<String, Value>,
    selector: &medulla_result_types::row_predicate::RowPredicate,
) -> Result<Vec<UpdatedRow>, String> {
    update_rows_in_at(
        wtx,
        tenant_scope,
        trigger::Chain::top(),
        table,
        set,
        selector,
    )
}

/// [`update_rows_in`] at a position in a chain of nested trigger writes.
fn update_rows_in_at(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    chain: trigger::Chain,
    table: &str,
    set: &serde_json::Map<String, Value>,
    selector: &medulla_result_types::row_predicate::RowPredicate,
) -> Result<Vec<UpdatedRow>, String> {
    let schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    let assigns = resolve_update_assignments(&schema, table, set)?;
    let mut updated: Vec<UpdatedRow> = Vec::new();
    // CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001 — `(rowid, old_cells, new_cells)` for the parent-side
    // referential-action pass AFTER the write is staged.
    let mut changed: Vec<(u64, Vec<Cell>, Vec<Cell>)> = Vec::new();
    {
        // CONCEPT:MEDULLA-KG.query.compound-predicate-decode — the predicate is evaluated INSIDE
        // the open redb write txn (a row cannot change before commit).
        let hits = unique_keys::matching_rows_in(wtx, table, &schema, selector)?;
        let mut rows_t = wtx.open_table(ROWS)?;
        for (rowid, old_cells) in hits {
            let mut cells = old_cells.clone();
            for (idx, cell) in &assigns {
                cells[*idx] = cell.clone();
            }
            trigger::before_update(wtx, tenant_scope, chain, &schema, &old_cells, &mut cells)?;
            validate_updated_row_checks(&schema, &cells)?;
            let blob = encode_stored(&cells, "row")?;
            rows_t
                .insert((table, rowid), blob.as_slice())
                .map_err(map_err)?;
            updated.push((old_cells.clone(), cells.clone()));
            changed.push((rowid, old_cells, cells));
        }
    }
    finish_update_pass_in(wtx, tenant_scope, table, &schema, &changed)?;
    for (old_cells, new_cells) in &updated {
        trigger::after_update(wtx, tenant_scope, chain, &schema, old_cells, new_cells)?;
    }
    Ok(updated)
}

fn delete_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    selector: &medulla_result_types::row_predicate::RowPredicate,
) -> Result<Vec<Vec<Cell>>, String> {
    delete_in_at(wtx, tenant_scope, trigger::Chain::top(), table, selector)
}

/// [`delete_in`] at a position in a chain of nested trigger writes.
fn delete_in_at(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    chain: trigger::Chain,
    table: &str,
    selector: &medulla_result_types::row_predicate::RowPredicate,
) -> Result<Vec<Vec<Cell>>, String> {
    let schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    // Capture the pre-removal cells (CONCEPT:MEDULLA-KG.query.delete-returning-sees-row — DELETE … RETURNING sees the row
    // as it was before deletion).
    let mut removed: Vec<Vec<Cell>> = Vec::new();
    // CONCEPT:MEDULLA-KG.query.compound-predicate-decode — evaluated inside the write txn.
    let victims = unique_keys::matching_rows_in(wtx, table, &schema, selector)?;
    let mut rows_t = wtx.open_table(ROWS)?;
    for (_, cells) in &victims {
        trigger::before_delete(wtx, tenant_scope, chain, &schema, cells)?;
    }
    for (rowid, cells) in &victims {
        rows_t.remove((table, *rowid)).map_err(map_err)?;
        removed.push(cells.clone());
    }
    drop(rows_t);
    let indexes = TableIndexes::read_in(wtx, tenant_scope, table)?;
    for (rowid, cells) in &victims {
        maintain_indexed_row_in(wtx, &indexes, table, &schema, *rowid, Some(cells), None)?;
    }
    // CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001 — the parent-side referential action for every OTHER
    // table whose FK references a column of a row this DELETE removed.
    let mut visited = HashSet::new();
    for (rowid, cells) in &victims {
        enforce_fk_on_parent_change_in(
            wtx,
            tenant_scope,
            table,
            *rowid,
            cells,
            None,
            &mut visited,
        )?;
    }
    for cells in &removed {
        trigger::after_delete(wtx, tenant_scope, chain, &schema, cells)?;
    }
    Ok(removed)
}
