//! Layer: engine.
//! medulla-resource-store: Resource reservations, capacity leases and enrichment budgets.
//!
//! Budget: 15,000 lines of Rust. Specs that land here: durable-graph-kernel (leases, scheduler).

#![recursion_limit = "256"]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod redb_store;

// MEDULLA-PLACEMENT-R781.1 — reservation machine tests.
#[cfg(test)]
mod tests;
