//! Layer: handlers.
//! medulla-handler-query-sql: the moved partition of `medulla-handler-query-read`
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R076.3).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(any(feature = "query", feature = "cypher", feature = "graphql"))]
#[allow(missing_docs)]
pub mod query;

/// Moved from the facade (MEDULLA-CONTRACT-R056): the request-scoped SQL cancel
/// registry the served SQL reads register against.
#[cfg(feature = "query")]
pub mod request_cancel;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
