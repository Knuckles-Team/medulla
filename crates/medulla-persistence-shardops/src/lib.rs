//! medulla-persistence-shardops: shard operations over the durable redb shard set —
//! offline shard migration, online resharding, rebalancing plans, the tenant catalog,
//! online backup and restore, and the durable-store registry. Split out of
//! `medulla-persistence` (a BELOW cut: the origin depends on this crate, never the
//! reverse); layer 3 of the crate layering (MEDULLA-CONTRACT-R056).
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R077.3).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Bounded waits on the shard-owner writer thread's command replies.
pub mod writer_reply;

/// The durable shard layout every shard file shares: routing and file-wide control tables.
#[cfg(feature = "redb")]
pub mod shard_layout;

/// The admin-mutations store's private-payload integrity authority.
#[cfg(feature = "redb")]
pub mod admin_integrity;

// The canonical registry of every durable redb store the engine opens under a persist
// dir, plus each store's backup scope (bundled / deliberately excluded, with a reason).
// Consumed by `backup` so a bundle is self-describing about what a restore restores.
#[cfg(feature = "redb")]
pub mod durable_stores;

// M3 — catalog-driven resharding (CONCEPT:MEDULLA-KG.sharding.atomic-shard-swap / MEDULLA-031). Both are redb-only:
//   * `shard_migrate` — OFFLINE K-shard migration tool that rewrites an existing
//     canonical `graph-<n>.redb` set into a new K using the SAME routing,
//     preserving every durable row verbatim (incl. the tamper-evident audit chain).
//   * `tenant_catalog` — durable graph/tenant→shard (and future →node) map + a
//     read-only routing-override seam, defaulting to MEDULLA-026 FNV-1a when empty.
#[cfg(feature = "redb")]
pub mod shard_migrate;

#[cfg(feature = "redb")]
pub mod tenant_catalog;

#[cfg(feature = "redb")]
pub mod catalog_rebuild;

// M3 keystone (CONCEPT:MEDULLA-KG.backend.catalog-shard-resolve / MEDULLA-034), redb-only:
// `online_reshard` moves ONE graph between shards while the engine RUNS (verbatim
// row copy + catalog route flip + source GC), building on MEDULLA-030's copy + MEDULLA-031's
// catalog. The keystone the offline MEDULLA-030 tool skips.
#[cfg(feature = "redb")]
pub mod online_reshard;

// M3 R3 — rebalancing planner (CONCEPT:MEDULLA-KG.sharding.even-load-rebalance). A PURE, deterministic policy layer
// over observable per-shard/per-graph load + the MEDULLA-031 catalog that EMITS a plan of
// `{graph, from_shard, to_shard}` moves to even out load. It does NOT execute the
// plan — that is R1 online resharding (online_reshard above). Parallel-safe, no M2 dep.
#[cfg(feature = "redb")]
pub mod rebalance;

// MEDULLA-090 — online consistent backup/restore + PITR foundation. Redb-only:
//   * `backup` — per-shard `begin_read()` MVCC snapshot (MEDULLA-027) streamed verbatim
//     (reusing MEDULLA-030's raw-row copy) into a portable bundle + manifest, ONLINE (no
//     stop-the-world), with stable admin/cross-shard recovery-boundary fingerprints;
//     preserves at-rest ciphertext + the KG-2.231 audit chain byte-for-byte.
//   * `restore_bundle` — rebuilds a persist-dir from a bundle (verbatim import via the
//     MEDULLA-030 migration engine; supports re-shard-on-restore). Backing the DR / PITR story.
#[cfg(feature = "redb")]
pub mod backup;

/// Whether the files that the records of a bundle name are in the bundle.
#[cfg(feature = "redb")]
pub mod bundle_references;

// The registered offline upgrade of one private store copy, shared by restore and `store-upgrade`.
#[cfg(feature = "redb")]
pub mod store_copy_upgrade;

// One run of a restore, its marker, and what a run that was cut off leaves behind.
#[cfg(feature = "redb")]
pub mod restore_run;

/// The rule that a backup and an online move exclude each other.
pub mod move_or_backup;

/// The checks of a backup and a restore, each with a sentence for the caller.
#[cfg(feature = "redb")]
pub mod refused_check;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
