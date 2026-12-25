//! The request boundary of graph dispatch: request decoding, preflight bounds and the helpers every dispatch module shares.

// The imports the request boundary reaches through `use super::*`.

#[cfg(feature = "ast")]
use std::sync::OnceLock;

use medulla_protocol_types::protocol::Method;

/// The right a request needs to each graph it names.
pub mod graph_right;
/// What a query policy of a graph lets through.
pub mod policy_door;
/// Request decoding and preflight bounds.
pub mod request_boundary;
/// Helpers shared by the dispatch modules: graph residency, graph read authority, typed responses and the request limits.
pub mod shared;
