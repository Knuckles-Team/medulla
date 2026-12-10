//! The served method handlers that write through the graph gateway.

// The imports the handlers that `use crate::dispatch::*` reach.

use std::sync::Arc;
use tokio::sync::RwLock;

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
use medulla_isolation::isolation::AccessLevel;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types::protocol::Request;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
use medulla_server_auth::access::check_graph_access;

/// Compiles client change-envelope drafts into governed envelopes under the verified context.
pub mod change_envelope_draft;
/// The served credential use receipt.
pub mod credential_receipt;
/// The served dashboard catalog asset.
pub mod dashboard;
/// The served business glossary.
pub mod glossary;
/// The served policy-evolution records.
pub mod policy_evolution;
/// A bulk RDF write parsed per chunk and committed once.
#[cfg(feature = "sparql-http")]
pub mod rdf_stage;
/// The coordinated SPARQL update and its cross-graph commit.
pub mod sparql_update;
/// The served stewardship store and change-request flow.
pub mod stewardship;
