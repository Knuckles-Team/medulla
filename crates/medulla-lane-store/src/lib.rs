//! Layer: engine.
//! medulla-lane-store: Development lane records in the store.
//!
//! Budget: 15,000 lines of Rust. Specs that land here: development-lifecycle (lane store).

#![recursion_limit = "256"]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod redb_store;
