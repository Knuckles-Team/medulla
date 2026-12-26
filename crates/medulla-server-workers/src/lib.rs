//! Layer: server.
//! medulla-server-workers: The background workers that the server starts and stops.
//! Budget: 15,000 lines of Rust.

#![recursion_limit = "256"]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// MEDULLA-UNIFIED-DATA-PLANE-R015.2.2.2: watermark capture of attached SQLite files.
#[cfg(feature = "federation")]
pub mod attached_poll;
/// CDC -> Kafka sink (CA-11, feature `cdc-kafka`, off by default). Reserved and EMPTY
/// until CA-11 implements it; landed by CA-17's single feature-stub commit so CA-11 never
/// edits this shared module list.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
#[cfg(feature = "cdc-kafka")]
pub mod cdc_sink;
/// / The downtime scheduler tick (MEDULLA-DURABLE-KERNEL-R101.3).
#[cfg(all(feature = "jobs", feature = "sparql"))]
pub mod downtime;
/// / The `memory_snapshot_synced` outbox consumer (MEDULLA-DURABLE-KERNEL-R085.4).
pub mod memory_snapshot_consumer;
/// The module `observer_drain`.
#[cfg(feature = "redb")]
pub mod observer_drain;
/// / The boot registration of the six-hourly paper intake schedule
/// / (MEDULLA-REPO-INGEST-R006.6).
#[cfg(feature = "jobs")]
pub mod paper_intake_schedule;
/// Cross-region async read-replica tier (CONCEPT:MEDULLA-KG.sharding.follower-pull-loop) + capacity guardrails
/// (CONCEPT:MEDULLA-KG.coordination.circuit-breaker): a bounded LSN replication log the primary ships over `/replicate`, an
/// async follower pull-loop that applies the tail via the canonical `mutation_apply::apply` path, and
/// the pure circuit-breaker / per-tenant-quota / backpressure guards the transport + the
/// follower consult. Behind `federation-search` (reuses the same pure-Rust `ureq` stack —
/// NO new dep, kept OUT of the Pi tier).
#[cfg(feature = "federation-search")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod replica;
/// / The retention cleanup tick (MEDULLA-DURABLE-KERNEL-R700.3).
#[cfg(any(
    feature = "server",
    feature = "query",
    feature = "security",
    feature = "redb"
))]
pub mod retention_cleanup;
/// EH-558: policy-driven expiry of sealed records through their owning op.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod sealed_retention;
/// / The engine's own semantic index stage worker (MEDULLA-FEDERATED-QUERY-R756).
#[cfg(all(feature = "redb", feature = "ann-redb", feature = "query"))]
pub mod semantic_stage_worker;
