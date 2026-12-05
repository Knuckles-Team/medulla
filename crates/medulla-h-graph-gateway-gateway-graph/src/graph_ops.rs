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
use medulla_isolation::isolation::AccessLevel;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types::protocol::Response;
use medulla_protocol_types::protocol::ResultPayload;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_api::compute::{compute_off_lock, weight_semantic_results};
use medulla_server_api::state::ServerState;
use medulla_server_auth::access::check_graph_access;
use medulla_server_auth::access::requires_write;
use medulla_server_mutation::{
    mutation, mutation::GatewayAuthzCtx, mutation::MutationCtx, mutation::MutationPlan,
};
/// Same boundary as [`commit_gateway`](medulla_server::api::ingest::graph::commit_gateway), for the five coalescable structural
/// writes (`AddNode`/`RemoveNode`/`AddEdge`/`RemoveEdge`/CAS) — routed through
/// `mutation::commit_coalescable_mutation` instead of `commit_mutation` so
/// their prepare→durable-commit→RAM-publish sequence can be queued onto the
/// per-graph routed-write-coalescer worker (CONCEPT:MEDULLA-KG.sharding.per-graph-write-coalescer, L18
/// rewrite) rather than run inline under this request's own lock hold. `apply`
/// must be `Send + 'static`: it may run on the worker task, after this
/// request's own stack frame is gone — every call site below already passes an
/// owned `move` closure over cloned `String`/`Vec<u8>` fields, so this is not a
/// new constraint on what those closures may capture.
pub async fn commit_gateway_coalescable<F>(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
    apply: F,
) -> Response
where
    F: FnOnce(&GraphCore) -> Result<ResultPayload, String> + Send + 'static,
{
    Box::pin(mutation::commit_coalescable_mutation(
        ctx, plan, method, apply,
    ))
    .await
}

#[allow(missing_docs)] // docs pending: reached across the crate split

pub mod architecture_exchange;
pub mod argument_map;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod assistant_profile;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod process_compile;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod retrieval_feedback;
pub mod run_failure_defect;
// MEDULLA-ORCH-VOCAB-R009.101.1: the harness session index write.
#[cfg(all(test, feature = "query"))]
pub mod discover_generation_tests;
#[cfg(all(test, feature = "query"))]
pub mod discover_seed_tests;
pub mod harness_session;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod discover_plan;
#[cfg(feature = "query")]
pub mod discover_quality;
pub mod domain_pack;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "finance")]
pub mod finance_accounting;
pub mod finance_alerts;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "finance")]
pub mod finance_order_limit_check;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "finance")]
pub mod finance_performance;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod gateway_graph;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
// MEDULLA-SRC-AUTH-R801: the reviewed policy source binding.
pub mod ops_context;
pub mod policy_source;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod semantic;
#[cfg(any(
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]

#[cfg(any(
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf",
    feature = "graphlearn",
    feature = "ml-pipeline"
))]
