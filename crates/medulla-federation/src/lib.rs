//! medulla-federation: Federated planning across sources: federation optimizer, SSRF guard and remote engines.
//!
//! Layer L5 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 25,000 lines of Rust. Specs that land here: federated-query-and-reasoning (federation).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Column lineage derived from SQL on the shared parser (MEDULLA-UNIFIED-DATA-PLANE-R763.2).
#[cfg(feature = "federation-sql")]
pub mod column_lineage;
/// Raw `information_schema` read of a live MySQL or MariaDB server
/// (MEDULLA-UNIFIED-DATA-PLANE-R014.2.2). The type map and catalog assembly live in `medulla-plan`.
#[cfg(feature = "federation-sql")]
pub mod mysql_introspect;
#[cfg(feature = "federation-sql")]
pub mod pg_introspect;
/// Profile reads against attached SQL sources (MEDULLA-UNIFIED-DATA-PLANE-R761.3).
#[cfg(feature = "federation-sql")]
pub mod source_profile;
/// Statement parsing and referenced-table analysis on the shared parser
/// (MEDULLA-UNIFIED-DATA-PLANE-R763.2, R764.3.1).
/// Query logs of attached SQL sources (MEDULLA-UNIFIED-DATA-PLANE-R764.7).
#[cfg(feature = "federation-sql")]
pub mod source_query_log;
#[cfg(feature = "federation-sql")]
pub mod sql_analysis;
// MEDULLA-UNIFIED-DATA-PLANE-R007 — named pushdown operations and a dialect's
// declared capability set, refusing an unknown operation name.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod federation_capabilities;
// The federation foreign-source seam (CONCEPT:MEDULLA-KG.query.query-federation) — the `ForeignSource` trait +
// the remote-engine / HTTP-JSON kinds backing `Op::ForeignScan`. Implies `query`.
/// A live ClickHouse table read through a host-registered reader (MEDULLA-UNIFIED-DATA-PLANE-R017.2.2).
#[cfg(feature = "federation")]
pub mod clickhouse_foreign;
#[cfg(feature = "federation")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod federation;
/// AGE graph reads bound to the existing guarded PostgreSQL federation transport
/// (MEDULLA-DURABLE-KERNEL-R024.1).
#[cfg(feature = "federation-sql")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod federation_age;
/// The brain-guarded backend source (MEDULLA-DURABLE-KERNEL-R024.6): typed shape
/// validation plus an explicit, named refusal, since no bound guard-policy
/// evaluation driver exists yet.
#[cfg(feature = "federation")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod federation_brain_guarded;
/// The one quoting rule for generated `Cypher` property keys
/// (MEDULLA-FEDERATED-QUERY-R053.100). The Cypher source is bound for the AGE
/// backend only (MEDULLA-DURABLE-KERNEL-R024.3, `federation_age`).
#[cfg(feature = "federation")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod federation_cypher_keys;
/// The federation optimizer (EH-563): capability-driven pushdown of keys, limits and pages
/// into foreign sources, bind joins, the per-query network budget and the fragment trace.
#[cfg(feature = "federation")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod federation_opt;
/// The Spark job backend source's explicit-registration half
/// (MEDULLA-DURABLE-KERNEL-R024.8): typed `artifact://`-scheme shape validation
/// plus an explicit, named refusal, since no bound Spark artifact-store
/// driver exists yet. `federation::source_for`'s generic dispatch already
/// refuses an inline `SparkBatch` spec through `Oq2Unbound`; this is the
/// per-registration counterpart `federation_age`/`federation_trino` give
/// their own backend.
#[cfg(feature = "federation")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod federation_spark;
/// The one outbound-destination gate for federation (HTTP URLs, SQL DSN hosts).
#[cfg(feature = "federation")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod federation_ssrf;
/// The one explicit TLS client configuration of every outbound engine client
/// (MEDULLA-DURABLE-KERNEL-R881.1).
#[cfg(feature = "outbound-tls")]
pub mod outbound_tls;
/// Learned, provenanced join cardinality statistics for ordering joins across foreign
/// sources (MEDULLA-FEDERATED-QUERY-R048.1 — typed-model slice of R048).
#[cfg(feature = "federation")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod federation_stats;
/// Explicitly bound, probed Trino client protocol source (EH-580).
#[cfg(feature = "federation-sql")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod federation_trino;
/// The write-side mirror-target seam (MEDULLA-DURABLE-KERNEL-R024.2) — the
/// `MirrorTarget` trait binding a [`medulla_query_types::wire::MirrorTargetSpec`] to a
/// driver. Mirrors `federation`'s read-side `ForeignSource` seam.
#[cfg(feature = "federation")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod mirror_target;
/// A live SQLite file as a foreign source, read through the lock-free WAL snapshot
/// reader (MEDULLA-UNIFIED-DATA-PLANE-R015.2.2.3).
#[cfg(feature = "federation")]
pub mod sqlite_foreign;
/// Warehouse and lake sources read through a host-registered reader (MEDULLA-UNIFIED-DATA-PLANE-R020.2.2).
#[cfg(feature = "federation")]
pub mod warehouse_foreign;
// The federation foreign-scan + compose-join-with-local proofs (CONCEPT:MEDULLA-KG.query.query-federation):
// a mock HTTP/JSON source joined with the local graph in ONE plan == the manual join.
#[cfg(all(test, feature = "federation"))]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
mod federation_tests;
// The federation NAME-REGISTRY proofs (CONCEPT:MEDULLA-KG.query.closure-backed-source): a registered source resolves by
// name (`Named` `Op::ForeignScan` + `Op::Foreign`), composes with a local Join, an
// unbound name errors cleanly, and an empty/absent registry keeps the prior behavior.
#[cfg(all(test, feature = "federation"))]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
mod federation_registry_tests;
// The external-SQL federation proofs (CONCEPT:MEDULLA-KG.query.feature): an external relational-SQL
// source (`ForeignSourceSpec::Sql`) joined with the local graph in ONE plan == the
// manual join, plus the real sqlx DSN path errors cleanly when unreachable.
#[cfg(all(test, feature = "federation-sql"))]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
mod federation_sql_tests;
