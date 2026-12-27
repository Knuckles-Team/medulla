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

mod change_set_tests;
mod core_readthrough_tests;
mod edge_identity_tests;
mod graph_concurrency_tests;
mod graph_tests;
mod image_tests;
mod index_tests;
mod jsonpath_tests;
mod lifecycle_tests;
mod memory_snapshot_tests;
#[cfg(feature = "security")]
mod rls_projection_cache_tests;
mod rls_tests;
#[cfg(feature = "security")]
mod rls_view_cache_tests;
mod row_markings_tests;
mod rows_image_tests;
mod sealed_record_tests;
mod snapshot_tests;
#[cfg(feature = "security")]
mod source_access_tests;
mod test_threads;
mod txn_maintenance_tests;
mod unreadable_tests;
mod version_commits_tests;
mod view_tests;
