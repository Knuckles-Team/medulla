use crate::dispatch::*;
use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_server_api::handlers::{
    DispatchCtx, DispatchHeader, HandlerFuture, HandlerRegistry, MethodHandler,
};
use medulla_server_consensus::{
    dispatch::consensus::handle_fleet_catalog, dispatch::consensus::handle_list_registered_servers,
    dispatch::consensus::handle_register_server,
    dispatch::consensus::replicated_identity_bootstrap_authorized,
    dispatch::consensus::ServerRegistration,
};
use medulla_server_graph::dispatch::change_envelope::multi_graph_batch_update;
use medulla_server_graph::dispatch::graph_pipeline::dispatch_graph_op;
#[cfg(feature = "knowledge-batch")]
use medulla_server_graph::dispatch::graph_pipeline::dispatch_knowledge_stream;
#[cfg(feature = "modality-serving")]
use medulla_server_graph::dispatch::graph_pipeline::dispatch_served_modality;
use medulla_server_graph_request_boundary::dispatch::policy_door::Judged;
#[cfg(feature = "sparql-http")]
use medulla_server_graph_served_methods::dispatch::sparql_update::{
    coordinated_rdf_graph_write, coordinated_sparql_http_update,
};
use medulla_server_graph_served_methods::{
    dispatch::policy_evolution::handle_policy_evolution,
    dispatch::policy_evolution::PolicyEvolutionTarget,
};
use medulla_server_router_arms::dispatch::router::*;
use medulla_server_router_arms_request_boundary::dispatch::request_boundary::{
    dispatch_boxed, DispatchAuthority,
};
#[cfg(feature = "security")]
use medulla_server_router_arms_request_boundary::dispatch::router::share;
#[cfg(all(feature = "ann-redb", feature = "query"))]
use medulla_server_router_arms_request_boundary::dispatch::router::{
    bookmark_binding, graph_source,
};
use medulla_server_router_arms_request_boundary::dispatch::router::{
    git_export_pack, import_git_history, memory_change, read_tree, revert_changeset,
    set_path_grant, submit_changeset,
};
use medulla_types_contract::engine_hold_machine::EngineWork;
use std::sync::OnceLock;

mod control_plane;
mod data_plane;
#[cfg(feature = "security")]
mod data_product;
mod decision_plane;
mod graph_lifecycle;
mod identity_access;
mod pack_release_request;

use control_plane::{
    dispatch_agent_library_methods, dispatch_cluster_admin_methods,
    dispatch_compute_and_media_methods, dispatch_graph_translated_op_families,
};
#[cfg(feature = "query")]
use data_plane::dispatch_sql_source_methods;
#[cfg(feature = "security")]
use data_product::dispatch_data_product_methods;
use decision_plane::dispatch_decision_plane_methods;

use data_plane::{
    dispatch_change_envelope_methods, dispatch_governed_stream_write_methods,
    dispatch_method_scoped_graph_methods, dispatch_store_methods, dispatch_streaming_methods,
    dispatch_transaction_methods,
};
use graph_lifecycle::dispatch_graph_lifecycle_methods;
use identity_access::dispatch_identity_and_access_methods;
use medulla_server_router_arms::dispatch::router::channels::dispatch_channel_methods;
use medulla_server_router_arms::dispatch::router::incident::dispatch_incident_methods;
use medulla_server_router_arms::dispatch::router::quality::dispatch_quality_methods;
use medulla_server_router_arms::dispatch::router::service_control::dispatch_service_control_methods;
use medulla_server_router_arms_request_boundary::dispatch::router::resource_cost::dispatch_resource_cost_methods;
use medulla_server_router_arms_request_boundary::dispatch::router::sdlc::dispatch_sdlc_methods;
use medulla_server_router_arms_request_boundary::dispatch::router::source_ingest::dispatch_source_ingest_methods;
use medulla_server_router_arms_request_boundary::dispatch::router::telemetry::dispatch_telemetry_methods;

/// The one guarded arm: a SPARQL-over-HTTP UPDATE arrives as an
/// `ApplyMutation` whose event type is the SPARQL-HTTP update marker. Any
/// other `ApplyMutation` falls through to the ordinary per-graph chain,
/// exactly as the guard's own fallthrough did.
#[cfg(feature = "sparql-http")]
async fn dispatch_sparql_http_update(
    ctx: DispatchCtx<'_>,
    method: Method,
) -> ControlFlow<Response, Method> {
    let DispatchCtx {
        state,
        req,
        verified_context,
        ..
    } = ctx;
    ControlFlow::Break(match method {
        Method::ApplyMutation {
            event_type,
            query,
            idempotency_key,
        } if event_type == medulla_server_api::api::dispatch_support::SPARQL_HTTP_UPDATE_EVENT => {
            coordinated_sparql_http_update(
                state,
                req.id,
                req.agent_id.as_deref(),
                verified_context,
                &req.graph,
                query,
                idempotency_key.as_deref(),
            )
            .await
        }
        // MEDULLA-FEDERATED-QUERY-R740.3: one RDF body written to one graph arrives as an
        // `ApplyMutation` whose event type is the RDF graph write marker; it parses with the
        // function the graph-store route uses and commits through the same coordinator.
        Method::ApplyMutation {
            event_type,
            query,
            idempotency_key,
        } if event_type == medulla_server_api::api::dispatch_support::RDF_GRAPH_WRITE_EVENT => {
            coordinated_rdf_graph_write(
                state,
                req.id,
                req.agent_id.as_deref(),
                verified_context,
                &req.graph,
                query,
                idempotency_key.as_deref(),
            )
            .await
        }
        // MEDULLA-FEDERATED-QUERY-R747.3: one chunk of a staged bulk RDF write, parsed when
        // it arrives.
        Method::RdfStageChunk {
            stage_id,
            seq,
            media_type,
            body,
        } => {
            medulla_server_graph_served_methods::dispatch::rdf_stage::handle_rdf_stage_chunk(
                state,
                req.id,
                verified_context,
                &req.graph,
                medulla_server_graph_served_methods::dispatch::rdf_stage::StageChunkCall {
                    stage_id,
                    seq,
                    media_type,
                    body,
                },
            )
            .await
        }
        // The commit of a staged bulk RDF write: verified, checked, then persisted as one
        // staged graph commit.
        Method::RdfStageCommit {
            stage_id,
            graph,
            mode,
            chunk_count,
            sha256,
        } => {
            medulla_server_graph_served_methods::dispatch::rdf_stage::handle_rdf_stage_commit(
                state,
                req.id,
                verified_context,
                medulla_server_graph_served_methods::dispatch::rdf_stage::StageCommitCall {
                    stage_id,
                    graph,
                    mode,
                    chunk_count,
                    sha256,
                },
            )
            .await
        }
        other => return ControlFlow::Continue(other),
    })
}

/// The method handlers in dispatch order: the control plane (service control,
/// source ingestion, cost telemetry, graph lifecycle, cluster administration,
/// channels, identity/access, compute/media), then the data plane (transactions,
/// the non-graph stores, the subscription plane, the governed stream writes,
/// change-envelope replication, the method-scoped graph targets and the guarded
/// SPARQL-over-HTTP update). A method none of them claims is handed back for the
/// ordinary per-graph chain.
pub(in crate::dispatch) fn method_handler_registry() -> &'static HandlerRegistry {
    static REGISTRY: OnceLock<HandlerRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut registry = HandlerRegistry::new();
        registry.register(PlaneHandler::new("service_control", |ctx, method| {
            Box::pin(dispatch_service_control_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("source_ingest", |ctx, method| {
            Box::pin(dispatch_source_ingest_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("telemetry", |ctx, method| {
            Box::pin(dispatch_telemetry_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("incident", |ctx, method| {
            Box::pin(dispatch_incident_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("quality", |ctx, method| {
            Box::pin(dispatch_quality_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("sdlc", |ctx, method| {
            Box::pin(dispatch_sdlc_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("resource_cost", |ctx, method| {
            Box::pin(dispatch_resource_cost_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("graph_lifecycle", |ctx, method| {
            Box::pin(dispatch_graph_lifecycle_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("agent_library", |ctx, method| {
            Box::pin(dispatch_agent_library_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("decision_plane", |ctx, method| {
            Box::pin(dispatch_decision_plane_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("cluster_admin", |ctx, method| {
            Box::pin(dispatch_cluster_admin_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("graph_translated", |ctx, method| {
            Box::pin(dispatch_graph_translated_op_families(ctx, method))
        }));
        registry.register(PlaneHandler::new("channels", |ctx, method| {
            Box::pin(dispatch_channel_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("identity_access", |ctx, method| {
            Box::pin(dispatch_identity_and_access_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("compute_media", |ctx, method| {
            Box::pin(dispatch_compute_and_media_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("transactions", |ctx, method| {
            Box::pin(dispatch_transaction_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("stores", |ctx, method| {
            Box::pin(dispatch_store_methods(ctx, method))
        }));
        #[cfg(feature = "query")]
        registry.register(PlaneHandler::new("sql_source", |ctx, method| {
            Box::pin(dispatch_sql_source_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("streaming", |ctx, method| {
            Box::pin(dispatch_streaming_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("governed_stream_write", |ctx, method| {
            Box::pin(dispatch_governed_stream_write_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("change_envelope", |ctx, method| {
            Box::pin(dispatch_change_envelope_methods(ctx, method))
        }));
        registry.register(PlaneHandler::new("method_scoped_graph", |ctx, method| {
            Box::pin(dispatch_method_scoped_graph_methods(ctx, method))
        }));
        #[cfg(feature = "sparql-http")]
        registry.register(PlaneHandler::new("sparql_http_update", |ctx, method| {
            Box::pin(dispatch_sparql_http_update(ctx, method))
        }));
        registry
    })
}

/// The signature of one plane dispatcher.
type PlaneFn = for<'a> fn(DispatchCtx<'a>, Method) -> HandlerFuture<'a>;

/// A plane dispatcher function registered as a [`MethodHandler`].
struct PlaneHandler {
    name: &'static str,
    run: PlaneFn,
}

impl PlaneHandler {
    fn new(name: &'static str, run: PlaneFn) -> Self {
        Self { name, run }
    }
}

impl MethodHandler for PlaneHandler {
    fn name(&self) -> &'static str {
        self.name
    }

    fn try_handle<'a>(&'a self, ctx: DispatchCtx<'a>, method: Method) -> HandlerFuture<'a> {
        (self.run)(ctx, method)
    }
}

/// Route one authenticated request to its handler.
///
/// The single 59-arm `match req.method` this replaced is now the ordered
/// handler registry, one handler per DOMAIN over disjoint `Method` variants; each hands a method it does not own back as
/// `ControlFlow::Continue`. A method no group claims falls through to the
/// ordinary per-graph chain, which is exactly what the old `_` arm did.
///
/// Returns a boxed `Send` future instead of being an `async fn`: the router
/// tree contains handlers that re-enter `dispatch()`, so an opaque return type
/// here makes the `Send` auto-trait check cyclic with
/// `dispatch_admitted_request` (E0391), and an unboxed one deepens `dispatch()`'s
/// layout past the query depth limit with every newly served RPC.
pub fn dispatch_request_method<'a>(
    state: &'a Arc<RwLock<ServerState>>,
    req: Judged<'a>,
    authority: DispatchAuthority,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Response> + Send + 'a>> {
    Box::pin(dispatch_request_method_inner(state, req, authority))
}

/// MEDULLA-FEDERATED-QUERY-R731: an `analytical` `UnifiedQuery` or `Sparql` is not run by its
/// read handler; it is submitted as a durable `JobKind::AnalyticalQuery` through the
/// existing analytics-job submit path, with the graph of the request and the tenant and actor
/// of the verified context (never a client value). The served call answers the freshly
/// durable `Submitted` job record, read later with `AnalyticsJob` `Status`. Every other
/// method, and an `interactive` query, is returned unchanged.
#[allow(unused_variables)]
fn analytical_query_job(
    method: Method,
    graph: &str,
    verified_context: &VerifiedRequestContext,
) -> Method {
    #[cfg(all(feature = "jobs", feature = "query"))]
    {
        use medulla_query_types::wire::LatencyClass;
        use medulla_work_types::jobs::{AnalyticalQuery, JobKind, JobOp};
        let query = match &method {
            Method::UnifiedQuery {
                plan,
                code_map: None,
                spec_report: None,
                latency_class: LatencyClass::Analytical,
                ..
            } => match rmp_serde::to_vec_named(plan) {
                Ok(plan_msgpack) => Some(AnalyticalQuery::Unified { plan_msgpack }),
                Err(_) => None,
            },
            #[cfg(feature = "sparql")]
            Method::Sparql {
                query,
                base_iri,
                type_convention,
                latency_class: LatencyClass::Analytical,
                ..
            } => Some(AnalyticalQuery::Sparql {
                query: query.clone(),
                base_iri: base_iri.clone(),
                type_convention: type_convention.clone(),
            }),
            _ => None,
        };
        if let Some(query) = query {
            return Method::AnalyticsJob {
                op: JobOp::Submit(medulla_work_types::jobs::SubmitJobSpec {
                    graph: graph.to_string(),
                    tenant: verified_context.tenant().to_string(),
                    actor: verified_context.agent_id().to_string(),
                    purpose: "analytical_query".to_string(),
                    priority: 0,
                    deadline_unix_ms: None,
                    quota_cpu_ms: None,
                    memory_bytes: None,
                    io_bytes: None,
                    output_bytes: None,
                    worker_pool: String::new(),
                    worker_region: String::new(),
                    required_capabilities: Vec::new(),
                    max_attempts: 1,
                    backoff_ms: 0,
                    kind: JobKind::AnalyticalQuery {
                        query,
                        tenant_scope: String::new(),
                        agent: String::new(),
                    },
                }),
            };
        }
    }
    method
}

/// The answer to a write that `refusal` stopped because its caller lost a right while it waited
/// (MEDULLA-IDENTITY-R760.29). When the caller no longer writes `graph`, sending the request again
/// can not help, so it is told that instead.
async fn lost_right(
    state: &RwLock<ServerState>,
    caller: Option<&str>,
    graph: Option<&str>,
    refusal: String,
) -> String {
    use medulla_server_api::request_scope::JUDGED_ANEW;
    let Some(graph) = graph.filter(|_| refusal.contains(JUDGED_ANEW)) else {
        return refusal;
    };
    let write = medulla_isolation::isolation::AccessLevel::Write;
    let state = state.read().await;
    let denied = medulla_server_auth::access::graph_denial(&state, caller, graph, write);
    match (denied, refusal.split_once(": ")) {
        (Some(denied), Some((_, reason))) => {
            format!("{denied}: {}", reason.replace(JUDGED_ANEW, ""))
        }
        _ => refusal,
    }
}

async fn dispatch_request_method_inner(
    state: &Arc<RwLock<ServerState>>,
    req: Judged<'_>,
    authority: DispatchAuthority,
) -> Response {
    let verified_context = req.caller();
    let (req, ask_again) = req.into_parts();
    let method = analytical_query_job(req.method, &req.graph, verified_context);
    // MEDULLA-DURABLE-KERNEL-R862.20: an engine on a restored store hands out nothing before its
    // release. A replicated command was admitted before it was proposed.
    if method.hands_out_work() && !authority.state_machine_authorized() {
        let hold = state.read().await.hold.clone();
        if let Err(refusal) = hold.refuse(EngineWork::HandOut) {
            return Response::err(req.id, refusal);
        }
    }
    // MEDULLA-UNIFIED-DATA-PLANE-R795.1: an `IcvConfigure` that names another graph is
    // dispatched against that graph, so its write access is checked for the target and
    // the configure equality rule holds by construction.
    let mut retargeted: Option<String> = None;
    if let Method::IcvConfigure {
        graph: Some(target),
        ..
    } = &method
    {
        if *target != req.graph {
            let admin = verified_context.allows_method("graph:admin", true);
            let exists = if admin {
                medulla_server_api::api::reentry::ensure_graph_resident(state, target).await;
                state.read().await.registry.exists(target)
            } else {
                false
            };
            if let Some(refusal) =
                medulla_server_mutation::mutation::icv_target_refusal(admin, exists)
            {
                return Response::err(req.id, refusal);
            }
            retargeted = Some(target.clone());
        }
    }
    // Every counted write names its verified principal to the durable commit it makes
    // (MEDULLA-IDENTITY-R700.7), whichever plane handles it: graph, change-envelope and
    // cross-modal commits all read the scope where they commit.
    let counts_as_write = medulla_server_auth::access::requires_write(&method);
    let writes_the_graph = counts_as_write
        && matches!(
            medulla_server_api_knob_config::batch_compile::canonical::domain_for(
                &method,
                medulla_mutation_types::mutation_scope::MutationSurface::Graph
            ),
            DurabilityDomain::GraphRows
                | DurabilityDomain::GraphSnapshot
                | DurabilityDomain::RdfDataset
                | DurabilityDomain::CrossModal
        );
    let req = DispatchHeader {
        id: req.id,
        graph: retargeted.unwrap_or(req.graph),
        agent_id: req.agent_id,
    };
    let dispatch = medulla_server_api::request_scope::hop(|| async {
        let ctx = DispatchCtx {
            state,
            req: &req,
            verified_context,
            state_machine_authorized: authority.state_machine_authorized(),
            identity_bootstrap: authority.identity_bootstrap(),
        };
        // MEDULLA-FEDERATED-QUERY-R752.1: an N-Quads or TriG body that names other graphs commits as
        // one atomic write across those graphs, through the SPARQL update coordinator.
        #[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
        if let Method::AddTriples {
            turtle,
            ntriples,
            nquads,
            trig,
            replace_named,
        } = &method
        {
            use medulla_server_graph_served_methods::dispatch::sparql_update::coordinated_dataset_add_triples;
            let several = medulla_server_api::request_scope::hop(|| {
                coordinated_dataset_add_triples(
                    state,
                    req.id,
                    verified_context,
                    &req.graph,
                    [
                        turtle.as_str(),
                        ntriples.as_str(),
                        nquads.as_str(),
                        trig.as_str(),
                    ],
                    *replace_named,
                )
            });
            if let Some(response) = several.await {
                return response;
            }
        }
        let method = match method_handler_registry().dispatch(ctx, method).await {
            ControlFlow::Break(response) => return response,
            ControlFlow::Continue(method) => method,
        };
        // MEDULLA-DURABLE-KERNEL-R086.12: a read, and an administrative call on one graph, wait
        // here; a write has waited at the request boundary.
        #[cfg(feature = "redb")]
        if !authority.state_machine_authorized() {
            medulla_server_graph::dispatch::graph_pipeline::wait_for_own_graph(
                state,
                &req.graph,
                req.agent_id.as_deref(),
                verified_context.tenant(),
                &method,
            )
            .await;
        }
        dispatch_boxed(dispatch_graph_op(
            state,
            &req.graph,
            req.id,
            req.agent_id.as_deref(),
            verified_context,
            method,
        ))
        .await
    });
    // MEDULLA-IDENTITY-R760.29: the store asks these again when the write is its turn. A
    // replicated apply was admitted where it was proposed.
    let rights = if counts_as_write && !authority.state_machine_authorized() {
        medulla_server_api::request_scope::admitted_rights(
            state,
            verified_context.agent_id(),
            Some(verified_context),
        )
        .await
    } else {
        None
    };
    let (response, unreadable) = medulla_server_api::request_scope::watched_on(rights, async {
        let response = if counts_as_write {
            medulla_server_api::request_scope::with_writer(
                verified_context.principal().to_string(),
                dispatch,
            )
            .await
        } else {
            dispatch.await
        };
        // MEDULLA-DURABLE-KERNEL-R086.13: a commit refused for an unreadable row answers with
        // that refusal, also when a handler wrapped it.
        let refused = medulla_server_api::request_scope::refused_for_rows().map(str::to_string);
        let refused = match medulla_server_api::request_scope::refused_for_rights() {
            Some(refusal) if refused.is_none() && response.error.is_some() => {
                let caller = Some(verified_context.agent_id());
                let graph = writes_the_graph.then_some(req.graph.as_str());
                Some(lost_right(state, caller, graph, refusal).await)
            }
            _ => refused,
        };
        match refused {
            Some(refusal) if response.error.is_some() => Response::err(req.id, refusal),
            _ => response,
        }
    })
    .await;
    if unreadable {
        return Response::err(
            req.id,
            medulla_server_api::request_scope::VECTORS_UNREADABLE,
        );
    }
    match ask_again {
        Some(ask_again) => ask_again.settle(state, verified_context, response).await,
        None => response,
    }
}
