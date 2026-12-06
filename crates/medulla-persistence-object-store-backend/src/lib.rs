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

#[allow(missing_docs)] 
pub mod read_through;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
