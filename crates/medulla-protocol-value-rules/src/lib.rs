//! Layer: contract.
//! medulla-protocol-value-rules: The values a method carries and the rules they are held to: algorithm parameters with their defaults, inline material and the bounded list of batches.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Holds the modules of `change_envelope`.
pub mod change_envelope {
    /// The module `change_envelope::material`.
    #[allow(missing_docs)]
    pub mod material;
}
/// Holds the modules of `mutation_batch`.
pub mod mutation_batch {
    /// Holds the modules of `mutation_batch::model`.
    pub mod model {
        /// The module `mutation_batch::model::batch_list`.
        #[allow(missing_docs)]
        pub mod batch_list;
    }
}
/// Holds the modules of `protocol`.
pub mod protocol {
    /// Lane request DTOs carry `now_ms` for deterministic replay and test vectors.
    /// Dispatch must normalize/overwrite that field from the authoritative engine
    /// clock before authorization or persistence; a client-supplied timestamp is
    /// never trusted as freshness, expiry, or lease authority (RMDD-27 convention).
    /// Supporting wire types are split into focused child modules; re-exports preserve
    /// every historical `medulla_protocol_types::protocol::*` path used by clients and handlers.
    #[cfg(any(feature = "mining", feature = "ml-pipeline"))]
    #[allow(missing_docs)]
    pub mod support_00;
}
