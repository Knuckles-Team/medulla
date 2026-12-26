//! Layer: tests.
//! medulla-server-request-context-tests: the white-box tests of
//! medulla-server-request-context — the row rules of a writer, the stamps of a write, the
//! terminal outcome of a batch and the knobs.
//!
//! Every module is a test module: the crate is empty outside the test build. It reads the
//! origin's private items only through the functions the origin exposes under its
//! `test-support` feature.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg(test)]

use medulla_test_ambient_auth as _;

#[cfg(feature = "security")]
mod caller_rows_tests;
mod identity_metadata_tests;
mod knob_config_tests;
mod node_stamp_tests;
mod terminal_outcome_tests;
