//! medulla-server-served-observability-tests: the observability served-test partition of the
//! server-served test composition, split from medulla-server-served-tests.
//!
//! Layer F11a (MEDULLA-CONTRACT-R056.11). Every module is a test module: the crate
//! is empty outside the test build.
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg(test)]

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod split_tests;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
