//! Layer: server.
//! medulla-server-graph-upkeep: The upkeep of a graph after a write: its semantic index and the consumer of enriched repositories.
//! Budget: 15,000 lines of Rust.

#![recursion_limit = "256"]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Semantic ANN index activation (W0.4, CONCEPT:MEDULLA-KG.storage.semantic-index-directory): the ONE
/// reopen-else-build-else-activate body plus the two triggers the boot-time task
/// cannot supply — the post-write hook and the periodic backstop — for a graph
/// created, or crossing `ANN_BUILD_THRESHOLD`, after boot. Gated with the `ann`
/// feature the mechanism requires; its durable tier additionally needs `ann-redb`.
#[cfg(feature = "ann")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod semantic_activation;
/// Holds the modules of `dispatch`.
pub mod dispatch {
    /// Holds the modules of `dispatch::graph_pipeline`.
    pub mod graph_pipeline {
        /// Holds the modules of `dispatch::graph_pipeline::repository_index`.
        pub mod repository_index {
            /// The module `dispatch::graph_pipeline::repository_index::consumer`.
            #[cfg(all(feature = "ast", feature = "redb"))]
            #[allow(missing_docs)]
            pub mod consumer;
        }
    }
}
