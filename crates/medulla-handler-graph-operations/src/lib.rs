//! Layer: handlers.
//! medulla-handler-graph-operations: graph operation handlers and harness admission, split from `medulla-handler-graph-gateway`.
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R076.3).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[allow(missing_docs)]
pub mod harness_admission;

#[allow(missing_docs)]
pub mod graph_ops;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
