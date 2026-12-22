//! Arbitrary user-defined relational tables (CONCEPT:MEDULLA-KG.query.register-user-tables-alongside) — the first complete
//! increment of a real relational store living BESIDE the graph projection.
//!
//! Where `sql::providers` projects the GRAPH as a fixed schema-on-read `nodes` table,
//! this module lets an agent `CREATE TABLE` arbitrary typed tables (Prometheus
//! metrics, Langfuse time-series, stock bars, connector mirrors, ETL outputs), write
//! to them with full DML, and `SELECT … JOIN` them against the graph in ONE query.
//!
//! The catalog objects beside the user tables (property graphs, materialized views,
//! embedding bindings, index plans, the staged transaction ops) live in
//! `medulla_table_catalog`; the write-path constraint checks live in
//! `medulla_table_constraints`. This module holds:
//!   * [`store`] — the durable redb [`TableStore`]: a catalog system table + a
//!     per-table row store, all writes commit-before-ack at `Durability::Immediate`,
//!     persisting across restart.
//!   * [`ann_authority`] — the maintained ANN authority: the live, worker-built
//!     generation of every registered `hnsw`/`ivfflat` index, serving top-k reads
//!     with visibility applied inside the probe (RF-019).
//!   * [`matview`] — the materialized-view builders that read the store.
//!   * [`nearest`] — the nearest-neighbour ranking a `NEAREST` read carries.

pub mod ann_authority;
pub mod matview;
pub mod nearest;
pub mod store;

pub use ann_authority::{
    AnnFallbackReason, AnnIndexStatus, AnnLimits, AnnRefreshOutcome, AnnRefreshPolicy,
    AnnServeReceipt, AnnServingPath, AnnTopK, AnnTopKRequest, UserAnnAuthority,
};
pub use matview::{create_incremental_matview_txn, join_key_indexed};
pub use medulla_storage::{is_sql_catalog_file, SQL_CATALOG_DIR};
pub use store::{
    install_trigger_depth_max, install_trigger_machine_source, resolve_trigger_spec,
    retry_on_conflict, ConflictAction, CopiedRow, CopiedRows, TableStore, TriggerMachineSource,
    TXN_RETRY_EXHAUSTED,
};
