//! Layer: service.
//! medulla-persistence-state-stores: The small state stores of the server and the certificate of a commit over several shards.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// The module `doc_state_store`.
#[cfg(feature = "redb")]
pub mod doc_state_store;
/// MEDULLA-MEDIA-VOCAB-R001.102.2: the durable graph-sourced semantic binding registry owner file.
#[cfg(feature = "redb")]
pub mod graph_source_binding_store;
/// MEDULLA-OBSERVE-R008.2: the durable startup reports of the last boots, one owner file.
#[cfg(feature = "redb")]
pub mod observe_startup_store;
/// MEDULLA-DURABLE-KERNEL-R076.2: the durable scheduler policy owner file.
#[cfg(feature = "redb")]
pub mod scheduler_config_store;
/// Holds the modules of `redb_backend`.
#[cfg(feature = "redb")]
pub mod redb_backend {
    /// The module `redb_backend::xshard_certificate`.
    #[allow(missing_docs)]
    pub mod xshard_certificate;
}
