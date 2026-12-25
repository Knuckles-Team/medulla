//! Pure-data result bodies of the `storage` contract domain: the backup / restore
//! receipts and the SQLite `.db` transfer reports.
//!
//! They live here, at the bottom of the crate DAG, so the result contract
//! (`result_contract::storage`) can name the exact body a handler encodes.

/// Result bodies of the namespaced key-value surface.
pub mod kv;
pub use kv::{KvCasOutcome, KvEntry, KvNamespaceClass, KvScanPage, KvScanRow, KvWriteReceipt};
/// The SQL source-ingestion batch and its result.
pub mod source_batch;
pub use source_batch::{
    SqlSourceBatch, SqlSourceBatchDigests, SqlSourceBatchRequest, SqlSourceBatchResult,
    SqlSourceCell, SqlSourceDescriptor, SqlSourceFloat, SqlSourceJson, SqlSourceMappingDescriptor,
    SqlSourceRow, SqlSourceRows, SqlSourceText, SqlSourceVector,
};

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Integrity census of one physical recovery owner file: the row count of every
/// recovery-relevant table, as the storage kernel validated it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RecoveryStoreCounts {
    /// Store identity roots: one per file.
    pub store_roots: u64,
    /// Scopes bound to this file.
    pub scope_bindings: u64,
    /// Mutation batches, prepared and committed.
    pub batches: u64,
    /// Batches still prepared.
    pub prepared: u64,
    /// Committed batches.
    pub committed: u64,
    /// Recorded maintenance claims.
    pub maintenance_claims: u64,
    /// Scope version rows.
    pub versions: u64,
    /// Scope fence rows.
    pub fences: u64,
    /// Outbox events.
    pub outbox: u64,
    /// Encrypted private payloads, each authenticated.
    pub encrypted_private_payloads: u64,
    /// Request nonces kept against a replay.
    pub replay_nonces: u64,
    /// Request operations kept against a replay.
    pub replay_operations: u64,
    /// Maintenance-class batches.
    pub maintenance: u64,
}

/// What a backup bundle holds of one store (MEDULLA-DURABLE-KERNEL-R862.18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum StoreState {
    /// The bundle holds a copy of the store.
    Contained,
    /// The bundle holds no copy; the restored engine builds the content again.
    Derived,
    /// The content lies in an object store outside the engine, which the bundle names.
    Foreign,
    /// The engine had no such store when the backup started.
    Empty,
    /// The engine had the store and the bundle does not hold it.
    Missing,
}

/// The state of one store in a bundle, with what a person has to know about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StoreEntry {
    /// What the bundle holds of the store.
    pub state: StoreState,
    /// Why the bundle holds no copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The copied rows of a contained store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u64>,
    /// The place of a foreign store. It never holds a credential.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// The SHA-256 over the sorted content digests the engine refers to in a foreign store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
}

/// Result of `Method::Backup`: aggregate counts of the published bundle. It carries
/// no local path and no raw label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct BackupReceipt {
    /// Shard files written into the bundle.
    pub shards: usize,
    /// Distinct graph scopes the bundle carries.
    pub graph_scopes: u64,
    /// Per-shard recovery census, in shard order.
    pub shard_counts: Vec<RecoveryStoreCounts>,
    /// In-doubt cross-shard participant prepare records carried.
    pub xshard_prepares: u64,
    /// Retained cross-shard coordinator decisions carried.
    pub xshard_decisions: u64,
    /// Non-shard durable stores copied into the bundle, as `file name -> rows copied`.
    pub bundled_stores: BTreeMap<String, u64>,
    /// Stores that this engine holds on disk and the bundle does NOT carry, as `file name ->
    /// why`. A restore of the bundle comes up without their rows.
    pub excluded_stores: BTreeMap<String, String>,
    /// The state of every store, by its path in the data directory.
    #[serde(default)]
    pub stores: BTreeMap<String, StoreEntry>,
    /// What a person has to know about the bundle, one sentence each: a store that is missing or
    /// lies elsewhere, and references to files that the engine does not hold.
    #[serde(default)]
    pub notices: Vec<String>,
    /// References of the records to files that the engine does not hold.
    #[serde(default)]
    pub dangling_references: u64,
    /// Admin coordinator batches carried.
    pub admin_batches: u64,
    /// Admin coordinator parents still prepared.
    pub prepared_parents: u64,
    /// Encrypted staged recovery plans carried.
    pub encrypted_recovery_plans: u64,
}

/// The outbox rows of one target that wait while the engine is held.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct HeldOutbox {
    /// The graph whose events wait.
    pub graph: String,
    /// The consumer they wait for, as the ledger names it.
    pub consumer: String,
    /// The topic the consumer reads.
    pub topic: String,
    /// The rows that wait.
    pub rows: u64,
    /// More rows can wait than the count says.
    #[serde(default)]
    pub at_least: bool,
    /// When the oldest of them was made, in Unix milliseconds.
    pub oldest_ms: u64,
}

/// Result of `Method::ReleaseHold`: whether the engine is held, and what waits for its release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct HoldReport {
    /// The engine is held after this call.
    pub held: bool,
    /// This call released it.
    pub released: bool,
    /// Why the engine is or was held; absent when it was not held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Since when, in Unix milliseconds; absent when it was not held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_ms: Option<u64>,
    /// When the backup was made that the content came from, in Unix milliseconds: rights and
    /// approvals are those of this time, also those that were withdrawn since. Absent for a copied
    /// store, which has those of the time of the copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rights_from_ms: Option<u64>,
    /// What the configured object root has that this engine does not, one sentence for each graph.
    /// The engine is not released while there is any.
    #[serde(default)]
    pub object_root_moved: Vec<String>,
    /// Schedules with a time that passed and that nobody acted on. A release records these times
    /// as missed and fires none of them.
    pub schedules_due: u64,
    /// The oldest of these times, in Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedules_oldest_ms: Option<u64>,
    /// The outbox rows that wait, by target.
    pub outbox: Vec<HeldOutbox>,
    /// The record of what an earlier release left out is lost, so the release has to name
    /// `drop_before_ms`; 0 delivers every row that waits.
    #[serde(default)]
    pub drop_before_required: bool,
    /// Rows made before this time are not delivered after the release, in Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_before_ms: Option<u64>,
}

/// Result of `Method::Restore`: the opaque stage reference an operator swaps in, plus
/// the import totals. Portable: no username or filesystem reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RestoreReceipt {
    /// Deterministic opaque token naming the staged restore.
    pub stage_ref: String,
    /// Shard count the persist dir was rebuilt at.
    pub restored_shards: usize,
    /// Distinct graphs imported.
    pub graphs: usize,
    /// Node rows imported.
    pub nodes: u64,
    /// Edge rows imported.
    pub edges: u64,
    /// Rows of the graphs' own operation ledgers imported.
    pub ledger: u64,
    /// Semantic-store rows imported.
    pub semantic: u64,
    /// Audit-chain rows imported, verbatim.
    pub audit: u64,
    /// Change-envelope and mutation-kernel ledger rows imported.
    pub auxiliary: u64,
    /// File-wide rows imported, which belong to no single graph.
    pub global: u64,
    /// In-doubt cross-shard participant prepare records carried.
    pub xshard_prepares: u64,
    /// Retained cross-shard coordinator decisions carried.
    pub xshard_decisions: u64,
    /// Admin coordinator batches carried.
    pub admin_batches: u64,
    /// Admin coordinator parents still prepared.
    pub prepared_parents: u64,
    /// Encrypted staged recovery plans carried.
    pub encrypted_recovery_plans: u64,
    /// The state of every store in the bundle, by its path in the data directory.
    #[serde(default)]
    pub stores: BTreeMap<String, StoreEntry>,
    /// What a person has to know about the restored engine, one sentence each.
    #[serde(default)]
    pub notices: Vec<String>,
    /// References of the restored records to files that the bundle does not hold.
    #[serde(default)]
    pub dangling_references: u64,
}

/// Rows transferred for one SQLite user table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SqliteTableRows {
    /// The user table.
    pub table: String,
    /// Rows transferred.
    pub rows: u64,
}

/// Where an imported table set came from. The only source is a SQLite `.db` file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SqliteImportSource {
    /// A SQLite `.db` file.
    #[serde(rename = "sqlite")]
    Sqlite,
}

/// Result of `Method::ImportSqliteFile`, also the durable batch result a replay
/// returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SqliteImportReport {
    /// Where the tables came from.
    pub source: SqliteImportSource,
    /// Rows imported, per table.
    pub imported_tables: Vec<SqliteTableRows>,
}

/// Where an exported table set was published: always the configured private transfer
/// root, never a host path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SqliteExportDestination {
    /// The configured private transfer root.
    #[serde(rename = "transfer-root")]
    TransferRoot,
}

/// Result of `Method::ExportSqliteFile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SqliteExportReport {
    /// Where the file was published.
    pub destination: SqliteExportDestination,
    /// Rows exported, per table.
    pub exported_tables: Vec<SqliteTableRows>,
}
