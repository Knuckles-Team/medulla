//! medulla-h-query-read: method handlers (query). Split out of the `medulla-engine` facade (MEDULLA-CONTRACT-R056.11);
//! layer 5 of the crate layering (MEDULLA-CONTRACT-R056).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "nl-query")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod nl;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(any(feature = "query", feature = "cypher", feature = "graphql"))]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod query;

/// The request-scoped SQL cancel registry moved to the partition crate
/// (MEDULLA-CONTRACT-R077.3); re-exported so `request_cancel` keeps its path.
#[cfg(feature = "query")]
pub use medulla_h_query_read_explain_handlers::request_cancel;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;

// Source-query approval limits over the federation surface (MEDULLA-FEDERATED-QUERY-R085.6).
#[cfg(test)]
mod federation;
