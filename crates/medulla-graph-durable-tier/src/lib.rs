//! medulla-graph-durable-tier: the seams between the in-memory graph and its durable
//! tiers — read-through on a RAM miss, the Bloom filter that guards it, the cold
//! object-store tier and the JSONPath index persistence — split from medulla-graph-core.
//!
//! Layer L3 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 15,000 lines of Rust. Specs that land here: durable-graph-kernel (graph).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// CONCEPT:MEDULLA-KG.storage.bloom-negative-lookup-guard — lock-free per-graph Bloom
/// filter guarding the durable read-through negative-lookup path. Pure-Rust,
/// always compiled (no feature gate — the default/Pi build already links it).
pub mod bloom;
/// CONCEPT:MEDULLA-KG.storage.cold-object-store-tier — the cold object-store tier seam a
/// graph offloads its whole serialized state to and rehydrates from, plus its
/// in-memory default.
#[cfg(feature = "cold-tier")]
pub mod cold_tier;
/// CONCEPT:MEDULLA-KG.storage.path-index-store — durable JSONPath index persistence. The dep-free
/// `PathIndexPersistence` seam + in-memory default are always compiled; the
/// redb-backed `RedbPathIndexStore` is gated behind the `path-persist` feature.
pub mod path_persist;
/// CONCEPT:MEDULLA-KG.storage.read-through-seam-exercised — the per-graph read-through a
/// graph uses to fetch an evicted node's stored properties from the durable tier on a
/// RAM miss, and the factory that builds one per graph.
pub mod read_through;
// One test-only composition root for the kernel-owned stores this crate opens.
// Never compiled outside `cfg(test)`.
#[cfg(all(test, feature = "path-persist"))]
pub(crate) mod test_scope_grant;
