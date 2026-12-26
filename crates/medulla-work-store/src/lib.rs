//! Layer: engine.
//! medulla-work-store: Durable work items and their capability records.
//!
//! Budget: 15,000 lines of Rust. Specs that land here: orchestration-vocabulary (work item store).

#![recursion_limit = "256"]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod redb_store;
