//! Dispatch re-entry seam (`DispatchApi`): lower crates call back into the method router.
//!
//! The router, the Raft apply callbacks and the repository-enrichment consumer live in
//! `medulla-server`. Crates below it reach them through [`DispatchApi`], installed on the
//! `dispatch` slot of the [`super::registry::SeamRegistry`]. Every method returns a boxed future so
//! the trait stays object safe; the free functions below look the implementation up from the
//! state and map a missing installation to the caller's existing internal error.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use tokio::sync::RwLock;

use crate::state::ServerState;
use medulla_catalog_types::connector_pack::pack_graphs::PackGraphs;
use medulla_protocol_contracts::support_04::Response;
#[cfg(all(feature = "raft", feature = "jobs"))]
use medulla_protocol_contracts::support_04::ResultPayload;
#[cfg(feature = "raft")]
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types::protocol::Request;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;

/// What a feature-gated seam item answers when the installed implementation was built without
/// that feature: every gated item has a default, so an implementation compiles under any
/// feature set its crate is built with.
#[cfg(any(
    feature = "federation-search",
    feature = "nl-query",
    feature = "amqp-wire",
    feature = "mqtt-wire",
    feature = "stomp-wire",
    feature = "mssql-wire",
    feature = "redis-wire",
    all(feature = "ast", feature = "redb", feature = "blob"),
))]
const SEAM_ITEM_NOT_SERVED: &str =
    "UNAVAILABLE: this seam item is not compiled into the installed implementation";

/// Refusal a seam implementation without the Raft handlers answers with: the trait is built with
/// `raft` by a dependency whose own `raft` feature is off.
#[cfg(feature = "raft")]
const RAFT_NOT_SERVED: &str = "UNAVAILABLE: raft handlers are not compiled into this server build";

/// Boxed, sendable future returned by every [`DispatchApi`] method.
pub type SeamFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The caller/isolation-scoping fields shared by the graph-scoped read handlers'
/// `try_handle` entry points (`query::try_handle`, `rdf::try_handle`), bundled so
/// each stays under the clippy argument-count ceiling once the feature-gated `rls`
/// authority parameter is unified in.
#[cfg(any(
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
pub struct TryHandleContext<'a> {
    pub req_id: u64,
    pub graph_name: &'a str,
    pub read_authority: Option<&'a medulla_server_request_context::carrier::GraphReadAuthority>,
    pub caller: &'a str,
}

/// Phase of a replicated cross-shard transaction participant command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransactionParticipantPhase {
    /// Stage the participant plan.
    Prepare,
    /// Commit the staged plan.
    Commit,
    /// Abort and discard the staged plan.
    Abort,
}

/// Coordinator, participant and optional sealed plan of one replicated participant command.
#[cfg(feature = "raft")]
pub struct ReplicatedParticipantRef<'a> {
    pub coordinator_id: &'a str,
    pub participant_id: u64,
    pub plan: Option<&'a [u8]>,
}

/// Outcome of one bounded repository-enrichment outbox sweep.
#[cfg(feature = "blob")]
#[derive(Debug, Eq, PartialEq)]
pub enum DrainOutcome {
    /// Nothing was pending.
    Idle,
    /// The graph's enrichment budget is parked.
    Parked,
    /// One or more pages were committed and the lease acknowledged.
    Acknowledged {
        /// Number of pages committed by the sweep.
        pages: u32,
    },
    /// The source was refused for good and set aside.
    Refused,
}

/// Per-page authority resolver handed to the enrichment drain.
#[cfg(all(feature = "ast", feature = "redb", feature = "blob"))]
pub type PageAuthorityFn = Box<
    dyn FnMut(
            String,
            String,
            String,
            String,
        ) -> SeamFuture<
            'static,
            Result<
                (
                    VerifiedRequestContext,
                    medulla_result_types::epistemic_operations::RequestContext,
                ),
                String,
            >,
        > + Send,
>;

/// Page submit callback handed to the enrichment drain.
#[cfg(all(feature = "ast", feature = "redb", feature = "blob"))]
pub type PageSubmitFn = Box<
    dyn FnMut(
            VerifiedRequestContext,
            medulla_work_types_orchestration::native_control::SubmitWorkItemsRequest,
        ) -> SeamFuture<'static, Result<(), String>>
        + Send,
>;

/// Budget-park callback handed to the enrichment drain.
#[cfg(all(feature = "ast", feature = "redb", feature = "blob"))]
pub type PageParkFn = Box<
    dyn FnMut(
            medulla_mutation_types::mutation_scope::MutationOutboxLease,
            medulla_work_types_orchestration::native_control::EnrichmentBudgetPark,
        ) -> SeamFuture<'static, Result<(), String>>
        + Send,
>;

/// Method-router re-entry reachable from crates below `medulla-server`.
#[allow(private_interfaces)]
pub trait DispatchApi: Send + Sync {
    /// Dispatch one request through the method router.
    fn dispatch<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        req: Request,
    ) -> SeamFuture<'a, Response>;

    /// Dispatch a request under an already verified request context.
    fn dispatch_verified_request<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        req: Request,
        context: VerifiedRequestContext,
    ) -> SeamFuture<'a, Response>;

    /// Dispatch an engine-owned local query under its fixed read-only service identity.
    #[cfg(any(feature = "federation-search", feature = "nl-query"))]
    fn dispatch_authenticated_local_query<'a>(
        &'a self,
        _state: &'a Arc<RwLock<ServerState>>,
        req: Request,
    ) -> SeamFuture<'a, Response> {
        let id = req.id;
        Box::pin(async move { Response::err(id, SEAM_ITEM_NOT_SERVED.to_string()) })
    }

    /// Dispatch a request on behalf of an authenticated auxiliary broker actor.
    #[cfg(any(
        feature = "amqp-wire",
        feature = "mqtt-wire",
        feature = "stomp-wire",
        feature = "mssql-wire",
        feature = "redis-wire",
    ))]
    fn dispatch_authenticated_broker_actor<'a>(
        &'a self,
        _state: &'a Arc<RwLock<ServerState>>,
        req: Request,
        _actor_ref: &'a str,
    ) -> SeamFuture<'a, Response> {
        let id = req.id;
        Box::pin(async move { Response::err(id, SEAM_ITEM_NOT_SERVED.to_string()) })
    }

    /// Dispatch a request on behalf of an authenticated RESP session actor.
    #[cfg(feature = "redis-wire")]
    fn dispatch_authenticated_resp_actor<'a>(
        &'a self,
        _state: &'a Arc<RwLock<ServerState>>,
        req: Request,
        _actor_ref: &'a str,
    ) -> SeamFuture<'a, Response> {
        let id = req.id;
        Box::pin(async move { Response::err(id, SEAM_ITEM_NOT_SERVED.to_string()) })
    }

    /// Propose a native mutation through the graph's Raft group.
    #[cfg(feature = "raft")]
    #[allow(unused_variables)]
    fn propose_native_mutation<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        request_graph: &'a str,
        request_id: u64,
        verified_context: &'a VerifiedRequestContext,
        identity_bootstrap: bool,
        method: Method,
    ) -> SeamFuture<'a, Response> {
        Box::pin(async move { Response::err(request_id, RAFT_NOT_SERVED.to_string()) })
    }

    /// Apply a committed bounded native command.
    #[cfg(feature = "raft")]
    #[allow(unused_variables)]
    fn apply_replicated_native<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        graph: String,
        request_id: u64,
        committed_at_ms: u64,
        authority: &'a medulla_server_request_identity::raft_authority::RaftMutationContext,
        method: Method,
    ) -> SeamFuture<'a, Response> {
        Box::pin(async move { Response::err(request_id, RAFT_NOT_SERVED.to_string()) })
    }

    /// Apply a committed cross-shard transaction participant command.
    #[cfg(feature = "raft")]
    #[allow(unused_variables)]
    #[allow(clippy::too_many_arguments)] // seam signature mirrors the moved handler parameters
    fn apply_replicated_transaction_participant<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        request_id: u64,
        committed_at_ms: u64,
        authority: &'a medulla_server_request_identity::raft_authority::RaftMutationContext,
        applying_group: medulla_direct_state::direct_state::GroupId,
        phase: TransactionParticipantPhase,
        participant: ReplicatedParticipantRef<'a>,
    ) -> SeamFuture<'a, Result<bool, String>> {
        Box::pin(async { Err(RAFT_NOT_SERVED.to_string()) })
    }

    /// Apply a committed transaction prepare.
    #[cfg(feature = "raft")]
    #[allow(unused_variables)]
    #[allow(clippy::too_many_arguments)] // seam signature mirrors the moved handler parameters
    fn apply_replicated_transaction_prepare<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        request_id: u64,
        committed_at_ms: u64,
        authority: &'a medulla_server_request_identity::raft_authority::RaftMutationContext,
        txn_id: &'a str,
        idempotency_key: Option<&'a str>,
        expected_tenant: Option<&'a str>,
    ) -> SeamFuture<'a, Response> {
        Box::pin(async move { Response::err(request_id, RAFT_NOT_SERVED.to_string()) })
    }

    /// Apply a committed transaction decision.
    #[cfg(feature = "raft")]
    #[allow(unused_variables)]
    fn apply_replicated_transaction_decision<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        committed_at_ms: u64,
        authority: &'a medulla_server_request_identity::raft_authority::RaftMutationContext,
        coordinator_id: &'a str,
        commit: bool,
    ) -> SeamFuture<'a, Result<bool, String>> {
        Box::pin(async { Err(RAFT_NOT_SERVED.to_string()) })
    }

    /// Apply a committed transaction finalize.
    #[cfg(feature = "raft")]
    #[allow(unused_variables)]
    fn apply_replicated_transaction_finalize<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        committed_at_ms: u64,
        authority: &'a medulla_server_request_identity::raft_authority::RaftMutationContext,
        coordinator_id: &'a str,
        commit: bool,
    ) -> SeamFuture<'a, Result<bool, String>> {
        Box::pin(async { Err(RAFT_NOT_SERVED.to_string()) })
    }

    /// Apply a committed job-publication commit.
    #[cfg(all(feature = "raft", feature = "jobs"))]
    #[allow(unused_variables)]
    #[allow(clippy::too_many_arguments)] // seam signature mirrors the moved handler parameters
    fn apply_replicated_job_publication_commit<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        request_id: u64,
        committed_at_ms: u64,
        authority: &'a medulla_server_request_identity::raft_authority::RaftMutationContext,
        applying_group: medulla_direct_state::direct_state::GroupId,
        coordinator_id: &'a str,
        plan: &'a [u8],
    ) -> SeamFuture<'a, Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String>>
    {
        Box::pin(async { Err(RAFT_NOT_SERVED.to_string()) })
    }

    /// Apply a committed job-publication finalize.
    #[cfg(all(feature = "raft", feature = "jobs"))]
    #[allow(unused_variables)]
    fn apply_replicated_job_publication_finalize<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        committed_at_ms: u64,
        authority: &'a medulla_server_request_identity::raft_authority::RaftMutationContext,
        coordinator_id: &'a str,
        receipt: &'a [u8],
    ) -> SeamFuture<'a, Result<ResultPayload, String>> {
        Box::pin(async { Err(RAFT_NOT_SERVED.to_string()) })
    }

    /// Make a cold graph resident before an operation that needs its registry.
    fn ensure_graph_resident<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        graph: &'a str,
    ) -> SeamFuture<'a, ()>;

    /// Create an internal global graph through the authoritative lifecycle path.
    fn ensure_internal_global_graph<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        req_id: u64,
        verified: &'a VerifiedRequestContext,
        graph_name: &'a str,
        idempotency_key: &'a str,
    ) -> SeamFuture<'a, Result<(), String>>;

    /// Create the verified tenant's own graph through the authoritative lifecycle path.
    fn ensure_internal_tenant_graph<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        req_id: u64,
        verified: &'a VerifiedRequestContext,
        graph_name: &'a str,
        idempotency_key: &'a str,
    ) -> SeamFuture<'a, Result<(), String>>;

    /// Read one registered MCP server under the verified caller's authority.
    fn verified_served_registration<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        verified: &'a VerifiedRequestContext,
        server_name: &'a str,
    ) -> SeamFuture<
        'a,
        Result<
            (
                u64,
                medulla_method_contract::contract::Digest256,
                medulla_protocol_contracts::result_contract::cluster::RegisteredServerView,
            ),
            String,
        >,
    >;

    /// Submit one funded repository page through the authenticated boundary.
    #[cfg(all(feature = "ast", feature = "redb", feature = "blob", feature = "raft"))]
    #[allow(unused_variables)]
    fn submit_repository_enrichment_page<'a>(
        &'a self,
        state: &'a Arc<RwLock<ServerState>>,
        verified: VerifiedRequestContext,
        request: medulla_work_types_orchestration::native_control::SubmitWorkItemsRequest,
    ) -> SeamFuture<'a, Result<(), String>> {
        Box::pin(async { Err(RAFT_NOT_SERVED.to_string()) })
    }

    /// Bind an internal park proposal to one held event and the latest durable budget row.
    #[cfg(all(feature = "ast", feature = "redb", feature = "blob", feature = "raft"))]
    #[allow(unused_variables)]
    fn plan_held_underfunded_park<'a>(
        &'a self,
        persistence: &'a dyn crate::api::persistence::PersistenceBackend,
        graph_fname: &'a str,
        lease: &'a medulla_mutation_types::mutation_scope::MutationOutboxLease,
        committed_at_ms: u64,
    ) -> SeamFuture<
        'a,
        Result<
            (
                medulla_compute_assemble::parser::enrichment_snapshot::EligibleSnapshot,
                medulla_work_types_orchestration::native_control::EnrichmentBudgetPark,
            ),
            String,
        >,
    > {
        Box::pin(async { Err(RAFT_NOT_SERVED.to_string()) })
    }

    /// Decode the server-owned snapshot of one pending enrichment outbox intent.
    #[cfg(all(
        feature = "ast",
        feature = "redb",
        feature = "blob",
        feature = "raft",
        feature = "security"
    ))]
    #[allow(unused_variables)]
    fn decode_pending_enrichment_intent(
        &self,
        intent: &medulla_mutation_types::mutation_scope::MutationOutboxIntent,
    ) -> Result<medulla_compute_assemble::parser::enrichment_snapshot::EligibleSnapshot, String>
    {
        Err(RAFT_NOT_SERVED.to_string())
    }

    /// Encode one complete immutable source as the canonical pending enrichment intent.
    #[cfg(all(
        feature = "ast",
        feature = "redb",
        feature = "blob",
        feature = "raft",
        feature = "security"
    ))]
    #[allow(unused_variables)]
    fn enrichment_intent_for_snapshot(
        &self,
        snapshot: medulla_compute_assemble::parser::enrichment_snapshot::EligibleSnapshot,
    ) -> Result<medulla_mutation_types::mutation_scope::MutationOutboxIntent, String> {
        Err(RAFT_NOT_SERVED.to_string())
    }

    /// One bounded durable repository-enrichment outbox sweep.
    #[cfg(all(feature = "ast", feature = "redb", feature = "blob"))]
    fn drain_repository_enrichment_once<'a>(
        &'a self,
        _persistence: &'a dyn crate::api::persistence::PersistenceBackend,
        _graph_fname: &'a str,
        _store: crate::state::ErasedHandle,
        _authority_for_page: PageAuthorityFn,
        _submit: PageSubmitFn,
        _park_source: PageParkFn,
    ) -> SeamFuture<'a, Result<DrainOutcome, String>> {
        Box::pin(async { Err(SEAM_ITEM_NOT_SERVED.to_string()) })
    }
}

const NOT_INSTALLED: &str = "dispatch seam is not installed";

/// The installed [`DispatchApi`], or the internal error naming the missing installation.
pub async fn dispatch_api(
    state: &Arc<RwLock<ServerState>>,
) -> Result<Arc<dyn DispatchApi>, String> {
    state
        .read()
        .await
        .seams
        .dispatch
        .get()
        .cloned()
        .ok_or_else(|| NOT_INSTALLED.to_string())
}

/// Dispatch one request through the installed method router.
pub async fn dispatch(state: &Arc<RwLock<ServerState>>, req: Request) -> Response {
    let id = req.id;
    match dispatch_api(state).await {
        Ok(api) => api.dispatch(state, req).await,
        Err(error) => Response::err(id, error),
    }
}

/// Make a cold graph resident; a missing installation leaves the graph as it is.
pub async fn ensure_graph_resident(state: &Arc<RwLock<ServerState>>, graph: &str) {
    if let Ok(api) = dispatch_api(state).await {
        api.ensure_graph_resident(state, graph).await;
    }
}

/// The graphs of `names`, each opened first when it is not in memory; a name no graph answers to
/// is left out. A graph that exists and is not completely in memory after that refuses the whole
/// call with `PARTIAL_MATERIALIZATION` (MEDULLA-DURABLE-KERNEL-R086.11). None of them leaves memory
/// while the caller keeps the answer.
///
/// Every reader or writer of a graph other than the one its request is dispatched to resolves it
/// through here: after a restart or an eviction the registry alone does not hold it.
pub async fn open_graphs(
    state: &Arc<RwLock<ServerState>>,
    names: Vec<String>,
) -> Result<Vec<(String, Arc<medulla_graph_core::graph::GraphCore>)>, String> {
    load_side_by_side(state, &names).await;
    let current = state.read().await;
    let mut cores = Vec::with_capacity(names.len());
    for name in names {
        if let Some(entry) = current.registry.loaded(&name)? {
            cores.push((name, entry.core.clone()));
        }
    }
    Ok(cores)
}

/// [`open_graphs`] for a read that holds no lane: it also waits, within what its call may wait,
/// for the graphs whose further pages are still read (MEDULLA-DURABLE-KERNEL-R086.18). `tenant` is
/// the verified tenant of the caller, whose places among the waiting calls it takes.
pub async fn open_graphs_to_read(
    state: &Arc<RwLock<ServerState>>,
    tenant: &str,
    names: Vec<String>,
) -> Result<Vec<(String, Arc<medulla_graph_core::graph::GraphCore>)>, String> {
    load_side_by_side(state, &names).await;
    crate::opening_wait::until_loaded(state, tenant, &names).await;
    open_graphs(state, names).await
}

/// [`open_graphs_to_read`] for the graphs of connector packs that a question of `agent` reads
/// beside the graph it names. The rights are asked before any graph is opened: one that a rule
/// denies to `agent` is left out (MEDULLA-FEDERATED-QUERY-R768).
pub async fn open_pack_graphs(
    state: &Arc<RwLock<ServerState>>,
    (agent, tenant): (&str, &str),
    packs: PackGraphs,
) -> Result<Vec<OpenPack>, String> {
    let judged = {
        let current = state.read().await;
        packs.judged(|graph| current.isolation.reads_pack_graph(agent, graph))
    };
    let names = judged.iter().map(|(_, graph)| graph.clone()).collect();
    let open = open_graphs_to_read(state, tenant, names).await?;
    let mut connectors: std::collections::HashMap<String, String> = judged
        .into_iter()
        .map(|(connector, graph)| (graph, connector))
        .collect();
    let packs = open.into_iter().filter_map(|(graph, core)| {
        Some(OpenPack {
            connector: connectors.remove(&graph)?,
            graph,
            core,
        })
    });
    Ok(packs.collect())
}

/// The graph of a connector pack that the reader may read.
pub struct OpenPack {
    /// The connector the pack is of.
    pub connector: String,
    /// The name of the graph.
    pub graph: String,
    /// The graph, before the rules over its rows.
    pub core: Arc<medulla_graph_core::graph::GraphCore>,
}

/// Load the first page of each graph of `names` that is not in memory, as many at a time as the
/// processor ceiling allows.
async fn load_side_by_side(state: &Arc<RwLock<ServerState>>, names: &[String]) {
    use futures_util::StreamExt as _;
    let width = medulla_resource::detect_capacity().reserved_cpus().max(1);
    futures_util::stream::iter(names)
        .for_each_concurrent(width, |name| ensure_graph_resident(state, name))
        .await;
}

/// Create an internal global graph through the authoritative lifecycle path.
pub async fn ensure_internal_global_graph(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    graph_name: &str,
    idempotency_key: &str,
) -> Result<(), String> {
    dispatch_api(state)
        .await?
        .ensure_internal_global_graph(state, req_id, verified, graph_name, idempotency_key)
        .await
}

/// Create the verified tenant's own graph through the authoritative lifecycle path. The graph
/// is a tenant graph that records its owning tenant (MEDULLA-IDENTITY-R765.1), so a member of
/// the tenant reaches it with the tenant role alone (MEDULLA-IDENTITY-R765.3).
pub async fn ensure_internal_tenant_graph(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    graph_name: &str,
    idempotency_key: &str,
) -> Result<(), String> {
    dispatch_api(state)
        .await?
        .ensure_internal_tenant_graph(state, req_id, verified, graph_name, idempotency_key)
        .await
}

/// Read one registered MCP server under the verified caller's authority.
pub async fn verified_served_registration(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    server_name: &str,
) -> Result<
    (
        u64,
        medulla_method_contract::contract::Digest256,
        medulla_protocol_contracts::result_contract::cluster::RegisteredServerView,
    ),
    String,
> {
    dispatch_api(state)
        .await?
        .verified_served_registration(state, verified, server_name)
        .await
}

/// Dispatch a request under an already verified request context.
pub async fn dispatch_verified_request(
    state: &Arc<RwLock<ServerState>>,
    req: Request,
    context: VerifiedRequestContext,
) -> Response {
    let id = req.id;
    match dispatch_api(state).await {
        Ok(api) => api.dispatch_verified_request(state, req, context).await,
        Err(error) => Response::err(id, error),
    }
}

/// Dispatch an engine-owned local query under its fixed read-only service identity.
#[cfg(any(feature = "federation-search", feature = "nl-query"))]
pub async fn dispatch_authenticated_local_query(
    state: &Arc<RwLock<ServerState>>,
    req: Request,
) -> Response {
    let id = req.id;
    match dispatch_api(state).await {
        Ok(api) => api.dispatch_authenticated_local_query(state, req).await,
        Err(error) => Response::err(id, error),
    }
}

/// Dispatch a request on behalf of an authenticated auxiliary broker actor.
#[cfg(any(
    feature = "amqp-wire",
    feature = "mqtt-wire",
    feature = "stomp-wire",
    feature = "mssql-wire",
    feature = "redis-wire",
))]
pub async fn dispatch_authenticated_broker_actor(
    state: &Arc<RwLock<ServerState>>,
    req: Request,
    actor_ref: &str,
) -> Response {
    let id = req.id;
    match dispatch_api(state).await {
        Ok(api) => {
            api.dispatch_authenticated_broker_actor(state, req, actor_ref)
                .await
        }
        Err(error) => Response::err(id, error),
    }
}

/// Dispatch one request for an authenticated RESP session actor.
#[cfg(feature = "redis-wire")]
pub async fn dispatch_authenticated_resp_actor(
    state: &Arc<RwLock<ServerState>>,
    req: Request,
    actor_ref: &str,
) -> Response {
    let id = req.id;
    match dispatch_api(state).await {
        Ok(api) => {
            api.dispatch_authenticated_resp_actor(state, req, actor_ref)
                .await
        }
        Err(error) => Response::err(id, error),
    }
}

/// Propose a native mutation through the graph's Raft group.
#[cfg(feature = "raft")]
pub async fn propose_native_mutation(
    state: &Arc<RwLock<ServerState>>,
    request_graph: &str,
    request_id: u64,
    verified_context: &VerifiedRequestContext,
    identity_bootstrap: bool,
    method: Method,
) -> Response {
    match dispatch_api(state).await {
        Ok(api) => {
            api.propose_native_mutation(
                state,
                request_graph,
                request_id,
                verified_context,
                identity_bootstrap,
                method,
            )
            .await
        }
        Err(error) => Response::err(request_id, error),
    }
}

/// Apply a committed bounded native command.
#[cfg(feature = "raft")]
pub async fn apply_replicated_native(
    state: &Arc<RwLock<ServerState>>,
    graph: String,
    request_id: u64,
    committed_at_ms: u64,
    authority: &medulla_server_request_identity::raft_authority::RaftMutationContext,
    method: Method,
) -> Response {
    match dispatch_api(state).await {
        Ok(api) => {
            api.apply_replicated_native(
                state,
                graph,
                request_id,
                committed_at_ms,
                authority,
                method,
            )
            .await
        }
        Err(error) => Response::err(request_id, error),
    }
}

/// Apply a committed cross-shard transaction participant command.
#[cfg(feature = "raft")]
pub async fn apply_replicated_transaction_participant(
    state: &Arc<RwLock<ServerState>>,
    request_id: u64,
    committed_at_ms: u64,
    authority: &medulla_server_request_identity::raft_authority::RaftMutationContext,
    applying_group: medulla_direct_state::direct_state::GroupId,
    phase: TransactionParticipantPhase,
    participant: ReplicatedParticipantRef<'_>,
) -> Result<bool, String> {
    dispatch_api(state)
        .await?
        .apply_replicated_transaction_participant(
            state,
            request_id,
            committed_at_ms,
            authority,
            applying_group,
            phase,
            participant,
        )
        .await
}

/// Apply a committed transaction prepare.
#[cfg(feature = "raft")]
pub async fn apply_replicated_transaction_prepare(
    state: &Arc<RwLock<ServerState>>,
    request_id: u64,
    committed_at_ms: u64,
    authority: &medulla_server_request_identity::raft_authority::RaftMutationContext,
    txn_id: &str,
    idempotency_key: Option<&str>,
    expected_tenant: Option<&str>,
) -> Response {
    match dispatch_api(state).await {
        Ok(api) => {
            api.apply_replicated_transaction_prepare(
                state,
                request_id,
                committed_at_ms,
                authority,
                txn_id,
                idempotency_key,
                expected_tenant,
            )
            .await
        }
        Err(error) => Response::err(request_id, error),
    }
}

/// Apply a committed transaction decision.
#[cfg(feature = "raft")]
pub async fn apply_replicated_transaction_decision(
    state: &Arc<RwLock<ServerState>>,
    committed_at_ms: u64,
    authority: &medulla_server_request_identity::raft_authority::RaftMutationContext,
    coordinator_id: &str,
    commit: bool,
) -> Result<bool, String> {
    dispatch_api(state)
        .await?
        .apply_replicated_transaction_decision(
            state,
            committed_at_ms,
            authority,
            coordinator_id,
            commit,
        )
        .await
}

/// Apply a committed transaction finalize.
#[cfg(feature = "raft")]
pub async fn apply_replicated_transaction_finalize(
    state: &Arc<RwLock<ServerState>>,
    committed_at_ms: u64,
    authority: &medulla_server_request_identity::raft_authority::RaftMutationContext,
    coordinator_id: &str,
    commit: bool,
) -> Result<bool, String> {
    dispatch_api(state)
        .await?
        .apply_replicated_transaction_finalize(
            state,
            committed_at_ms,
            authority,
            coordinator_id,
            commit,
        )
        .await
}

/// Apply a committed job-publication commit.
#[cfg(all(feature = "raft", feature = "jobs"))]
pub async fn apply_replicated_job_publication_commit(
    state: &Arc<RwLock<ServerState>>,
    request_id: u64,
    committed_at_ms: u64,
    authority: &medulla_server_request_identity::raft_authority::RaftMutationContext,
    applying_group: medulla_direct_state::direct_state::GroupId,
    coordinator_id: &str,
    plan: &[u8],
) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String> {
    dispatch_api(state)
        .await?
        .apply_replicated_job_publication_commit(
            state,
            request_id,
            committed_at_ms,
            authority,
            applying_group,
            coordinator_id,
            plan,
        )
        .await
}

/// Apply a committed job-publication finalize.
#[cfg(all(feature = "raft", feature = "jobs"))]
pub async fn apply_replicated_job_publication_finalize(
    state: &Arc<RwLock<ServerState>>,
    committed_at_ms: u64,
    authority: &medulla_server_request_identity::raft_authority::RaftMutationContext,
    coordinator_id: &str,
    receipt: &[u8],
) -> Result<ResultPayload, String> {
    dispatch_api(state)
        .await?
        .apply_replicated_job_publication_finalize(
            state,
            committed_at_ms,
            authority,
            coordinator_id,
            receipt,
        )
        .await
}

/// Submit one funded repository page through the authenticated boundary.
#[cfg(all(feature = "ast", feature = "redb", feature = "blob", feature = "raft"))]
pub async fn submit_repository_enrichment_page(
    state: &Arc<RwLock<ServerState>>,
    verified: VerifiedRequestContext,
    request: medulla_work_types_orchestration::native_control::SubmitWorkItemsRequest,
) -> Result<(), String> {
    dispatch_api(state)
        .await?
        .submit_repository_enrichment_page(state, verified, request)
        .await
}

/// Bind an internal park proposal to one held event and the latest durable budget row.
#[cfg(all(feature = "ast", feature = "redb", feature = "blob", feature = "raft"))]
pub async fn plan_held_underfunded_park(
    state: &Arc<RwLock<ServerState>>,
    persistence: &dyn crate::api::persistence::PersistenceBackend,
    graph_fname: &str,
    lease: &medulla_mutation_types::mutation_scope::MutationOutboxLease,
    committed_at_ms: u64,
) -> Result<
    (
        medulla_compute_assemble::parser::enrichment_snapshot::EligibleSnapshot,
        medulla_work_types_orchestration::native_control::EnrichmentBudgetPark,
    ),
    String,
> {
    dispatch_api(state)
        .await?
        .plan_held_underfunded_park(persistence, graph_fname, lease, committed_at_ms)
        .await
}

/// Decode the server-owned snapshot of one pending enrichment outbox intent.
#[cfg(all(
    feature = "ast",
    feature = "redb",
    feature = "blob",
    feature = "raft",
    feature = "security"
))]
pub async fn decode_pending_enrichment_intent(
    state: &Arc<RwLock<ServerState>>,
    intent: &medulla_mutation_types::mutation_scope::MutationOutboxIntent,
) -> Result<medulla_compute_assemble::parser::enrichment_snapshot::EligibleSnapshot, String> {
    dispatch_api(state)
        .await?
        .decode_pending_enrichment_intent(intent)
}

/// Encode one complete immutable source as the canonical pending enrichment intent.
#[cfg(all(
    feature = "ast",
    feature = "redb",
    feature = "blob",
    feature = "raft",
    feature = "security"
))]
pub async fn enrichment_intent_for_snapshot(
    state: &Arc<RwLock<ServerState>>,
    snapshot: medulla_compute_assemble::parser::enrichment_snapshot::EligibleSnapshot,
) -> Result<medulla_mutation_types::mutation_scope::MutationOutboxIntent, String> {
    dispatch_api(state)
        .await?
        .enrichment_intent_for_snapshot(snapshot)
}

/// One bounded durable repository-enrichment outbox sweep.
#[cfg(all(feature = "ast", feature = "redb", feature = "blob"))]
pub async fn drain_repository_enrichment_once(
    state: &Arc<RwLock<ServerState>>,
    persistence: &dyn crate::api::persistence::PersistenceBackend,
    graph_fname: &str,
    store: crate::state::ErasedHandle,
    authority_for_page: PageAuthorityFn,
    submit: PageSubmitFn,
    park_source: PageParkFn,
) -> Result<DrainOutcome, String> {
    dispatch_api(state)
        .await?
        .drain_repository_enrichment_once(
            persistence,
            graph_fname,
            store,
            authority_for_page,
            submit,
            park_source,
        )
        .await
}
