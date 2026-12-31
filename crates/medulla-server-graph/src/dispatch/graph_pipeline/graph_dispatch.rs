use super::*;
#[cfg(feature = "redb")]
use medulla_persistence_auxiliary_stores::cold_offload::ColdTrackerStateExt;
use medulla_server_auth::access::graph_op_access_level;
#[cfg(feature = "streaming")]
use medulla_server_cdc::cdc::CdcStateExt;
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;
struct GraphDispatchCapture<'a> {
    state: &'a Arc<RwLock<ServerState>>,
    graph_name: &'a str,
    req_id: u64,
    caller: Option<&'a str>,
    verified_context: &'a VerifiedRequestContext,
    state_machine_authorized: bool,
    access: AccessLevel,
    read_authority: Option<GraphReadAuthority>,
    verified_actor: String,
    tenant_scope: String,
    gateway_authz_ctx: Option<medulla_server_mutation::mutation::GatewayAuthzCtx>,
    core: Arc<medulla_graph_core::graph::GraphCore>,
    /// Whether the verified caller is registered as a `System` identity.
    system_caller: bool,
    materialization_manifest:
        Option<Arc<std::sync::RwLock<medulla_core::registry::MaterializationManifest>>>,
    persistence: Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    #[cfg(feature = "streaming")]
    cdc: Option<Arc<medulla_server_cdc::cdc::CdcHub>>,
    routed_write_coalescer:
        Arc<medulla_server_api_knob_config::routed_write_coalescer::RoutedWriteCoalescerRegistry>,
    #[cfg(feature = "raft")]
    placement_authority: medulla_server_api::state::PlacementAuthorityKind,
    #[cfg(feature = "raft")]
    multi_raft: Option<Arc<medulla_raft::raft::multi::MultiRaft>>,
    #[cfg(feature = "raft")]
    graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
    #[cfg(feature = "redb")]
    graph_incarnation_id: String,
    #[cfg(feature = "redb")]
    cold_tracker:
        Option<Arc<medulla_persistence_auxiliary_stores::cold_offload::ColdTenantTracker>>,
    #[cfg(feature = "security")]
    rls: std::sync::Arc<medulla_isolation::isolation::IsolationLayer>,
    #[cfg(all(feature = "mining", feature = "query", feature = "tsdb"))]
    tsdb_store: Option<Arc<medulla_tsdb::store::SeriesStore>>,
}

async fn capture_graph_dispatch<'a>(
    state: &'a Arc<RwLock<ServerState>>,
    ctx: GraphOpContext<'a>,
    method: &Method,
) -> Result<GraphDispatchCapture<'a>, Box<Response>> {
    let GraphOpContext {
        graph_name,
        req_id,
        caller,
        verified_context,
    } = ctx;
    #[cfg(feature = "cypher")]
    if let Err(error) =
        medulla_h_query_read_explain_handlers::query::base::validate_cypher_mode(method)
    {
        return Err(Box::new(Response::err(req_id, error)));
    }
    #[cfg(feature = "redb")]
    let mut s = timed_read(state).await;
    #[cfg(not(feature = "redb"))]
    let s = timed_read(state).await;

    let access = graph_op_access_level(method);
    #[cfg(feature = "raft")]
    let state_machine_authorized = medulla_kernel::kernel::dispatch_support::is_replicated_apply();
    #[cfg(not(feature = "raft"))]
    let state_machine_authorized = false;
    #[cfg(feature = "redb")]
    if !s.registry.is_resident(graph_name)
        && caller_passes(
            &s,
            &GraphOpAccess {
                req_id,
                caller,
                graph_name,
                method,
                access,
            },
            state_machine_authorized,
        )
    {
        drop(s);
        lazy_open_graph(state, graph_name).await;
        s = timed_read(state).await;
    }
    let gate = gate_graph_op_under_lock(
        &s,
        GraphOpContext {
            graph_name,
            req_id,
            caller,
            verified_context,
        },
        method,
        access,
        state_machine_authorized,
    )
    .map_err(|response| *response)?;
    let GraphOpGate {
        entry,
        read_authority,
        tenant_scope,
        verified_actor,
        gateway_authz_ctx,
    } = gate;
    read_authority.attach_source(&entry.core);
    let capture = GraphDispatchCapture {
        state,
        graph_name,
        req_id,
        caller,
        verified_context,
        state_machine_authorized,
        access,
        read_authority: Some(read_authority),
        verified_actor,
        tenant_scope,
        gateway_authz_ctx,
        core: entry.core.clone(),
        system_caller: s.isolation.is_system(verified_context.agent_id()),
        #[cfg(feature = "redb")]
        graph_incarnation_id: entry.incarnation_id.clone(),
        materialization_manifest: s.registry.materialization_handle(graph_name),
        persistence: s.persistence.clone(),
        #[cfg(feature = "streaming")]
        cdc: s.cdc_hub().cloned(),
        routed_write_coalescer: s.routed_write_coalescer.clone(),
        #[cfg(feature = "raft")]
        placement_authority: s.placement_authority(),
        #[cfg(feature = "raft")]
        multi_raft: resolve_multi_raft(&s, &s.placement_authority()),
        #[cfg(feature = "raft")]
        graph_type: entry.graph_type,
        #[cfg(feature = "redb")]
        cold_tracker: s.cold_tracker(),
        #[cfg(feature = "security")]
        rls: std::sync::Arc::new(s.isolation.clone()),
        #[cfg(all(feature = "mining", feature = "query", feature = "tsdb"))]
        tsdb_store: s.tsdb_store.clone(),
    };
    drop(s);
    Ok(capture)
}

/// MEDULLA-IDENTITY-R705: a `ClientSession` node write must name the verified caller, or a
/// principal of the tenant when a `System` identity records it.
fn refuse_client_session(capture: &GraphDispatchCapture<'_>, method: &Method) -> Option<Response> {
    medulla_server_api_knob_config::client_session::admit_node_write(
        method,
        capture.verified_context,
        capture.system_caller,
    )
    .err()
    .map(|code| Response::err(capture.req_id, code.as_str()))
}

/// One WorkItem of the caller's tenant as the engine itself needs it for a decision, with its
/// content whoever submitted it. The same gate and leader barrier as the served read; the
/// answer never leaves the engine.
#[cfg(feature = "redb")]
pub async fn work_item_for_engine(
    state: &Arc<RwLock<ServerState>>,
    ctx: GraphOpContext<'_>,
    tenant: &str,
    work_item_id: &str,
) -> Option<medulla_work_types_orchestration::work_item_read::WorkItemView> {
    let method = Method::GetWorkItem {
        tenant: tenant.to_string(),
        work_item_id: work_item_id.to_string(),
        include_submitter: false,
        include_lease_expiry: false,
    };
    let read = medulla_h_jobs::work_item_read::WorkItemRead::Get {
        tenant: tenant.to_string(),
        work_item_id: work_item_id.to_string(),
        extras: Default::default(),
    };
    read_for_engine(state, ctx, &method, read).await
}

/// One control lease of the caller's tenant, read like [`work_item_for_engine`].
#[cfg(feature = "redb")]
pub async fn control_lease_for_engine(
    state: &Arc<RwLock<ServerState>>,
    ctx: GraphOpContext<'_>,
    tenant: &str,
    lease_id: &str,
) -> Option<medulla_work_types_orchestration::control_lease::ControlLeaseView> {
    let method = Method::GetControlLease {
        tenant: tenant.to_string(),
        lease_id: lease_id.to_string(),
    };
    let read = medulla_h_jobs::work_item_read::WorkItemRead::ControlLease {
        tenant: tenant.to_string(),
        lease_id: lease_id.to_string(),
    };
    read_for_engine(state, ctx, &method, read).await
}

/// The live current plan of a run of the caller, read like [`work_item_for_engine`].
#[cfg(feature = "redb")]
pub async fn current_plan_for_engine(
    state: &Arc<RwLock<ServerState>>,
    ctx: GraphOpContext<'_>,
    tenant: &str,
    run_id: &str,
) -> Option<medulla_decision_outcome_types::current_plan::CurrentPlanSnapshot> {
    let method = Method::GetCurrentPlan {
        tenant: tenant.to_string(),
        run_id: run_id.to_string(),
    };
    let read = medulla_h_jobs::work_item_read::WorkItemRead::CurrentPlan {
        tenant: tenant.to_string(),
        run_id: run_id.to_string(),
        actor: ctx.verified_context.principal().to_string(),
    };
    read_for_engine(state, ctx, &method, read).await
}

#[cfg(feature = "redb")]
async fn read_for_engine<T: serde::de::DeserializeOwned>(
    state: &Arc<RwLock<ServerState>>,
    ctx: GraphOpContext<'_>,
    method: &Method,
    read: medulla_h_jobs::work_item_read::WorkItemRead,
) -> Option<T> {
    let capture = capture_graph_dispatch(state, ctx, method).await.ok()?;
    #[cfg(feature = "raft")]
    {
        let routed = resolve_routed_raft(
            capture.req_id,
            capture.graph_name,
            capture.multi_raft.as_ref(),
        )
        .await
        .ok()?;
        enforce_native_read_leadership(
            capture.req_id,
            capture.graph_name,
            capture.multi_raft.as_ref(),
            routed.as_ref(),
            "WorkItem reads require the current placement leader",
            "WorkItem read linearizability barrier failed",
        )
        .await
        .ok()?;
    }
    let reader = medulla_work_types_orchestration::work_item_read::WorkItemReader {
        submitter: medulla_server_api_knob_config::work_item_submitter::submitter_of(
            capture.verified_context,
        ),
        all_items: true,
    };
    let response = medulla_h_jobs::work_item_read::answer(
        capture.req_id,
        capture.graph_name,
        &reader,
        &capture.persistence,
        read,
    )
    .await;
    match response.result {
        Some(medulla_protocol_types_result_contract::support_04::ResultPayload::Raw(bytes)) => {
            rmp_serde::from_slice::<Option<T>>(&bytes).ok().flatten()
        }
        _ => None,
    }
}

/// `EvictLRU`: take a graph with more than `max_nodes` nodes out of memory
/// (MEDULLA-DURABLE-KERNEL-R086.2). It leaves whole or stays, commits no batch and moves no
/// version. The answer is the number of nodes that left; `EVICTION_UNCONFIRMED` stands beside a
/// 0 for a graph that had to stay. The request gives up its own hold on the graph first.
#[cfg(feature = "redb")]
async fn evict_graph(capture: GraphDispatchCapture<'_>, max_nodes: usize) -> Response {
    let (state, graph_name, req_id) = (capture.state, capture.graph_name, capture.req_id);
    drop(capture);
    let _lane =
        medulla_server_api_knob_config::routed_write_coalescer::lock_graph(graph_name).await;
    let handle = state.read().await.registry.handle(graph_name);
    let Some(handle) = handle.filter(|handle| handle.core.node_count() > max_nodes) else {
        return Response::ok(req_id, ResultPayload::Json(serde_json::json!(0)));
    };
    let left =
        medulla_persistence_auxiliary_stores::cold_offload::take_out_of_memory(state, &handle)
            .await;
    let mut response = Response::ok(
        req_id,
        ResultPayload::Json(serde_json::json!(left.unwrap_or(0))),
    );
    if left.is_none() {
        response.error_detail = Some(
            medulla_types_contract::contract::ServerErrorCode::EvictionUnconfirmed
                .as_str()
                .to_string(),
        );
    }
    response
}
pub async fn dispatch_graph_op_inner(
    state: &Arc<RwLock<ServerState>>,
    ctx: GraphOpContext<'_>,
    mut method: Method,
    #[cfg(feature = "modality-serving")] modality_authority: Option<
        medulla_h_ingest_repository::modality::ModalityAuthority,
    >,
    #[cfg(feature = "knowledge-batch")] knowledge_stream_authority: Option<
        medulla_h_query::knowledge_stream::KnowledgeStreamAuthority,
    >,
) -> Response {
    let capture = match capture_graph_dispatch(state, ctx, &method).await {
        Ok(capture) => capture,
        Err(response) => return *response,
    };
    #[cfg(feature = "redb")]
    if let Method::EvictLRU { max_nodes } = method {
        return evict_graph(capture, max_nodes).await;
    }
    #[cfg(feature = "raft")]
    if let Some(error) = capture.placement_authority.missing_error() {
        return Response::err(capture.req_id, error);
    }
    #[cfg(feature = "redb")]
    if let Some(tracker) = capture.cold_tracker.as_ref() {
        tracker.touch_with_incarnation(capture.graph_name, &capture.graph_incarnation_id);
    }
    #[cfg(feature = "raft")]
    let routed_raft = match resolve_routed_raft(
        capture.req_id,
        capture.graph_name,
        capture.multi_raft.as_ref(),
    )
    .await
    {
        Ok(routed_raft) => routed_raft,
        Err(resp) => return *resp,
    };
    if let Some(refusal) = refuse_client_session(&capture, &method) {
        return refusal;
    }
    stamp_resource_and_capacity_timestamps(&mut method);
    method.fill_missing_ack_clock(medulla_kernel::kernel::dispatch_support::authoritative_now_ms);

    let routing = GraphOpRouting {
        state: capture.state,
        req_id: capture.req_id,
        graph_name: capture.graph_name,
        caller: capture.caller,
        verified_context: capture.verified_context,
        state_machine_authorized: capture.state_machine_authorized,
        read_authority: &capture.read_authority,
        verified_actor: &capture.verified_actor,
        tenant_scope: &capture.tenant_scope,
        gateway_authz_ctx: &capture.gateway_authz_ctx,
        core: &capture.core,
        materialization_manifest: &capture.materialization_manifest,
        persistence: &capture.persistence,
        #[cfg(feature = "streaming")]
        cdc: &capture.cdc,
        #[cfg(feature = "security")]
        rls: &capture.rls,
        #[cfg(feature = "raft")]
        routed_raft: &routed_raft,
        #[cfg(feature = "raft")]
        graph_type: capture.graph_type,
        #[cfg(feature = "raft")]
        multi_raft: &capture.multi_raft,
        #[cfg(feature = "redb")]
        graph_incarnation_id: &capture.graph_incarnation_id,
        #[cfg(feature = "modality-serving")]
        modality_authority: &modality_authority,
        #[cfg(feature = "knowledge-batch")]
        knowledge_stream_authority: &knowledge_stream_authority,
    };
    let method = match hop(|| route_graph_op_method(routing, method)).await {
        Ok(response) => return response,
        Err(method) => *method,
    };

    medulla_kernel::metrics::process().graph_op(capture.graph_name);
    let response = run_dispatch_pipeline(
        DispatchPipelineCtx {
            state: capture.state,
            req_id: capture.req_id,
            graph_name: capture.graph_name,
            caller: capture.caller,
            attempt_nonce: capture.verified_context.attempt_nonce(),
            idempotency_key: capture.verified_context.idempotency_key(),
            read_authority: capture.read_authority.clone(),
            verified_actor: &capture.verified_actor,
            tenant_id: capture.verified_context.tenant().to_string(),
            #[cfg(feature = "federation")]
            verified_context: capture.verified_context,
            tenant_scope: capture.tenant_scope.clone(),
            gateway_authz_ctx: capture.gateway_authz_ctx.clone(),
            core: capture.core.clone(),
            materialization_manifest: capture.materialization_manifest.clone(),
            persistence: capture.persistence.clone(),
            #[cfg(feature = "streaming")]
            cdc: capture.cdc.clone(),
            routed_write_coalescer: capture.routed_write_coalescer.clone(),
            #[cfg(feature = "security")]
            rls: capture.rls.clone(),
            #[cfg(all(feature = "mining", feature = "query", feature = "tsdb"))]
            tsdb_store: capture.tsdb_store.clone(),
        },
        method,
    )
    .await;
    finalize_graph_op_response(
        capture.state,
        capture.graph_name,
        &capture.core,
        capture.persistence.as_ref(),
        capture.access,
        capture.gateway_authz_ctx.is_some(),
        response,
    )
    .await
}

/// Everything the post-lock routers below need, snapshotted out of the registry
/// lock by `dispatch_graph_op_inner`. Every field is a shared reference or a
/// `Copy` scalar, so this is `Copy` and each router call is free. `read_authority`
/// and `verified_actor` are separate borrows of the CALLER's locals — the actor
/// string borrows from the authority, so the two cannot live in one owned struct.
#[derive(Clone, Copy)]
pub struct GraphOpRouting<'a> {
    pub state: &'a Arc<RwLock<ServerState>>,
    pub req_id: u64,
    pub graph_name: &'a str,
    pub caller: Option<&'a str>,
    pub verified_context: &'a VerifiedRequestContext,
    pub state_machine_authorized: bool,
    pub read_authority: &'a Option<GraphReadAuthority>,
    pub verified_actor: &'a str,
    pub tenant_scope: &'a str,
    pub gateway_authz_ctx: &'a Option<medulla_server_mutation::mutation::GatewayAuthzCtx>,
    pub core: &'a Arc<medulla_graph_core::graph::GraphCore>,
    pub materialization_manifest:
        &'a Option<Arc<std::sync::RwLock<medulla_core::registry::MaterializationManifest>>>,
    pub persistence: &'a Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    #[cfg(feature = "streaming")]
    pub cdc: &'a Option<Arc<medulla_server_cdc::cdc::CdcHub>>,
    #[cfg(feature = "security")]
    pub rls: &'a std::sync::Arc<medulla_isolation::isolation::IsolationLayer>,
    #[cfg(feature = "raft")]
    pub routed_raft: &'a Option<medulla_raft::raft::multi::RoutedRaftHandle>,
    #[cfg(feature = "raft")]
    pub graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
    #[cfg(feature = "raft")]
    pub multi_raft: &'a Option<Arc<medulla_raft::raft::multi::MultiRaft>>,
    #[cfg(feature = "redb")]
    pub graph_incarnation_id: &'a String,
    #[cfg(feature = "modality-serving")]
    pub modality_authority: &'a Option<medulla_h_ingest_repository::modality::ModalityAuthority>,
    #[cfg(feature = "knowledge-batch")]
    pub knowledge_stream_authority:
        &'a Option<medulla_h_query::knowledge_stream::KnowledgeStreamAuthority>,
}
