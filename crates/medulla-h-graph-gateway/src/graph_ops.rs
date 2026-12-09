//! Graph-targeted operation handlers (node/edge CRUD, embeddings + semantic
//! search, topology/centrality/community algorithms, lifecycle/decay, ledger,
//! reasoning, and cross-graph fork/diff/subgraph-match). These borrow the graph
//! `core` (and, for cross-graph ops, the registry via `state`); heavy reads run
//! off-lock. The dispatch shell owns the cross-cutting write side-effects
//! (dirty/WAL/gauge) — handlers here only produce the `Response`.

use std::ops::ControlFlow;
use std::sync::Arc;
use tokio::sync::RwLock;

use medulla_graph_core::graph::GraphCore;
#[cfg(feature = "reasoning")]
use medulla_isolation::isolation::AccessLevel;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
#[cfg(feature = "reasoning")]
use medulla_server_auth::access::check_graph_access;
use medulla_server_auth::access::requires_write;
use medulla_server_mutation::{
    mutation, mutation::GatewayAuthzCtx, mutation::MutationCtx, mutation::MutationPlan,
};
#[allow(missing_docs)] // docs pending: reached across the crate split
// MEDULLA-DURABLE-KERNEL-R095.1001 — served agent bus roster.
pub mod bus;
/// The candidate source of mention resolution (MEDULLA-UNIFIED-DATA-PLANE-R030.6).
pub mod entity_resolution_source;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod finance_factors;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod finance_order_proposal;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod finance_receipts;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod finance_records;
pub mod gateway;
#[cfg(feature = "broker")]
pub mod gateway_broker;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod gateway_graph_routes;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(any(feature = "graphlearn", feature = "ml-pipeline"))]
pub mod gateway_mining_ml;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod harness_edit;
#[cfg(test)]
pub mod harness_edit_tests;
pub mod memory_cursor;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod memory_snapshot;
#[cfg(test)]
pub mod memory_snapshot_tests;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod memory_surface;
pub mod nl_correction;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod observation_state;
#[cfg(test)]
pub mod observation_state_tests;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod participant_derive;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod participant_surface;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod process_document;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod retention_cleanup;
pub mod schema_boundary;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod source_sync;
pub mod workflow_registry;
#[cfg(test)]
pub mod workflow_registry_tests;
#[cfg(any(
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
pub use finance_records::precheck_replicated_put;
#[cfg(any(
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf",
    feature = "graphlearn",
    feature = "ml-pipeline"
))]
pub use gateway::mining_response_to_gateway_result as gateway_response_result;
pub use gateway::try_handle_gateway;
