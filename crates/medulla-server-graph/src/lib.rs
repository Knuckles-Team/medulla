//! Layer: server.
//! medulla-server-graph: Graph pipeline dispatch, SPARQL update dispatch and change envelopes.
//!
//! Budget: 15,000 lines of Rust. Specs that land here: none yet.

#![recursion_limit = "256"]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

// Fleet server registry stale-lease reaper (CONCEPT:MEDULLA-KG.sharding.server-registry, W2.5): periodic
// sweep that expires a `:Server` node whose `Method::RegisterServer`-issued
// lease has lapsed. Always declared (mirrors `semantic_activation` above) — the
// sweep is a no-op when nothing has registered.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod handlers;

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod dispatch;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
