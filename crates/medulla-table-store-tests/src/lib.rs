//! Layer: tests.
//! medulla-table-store-tests: the white-box tests of the user-table store, moved out
//! of medulla-table-store so the store crate holds its code within the line budget.
//!
//! Every module is a test module: the crate is empty outside the test build. It
//! turns on the store's `test-support` and `dev-scope-grant` features, whose seams
//! do not exist in a production build. Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg(test)]

#[path = "../../medulla-sql-tests/tests/common/as_request.rs"]
mod as_request;
mod column_blocks_tests;
mod embedding_binding_tests;
mod snapshot_pin_tests;
mod store_tests;
