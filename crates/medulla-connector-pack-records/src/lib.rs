//! Layer: service.
//! medulla-connector-pack-records: The stored rows of connector packs and their catalog state.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// The module `agent_row`.
#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_row;
/// The module `connector_pack_rows`.
#[cfg(feature = "redb")]
pub mod connector_pack_rows;
/// The module `decision_retry_allowance`.
#[cfg(feature = "redb")]
pub mod decision_retry_allowance;
/// Holds the modules of `agent_library`.
#[cfg(feature = "redb")]
pub mod agent_library {
    /// The module `agent_library::receipt`.
    #[allow(missing_docs)]
    pub mod receipt;
}
