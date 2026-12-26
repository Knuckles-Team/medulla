//! Layer: tests.
//! medulla-handler-admin-source-tests: The served tests of the sources a connector pack declares: approval, sync and the source of a pack.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg(test)]

/// Holds the modules of `connector_pack_served`.
#[cfg(all(feature = "redb", feature = "blob"))]
pub mod connector_pack_served {
    /// The module `connector_pack_served::open_metadata_sync`.
    #[cfg(all(feature = "owl", feature = "shacl"))]
    pub mod open_metadata_sync;
    /// The module `connector_pack_served::pack_source`.
    #[cfg(all(feature = "owl", feature = "shacl"))]
    pub mod pack_source;
    /// The module `connector_pack_served::process_sync`.
    #[cfg(all(feature = "owl", feature = "shacl"))]
    pub mod process_sync;
    /// The module `connector_pack_served::source_approval`.
    #[cfg(all(feature = "owl", feature = "shacl"))]
    pub mod source_approval;
    /// The module `connector_pack_served::source_sync`.
    #[cfg(all(feature = "owl", feature = "shacl"))]
    pub mod source_sync;
    /// The module `connector_pack_served::sync_harness`.
    #[cfg(all(feature = "owl", feature = "shacl"))]
    pub mod sync_harness;
}

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
use medulla_test_ambient_auth as _;
