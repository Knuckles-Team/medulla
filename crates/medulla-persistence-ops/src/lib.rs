//! medulla-persistence-ops: cold-tier offload, storage scrub and store upgrade.
//!
//! Layer F6 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 15,000 lines of Rust. Specs that land here: durable-graph-kernel (operations).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(all(feature = "cold-tier", feature = "redb"))]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod cold_tier_impl;
// Operator command over the storage kernel's registered offline store-format
// upgrades (inspect / apply), and the startup refusal that names it.
/// The rows that stay private when a store without sign-in is converted.
#[cfg(all(feature = "redb", feature = "security"))]
pub mod private_rows;
#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod store_upgrade;
// Background node-payload scrub (EH-384, CONCEPT:MEDULLA-KG.storage.node-payload-scrub):
// bounded, resumable, read-only detection of unreadable node rows between restarts.
#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod storage_scrub;

#[cfg(all(test, feature = "redb"))]
mod online_reshard_graft_tests;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
