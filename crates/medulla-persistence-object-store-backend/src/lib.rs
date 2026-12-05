//! medulla-persistence-object-store-backend: the moved partition of `medulla-persistence`
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R076.3).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "redb")]
pub mod branch_registry_store;

#[cfg(feature = "redb")]
#[allow(missing_docs)] 
pub mod cluster_hierarchy_store;

#[cfg(feature = "redb")]
#[allow(missing_docs)] 
pub mod cold_offload;

#[cfg(feature = "cost")]
#[allow(missing_docs)] 
pub mod cost;

#[cfg(feature = "redb")]
#[allow(missing_docs)] 
pub mod node_info_store;

#[cfg(feature = "object-store")]
pub mod object_store_backend;

#[allow(missing_docs)] 
pub mod read_through;

#[cfg(feature = "redb")]
#[allow(missing_docs)] 
pub mod tenant_catalog;

#[cfg(feature = "redb")]
#[allow(missing_docs)] 
pub mod redb_backend;

/// Recovers the concrete [`redb_backend::RedbBackend`] from a
/// `dyn PersistenceBackend` (the former `PersistenceBackend::as_redb`).
#[cfg(feature = "redb")]
pub trait AsRedb {
    /// The concrete redb backend, or `None` for any other backend.
    fn as_redb(&self) -> Option<&redb_backend::RedbBackend>;
}

#[cfg(feature = "redb")]
impl<'a> AsRedb for dyn medulla_server_api::api::persistence::PersistenceBackend + 'a {
    fn as_redb(&self) -> Option<&redb_backend::RedbBackend> {
        self.as_any()
            .and_then(|any| any.downcast_ref::<redb_backend::RedbBackend>())
    }
}

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
