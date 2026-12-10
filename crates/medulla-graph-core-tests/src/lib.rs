//! medulla-graph-core-tests: the white-box tests of medulla-graph-core — the graph
//! store, its write transaction, the derived indexes and the index manager, under
//! single-threaded and concurrent load.
//!
//! Layer L3 (MEDULLA-CONTRACT-R056.11). Every module is a test module: the crate is
//! empty outside the test build. It reads the origin's private state only through the
//! accessors medulla-graph-core exposes under its `test-support` feature.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg(test)]

mod edge_identity_tests;
mod graph_concurrency_tests;
mod graph_tests;
mod index_tests;
mod sealed_record_tests;
mod test_threads;

/// Serializes the env-mutating property-index tests (env is process-global and Rust
/// runs tests on parallel threads), shared by the graph and index-manager tests.
pub(crate) static PROP_ENV_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
