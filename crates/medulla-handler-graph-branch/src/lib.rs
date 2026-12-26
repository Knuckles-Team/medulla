//! Layer: handlers.
//! medulla-handler-graph-branch: The branch methods of a graph: fork, merge, publish, landing policy and time travel.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Holds the modules of `graph_ops`.
pub mod graph_ops {
    /// MEDULLA-BRANCH-MERGE-R001 — served branch registry.
    #[cfg(feature = "redb")]
    #[allow(missing_docs)]
    pub mod branch;
}
