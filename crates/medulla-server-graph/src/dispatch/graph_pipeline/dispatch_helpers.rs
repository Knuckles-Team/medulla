use super::*;
#[cfg(feature = "redb")]
use medulla_persistence::AsRedb;
#[cfg(feature = "raft")]
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;
/// The caller/isolation-scoping fields shared by every `dispatch_graph_op_inner`
/// entry point, bundled so the function stays under the clippy argument-count
/// ceiling once the feature-gated authority parameters are unified in.
pub struct GraphOpContext<'a> {
    pub graph_name: &'a str,
    pub req_id: u64,
    pub caller: Option<&'a str>,
    pub verified_context: &'a VerifiedRequestContext,
}

/// Fence a `series.redb` WRITE to the current placement leader.
///
/// `Some(response)` is the stale-route rejection the caller must return; `None`
/// means the fence passed and dispatch CONTINUES — the original inline form fell
/// through, so an unconditional `return` here would strand every `TsAppend`.
/// The method guard lives inside so the call site stays a single `if let`.
#[cfg(all(feature = "raft", feature = "tsdb"))]
pub async fn dispatch_op_tsdb_write_fence(
    req_id: u64,
    graph_name: &str,
    routed_raft: Option<&medulla_raft::raft::multi::RoutedRaftHandle>,
    method: &Method,
) -> Option<Response> {
    if !matches!(
        method,
        Method::TsAppend { .. }
            | Method::TsEvict { .. }
            | Method::TsDeleteSeries { .. }
            | Method::TsDefineSeries { .. }
            | Method::TsDefineStateSpace { .. }
    ) {
        return None;
    }
    let routed = routed_raft?;
    let leader = routed.handle.current_leader().await;
    if leader == Some(routed.handle.node_id) {
        return None;
    }
    Some(Response::stale_route(
        req_id,
        graph_name,
        routed.group_id,
        routed.epoch,
        leader,
        "time-series writes require the current placement leader",
    ))
}

/// Everything [`dispatch_op_knowledge_stream`] needs beyond the method itself:
/// the resolved request identity, the graph core it pulls from, and the
/// placement/RLS/authority handles the cursor must stay inside. Bundled to keep
/// the dispatcher at the documented parameter cap.
#[cfg(feature = "knowledge-batch")]
pub struct KnowledgeStreamCtx<'a> {
    pub state: &'a Arc<RwLock<ServerState>>,
    pub req_id: u64,
    pub graph_name: &'a str,
    pub verified_context: &'a VerifiedRequestContext,
    pub read_authority: &'a Option<GraphReadAuthority>,
    pub verified_actor: &'a str,
    pub core: Arc<medulla_graph_core::graph::GraphCore>,
    #[cfg(feature = "security")]
    pub rls: std::sync::Arc<medulla_isolation::isolation::IsolationLayer>,
    #[cfg(feature = "raft")]
    pub routed_raft: Option<medulla_raft::raft::multi::RoutedRaftHandle>,
    pub knowledge_stream_authority:
        Option<medulla_handler_query::knowledge_stream::KnowledgeStreamAuthority>,
}

#[cfg(feature = "knowledge-batch")]
pub async fn dispatch_op_knowledge_stream(ctx: KnowledgeStreamCtx<'_>, method: Method) -> Response {
    let state = ctx.state;
    let req_id = ctx.req_id;
    let graph_name = ctx.graph_name;
    let verified_context = ctx.verified_context;
    let read_authority = ctx.read_authority;
    let verified_actor = ctx.verified_actor;
    let core = ctx.core;
    #[cfg(feature = "security")]
    let rls = ctx.rls;
    #[cfg(feature = "raft")]
    let routed_raft = ctx.routed_raft;
    let knowledge_stream_authority = ctx.knowledge_stream_authority;
    let Some(authority) = knowledge_stream_authority.as_ref() else {
        return Response::err(
            req_id,
            "KnowledgeStream authority was not derived from verified context",
        );
    };
    let carrier = match CarrierAuthority::from_verified(verified_context) {
        Ok(authority) => authority,
        Err(denied) => return Response::err(req_id, denied),
    };
    #[cfg(feature = "raft")]
    let (stream_placement_epoch, stream_fencing_token) = if let Some(routed) = routed_raft.as_ref()
    {
        (routed.epoch, Some(routed.group_id))
    } else {
        (0, None)
    };
    #[cfg(not(feature = "raft"))]
    let (stream_placement_epoch, stream_fencing_token) = (0, None);
    let handler_ctx = medulla_handler_query::knowledge_stream::KnowledgeStreamHandlerCtx {
        state,
        req_id,
        graph_name,
        core: core.clone(),
        caller: verified_actor,
        carrier: &carrier,
        authority,
        placement_epoch: stream_placement_epoch,
        fencing_token: stream_fencing_token,
        read_authority: read_authority
            .as_ref()
            .expect("KnowledgeStream is classified as a graph read"),
        #[cfg(feature = "security")]
        rls: &rls,
    };
    return match medulla_handler_query::knowledge_stream::try_handle(handler_ctx, method).await {
        Ok(response) => response,
        Err(_) => Response::err(req_id, "KnowledgeStream dispatch routing error"),
    };
}

#[cfg(feature = "tsdb")]
pub async fn dispatch_op_tsdb_ops(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    graph_name: &str,
    verified_context: &VerifiedRequestContext,
    ts_placement_epoch: u64,
    ts_fencing_token: Option<u64>,
    method: Method,
) -> Response {
    let carrier = match CarrierAuthority::from_verified(verified_context) {
        Ok(authority) => authority,
        Err(denied) => return Response::err(req_id, denied),
    };
    return match medulla_handler_txn::timeseries::try_handle_with_nonce(
        state,
        req_id,
        &carrier,
        verified_context.attempt_nonce(),
        medulla_handler_txn::timeseries::SeriesPlacement {
            graph: graph_name,
            placement_epoch: ts_placement_epoch,
            fencing_token: ts_fencing_token,
        },
        method,
    )
    .await
    {
        Ok(resp) => resp,
        Err(_) => Response::err(req_id, "timeseries dispatch routing error"),
    };
}

/// Where one of a graph's audit chains lives, and the tenant spelling its
/// events carry (MEDULLA-IDENTITY-R023.5).
///
/// The graph chain is the graph's own durable key; its operation events name
/// the carrier's opaque tenant scope. The read-audit chain is the caller
/// tenant's own scope for the graph, which never advances the graph's version;
/// its lines name the verified tenant id.
#[cfg(feature = "security")]
pub struct AuditChainTarget<'a> {
    pub fname: String,
    pub tenant: &'a str,
}

#[cfg(feature = "security")]
impl<'a> AuditChainTarget<'a> {
    pub fn of(
        graph_name: &str,
        chain: medulla_protocol_contracts::result_contract::security::AuditChain,
        tenant_scope: &'a str,
        verified_tenant: &'a str,
    ) -> Self {
        use medulla_protocol_contracts::result_contract::security::AuditChain;
        let graph = medulla_kernel::persist::sanitize(graph_name);
        match chain {
            AuditChain::Graph => Self {
                fname: graph,
                tenant: tenant_scope,
            },
            AuditChain::Read => Self {
                fname: medulla_store::redb_store::read_audit_chain_scope(verified_tenant, &graph)
                    .into_key(),
                tenant: verified_tenant,
            },
        }
    }
}

#[cfg(feature = "security")]
pub async fn dispatch_op_audit_read_event(
    req_id: u64,
    target: AuditChainTarget<'_>,
    persistence: Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    seq: u64,
) -> Response {
    match persistence.as_ref().and_then(|p| p.as_redb()) {
        Some(redb) => match redb
            .audit_read_event(&target.fname, target.tenant, seq)
            .await
        {
            Ok(proof) => Response::ok(
                req_id,
                ResultPayload::of::<
                    medulla_protocol_contracts::result_contract::security::AuditReadEvent,
                >(proof),
            ),
            // An event of another tenant answers the same as one that does not exist.
            Err(error) if error == "AUDIT_EVENT_NOT_FOUND" => Response::err(
                req_id,
                format!("INVALID_ARGUMENT: the audit chain holds no event {seq} for this caller"),
            ),
            Err(error) => Response::err(req_id, format!("AuditReadEvent error: {error}")),
        },
        None => Response::err(req_id, "AuditReadEvent requires durable redb"),
    }
}

/// `AuditList` (MEDULLA-IDENTITY-R023.14): one page of the caller tenant's audit records.
#[cfg(feature = "security")]
pub async fn dispatch_op_audit_list(
    req_id: u64,
    target: AuditChainTarget<'_>,
    persistence: Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    filter: (Option<String>, Option<String>, Option<u64>, Option<u32>),
) -> Response {
    use medulla_protocol_contracts::result_contract::security::AUDIT_LIST_MAX_LIMIT;
    let (op, request_id, after_seq, limit) = filter;
    let limit = limit.unwrap_or(AUDIT_LIST_MAX_LIMIT);
    if !(1..=AUDIT_LIST_MAX_LIMIT).contains(&limit) {
        return Response::err(
            req_id,
            format!("INVALID_ARGUMENT: AuditList limit must be 1..={AUDIT_LIST_MAX_LIMIT}"),
        );
    }
    if [&op, &request_id]
        .into_iter()
        .flatten()
        .any(|name| name.is_empty() || name.contains('|'))
    {
        return Response::err(
            req_id,
            "INVALID_ARGUMENT: AuditList op and request_id are non-empty without '|'",
        );
    }
    match persistence.as_ref().and_then(|p| p.as_redb()) {
        Some(redb) => match redb
            .audit_list(
                &target.fname,
                target.tenant,
                op,
                request_id,
                after_seq,
                limit as usize,
            )
            .await
        {
            Ok(page) => Response::ok(
                req_id,
                ResultPayload::of::<medulla_protocol_contracts::result_contract::security::AuditList>(
                    page,
                ),
            ),
            Err(error) => Response::err(req_id, format!("AuditList error: {error}")),
        },
        None => Response::err(req_id, "AuditList requires durable redb"),
    }
}

/// `ObserverAppend` (MEDULLA-IDENTITY-R023.16): one event into the verified tenant's log.
#[cfg(feature = "security")]
pub async fn dispatch_op_observer_append(
    req_id: u64,
    tenant: &str,
    persistence: Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    draft: medulla_protocol_contracts::result_contract::observer::ObserverDraft,
) -> Response {
    if let Err(error) = draft.validate() {
        return Response::err(req_id, error);
    }
    match persistence.as_ref().and_then(|p| p.as_redb()) {
        Some(redb) => match redb.observer_append(tenant, draft).await {
            Ok(seq) => Response::ok(
                req_id,
                ResultPayload::of::<
                    medulla_protocol_contracts::result_contract::security::ObserverAppend,
                >(
                    medulla_protocol_contracts::result_contract::observer::ObserverAppended { seq }
                ),
            ),
            Err(error) => Response::err(req_id, format!("ObserverAppend error: {error}")),
        },
        None => Response::err(req_id, "ObserverAppend requires durable redb"),
    }
}

/// `ObserverList` (MEDULLA-IDENTITY-R023.16): one page of the verified tenant's log.
#[cfg(feature = "security")]
pub async fn dispatch_op_observer_list(
    req_id: u64,
    tenant: &str,
    persistence: Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    filter: (
        Option<Vec<medulla_protocol_contracts::result_contract::observer::ObserverKind>>,
        Option<u64>,
        Option<u32>,
    ),
) -> Response {
    use medulla_protocol_contracts::result_contract::observer::{
        OBSERVER_LIST_DEFAULT_LIMIT, OBSERVER_LIST_MAX_LIMIT,
    };
    let (kinds, after_seq, limit) = filter;
    let limit = limit.unwrap_or(OBSERVER_LIST_DEFAULT_LIMIT);
    if !(1..=OBSERVER_LIST_MAX_LIMIT).contains(&limit) {
        return Response::err(
            req_id,
            format!("INVALID_ARGUMENT: ObserverList limit must be 1..={OBSERVER_LIST_MAX_LIMIT}"),
        );
    }
    match persistence.as_ref().and_then(|p| p.as_redb()) {
        Some(redb) => match redb
            .observer_list(tenant, kinds, after_seq, limit as usize)
            .await
        {
            Ok(page) => Response::ok(
                req_id,
                ResultPayload::of::<
                    medulla_protocol_contracts::result_contract::security::ObserverList,
                >(page),
            ),
            // `CURSOR_EXPIRED: ...` stays a declared code, so it is not prefixed.
            Err(error) if error.starts_with("CURSOR_EXPIRED") => Response::err(req_id, error),
            Err(error) => Response::err(req_id, format!("ObserverList error: {error}")),
        },
        None => Response::err(req_id, "ObserverList requires durable redb"),
    }
}

#[cfg(feature = "security")]
pub async fn dispatch_op_audit_append(
    req_id: u64,
    graph_name: &str,
    core: Arc<medulla_graph_core::graph::GraphCore>,
    persistence: Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    event: medulla_store::redb_store::OperationAuditEvent,
) -> Response {
    let fname = medulla_kernel::persist::sanitize(graph_name);
    // The append commits a batch in the graph's scope: it runs under the graph lock with
    // its publication, so no locked writer reads the scope version between the two.
    let _held =
        medulla_server_request_context::routed_write_coalescer::lock_graph(graph_name).await;
    match persistence.as_ref().and_then(|p| p.as_redb()) {
        Some(redb) => match redb.audit_append(&fname, event).await {
            Ok(receipt) => {
                // Every successful append — a replayed reservation included —
                // commits ONE new batch in this graph's mutation scope: the
                // attempt id is unique per attempt, so the kernel never
                // resolves the attempt as a replay and admits the fresh
                // maintenance batch even when the audit chain appends no new
                // entry. The kernel advances the scope's authoritative
                // version by exactly one per admitted batch, maintenance
                // included, so account the durable commit in the serving
                // projection with the same write the ordinary commit path
                // uses: left uncounted, the serving version lags the
                // authoritative one by one, and the next write stamped from it
                // (a source ingest's graph version expectation) meets
                // `STALE_VERSION` at the kernel.
                // Publish at the version the append made authoritative, read back
                // from the scope: counting one more would count the append twice
                // once a reader has accounted it (the 7-vs-8 skew).
                let durable = match persistence.as_ref() {
                    Some(persistence) => persistence.read_mutation_graph_version(&fname).await,
                    None => Ok(None),
                };
                match durable {
                    Ok(Some(version)) => {
                        core.mark_dirty_at(version);
                    }
                    _ => core.mark_dirty(),
                }
                Response::ok(
                    req_id,
                    ResultPayload::of::<
                        medulla_protocol_contracts::result_contract::security::AuditAppend,
                    >(receipt),
                )
            }
            // No method-name prefix: the error is already either a bare
            // declared code (`AUDIT_CLASS_REQUIRED`), `CODE: detail`
            // (`AUDIT_WRITER_UNAVAILABLE: cause`), or the store layer's
            // privacy-safe-fields sentence, which `audit_error_on_wire`
            // carries as `AUDIT_FIELDS_INVALID: <detail>` — the same shape
            // `Response::err` expects from every other declared operation.
            // A prefix here shifts the `": "` split and defeats recognition.
            Err(error) => Response::err(
                req_id,
                medulla_store::redb_store::audit_error_on_wire(error),
            ),
        },
        None => Response::err(
            req_id,
            medulla_store::redb_store::audit_writer_unavailable(
                "this server has no durable audit store",
            ),
        ),
    }
}

/// Verify the graph's chain and the caller tenant's read-audit chain for the
/// graph. `entries` and `read_entries` bound a scan of each chain; the report
/// is `ok` only when both chains verify, and a read-chain break is named as
/// one in `detail`.
#[cfg(feature = "security")]
pub async fn dispatch_op_audit_verify(
    req_id: u64,
    graph_name: &str,
    verified_tenant: &str,
    persistence: Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
) -> Response {
    let fname = medulla_kernel::persist::sanitize(graph_name);
    let read_chain = medulla_store::redb_store::read_audit_chain_scope(verified_tenant, &fname);
    match persistence.as_ref().and_then(|p| p.as_redb()) {
        Some(redb) => match redb
            .audit_verify_blocking(&fname)
            .and_then(|graph| Ok((graph, redb.audit_verify_blocking(read_chain.as_str())?)))
        {
            Ok((mut report, read)) => {
                report.read_entries = read.entries;
                if report.ok && !read.ok {
                    report.ok = false;
                    report.first_broken_seq = read.first_broken_seq;
                    report.detail = format!("read-audit chain: {}", read.detail);
                }
                Response::ok(
                    req_id,
                    ResultPayload::of::<
                        medulla_protocol_contracts::result_contract::security::AuditVerify,
                    >(report),
                )
            }
            Err(e) => Response::err(req_id, format!("AuditVerify error: {e}")),
        },
        None => Response::err(
            req_id,
            "AuditVerify requires a durable redb backend (no persist dir configured)".to_string(),
        ),
    }
}

#[cfg(feature = "security")]
pub async fn prove_audit_inclusion(
    req_id: u64,
    graph_name: &str,
    persistence: Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    node_id: String,
    anchor_seq: Option<u64>,
) -> Response {
    let fname = medulla_kernel::persist::sanitize(graph_name);
    match persistence.as_ref().and_then(|p| p.as_redb()) {
        Some(redb) => match redb.audit_prove_inclusion_blocking(&fname, &node_id, anchor_seq) {
            Ok(report) => Response::ok(
                req_id,
                ResultPayload::of::<
                    medulla_protocol_contracts::result_contract::security::AuditProveInclusion,
                >(report),
            ),
            Err(e) => Response::err(req_id, format!("AuditProveInclusion error: {e}")),
        },
        None => Response::err(
            req_id,
            "AuditProveInclusion requires a durable redb backend (no persist dir configured)"
                .to_string(),
        ),
    }
}

/// Everything [`apply_served_modality`] needs beyond the operation: the
/// resolved request identity, the gateway authz capture, the graph core and its
/// durability/CDC/materialization handles, plus the placement route and the
/// derived modality authority. Bundled to keep the dispatcher at the documented
/// parameter cap.
#[cfg(feature = "modality-serving")]
pub struct ServedModalityCtx<'a> {
    // read only by the raft replication leg
    #[cfg_attr(not(feature = "raft"), allow(dead_code))]
    pub state: &'a Arc<RwLock<ServerState>>,
    pub req_id: u64,
    pub graph_name: &'a str,
    pub caller: Option<&'a str>,
    pub verified_context: &'a VerifiedRequestContext,
    pub tenant_scope: &'a str,
    pub gateway_authz_ctx: &'a Option<medulla_server_mutation::mutation::GatewayAuthzCtx>,
    pub core: Arc<medulla_graph_core::graph::GraphCore>,
    pub materialization_manifest:
        Option<Arc<std::sync::RwLock<medulla_core::registry::MaterializationManifest>>>,
    pub persistence: Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    #[cfg(feature = "streaming")]
    pub cdc: Option<Arc<medulla_server_cdc::cdc::CdcHub>>,
    #[cfg(feature = "raft")]
    pub routed_raft: Option<medulla_raft::raft::multi::RoutedRaftHandle>,
    pub modality_authority: Option<medulla_handler_ingest_intake::modality::ModalityAuthority>,
}

#[cfg(feature = "modality-serving")]
pub async fn apply_served_modality(
    ctx: ServedModalityCtx<'_>,
    op: medulla_method_contract::modality::ServedModalityOp,
) -> Response {
    if op.mutates() {
        let Some(persistence) = ctx.persistence.as_ref() else {
            return Response::err(
                ctx.req_id,
                "served modality operations require authoritative redb persistence",
            );
        };
        // Media is stored only where the whole store is encrypted. The write is refused here,
        // before the replicated and the local path part.
        if !persistence.reopens_sealed_values() {
            return Response::err(
                ctx.req_id,
                "MODALITY_DATA_KEY_REQUIRED: this server stores its rows without a data key; \
                 media records need MEDULLA_ENCRYPTION_KEY from the first start of the store",
            );
        }
    }
    let authority = match ctx.modality_authority.as_ref() {
        Some(authority) => authority.clone(),
        None => {
            return Response::err(
                ctx.req_id,
                "served modality authority was not derived from verified context",
            );
        }
    };
    let method = Method::ServedModality { op: op.clone() };
    #[cfg(feature = "raft")]
    if let Some(response) = try_replicate_served_modality(&ctx, &op, &method, &authority).await {
        return response;
    }
    commit_served_modality(ctx, method, op, authority).await
}

#[cfg(all(feature = "raft", feature = "modality-serving"))]
async fn try_replicate_served_modality(
    ctx: &ServedModalityCtx<'_>,
    op: &medulla_method_contract::modality::ServedModalityOp,
    method: &Method,
    authority: &medulla_handler_ingest_intake::modality::ModalityAuthority,
) -> Option<Response> {
    if !op.mutates() {
        return None;
    }
    let backend = ctx
        .persistence
        .as_ref()
        .expect("mutating ServedModality requires persistence");
    let principal_fingerprint = ctx.verified_context.principal_persistence_id();
    let routed = ctx.routed_raft.as_ref()?;
    Some(
        replicate_served_modality(ModalityReplicationRequest {
            state: ctx.state,
            handle: routed.handle.clone(),
            group_id: routed.group_id,
            placement_epoch: routed.epoch,
            fencing_token: Some(routed.group_id),
            graph_name: ctx.graph_name,
            graph_type: ctx
                .gateway_authz_ctx
                .as_ref()
                .expect("ServedModality must be registered in the mutation gateway")
                .1,
            req_id: ctx.req_id,
            attempt_nonce: ctx.verified_context.attempt_nonce(),
            idempotency_key: ctx.verified_context.idempotency_key(),
            tenant_scope: ctx.tenant_scope,
            principal_fingerprint: &principal_fingerprint,
            core: &ctx.core,
            persistence: backend,
            method: method.clone(),
            authority,
        })
        .await,
    )
}

#[cfg(feature = "modality-serving")]
async fn commit_served_modality(
    ctx: ServedModalityCtx<'_>,
    method: Method,
    op: medulla_method_contract::modality::ServedModalityOp,
    authority: medulla_handler_ingest_intake::modality::ModalityAuthority,
) -> Response {
    let ServedModalityCtx {
        req_id,
        caller,
        graph_name,
        verified_context,
        tenant_scope,
        gateway_authz_ctx,
        core,
        materialization_manifest,
        persistence,
        #[cfg(feature = "streaming")]
        cdc,
        ..
    } = ctx;
    let (isolation, graph_type, owner) = gateway_authz_ctx
        .as_ref()
        .expect("ServedModality must be registered in the mutation gateway");
    let plan = medulla_server_mutation::mutation::MutationPlan::for_method(&method);
    let principal = verified_context.principal_persistence_id();
    let mutation_ctx = medulla_server_mutation::mutation::MutationCtx {
        status_writer: medulla_types::edit_machine::StatusWriter::Caller,
        anonymous: !verified_context.is_authenticated(),
        req_id,
        caller,
        principal: Some(principal.as_str()),
        read_authority: None,
        attempt_nonce: verified_context.attempt_nonce(),
        idempotency_key: verified_context.idempotency_key(),
        tenant_scope,
        graph_name,
        graph_type: *graph_type,
        owner: owner.as_deref(),
        importing: None,
        isolation,
        core: &core,
        persistence: persistence.as_ref(),
        #[cfg(feature = "streaming")]
        cdc: cdc.as_ref(),
        materialization_manifest: materialization_manifest.as_ref(),
        write_coalescer: None,
    };
    medulla_server_mutation::mutation::commit_conditional_mutation(
        &mutation_ctx,
        &plan,
        &method,
        op.mutates(),
        move |staged_core| {
            medulla_handler_ingest_intake::modality::handle(staged_core, &authority, op)
        },
    )
    .await
}

/// The resolved request identity the Raft write-routing barrier replays into
/// the consensus entry. Bundled to keep the barrier at the documented parameter
/// cap; `routed` and `method` stay explicit because the caller's
/// `if let Some(routed)` is what proves the barrier applies at all.
#[cfg(feature = "raft")]
pub struct RaftWriteBarrierCtx<'a> {
    pub state: &'a Arc<RwLock<ServerState>>,
    pub req_id: u64,
    pub graph_name: &'a str,
    pub verified_context: &'a VerifiedRequestContext,
    pub tenant_scope: &'a str,
    pub graph_type: medulla_protocol_contracts::support_04::GraphType,
}

/// Stable replay identity for a replicated graph mutation.
///
/// The inner digest binds both names carried by `RaftRequest`: the logical
/// protocol name and the sanitized physical storage key. The outer digest adds
/// authenticated tenant, principal, and caller idempotency identity. Transport
/// request ids, attempt nonces, and operation bytes are deliberately absent so
/// a retry reaches the same durable row; the replicated command authentication
/// then distinguishes an exact replay from a changed-operation conflict.
#[cfg(feature = "raft")]
pub fn replicated_graph_batch_id(
    namespace: &str,
    tenant_scope: &str,
    graph_name: &str,
    graph_fname: &str,
    principal_fingerprint: &str,
    idempotency_key: &str,
) -> String {
    let graph_scope =
        medulla_server_batch_compile::batch_compile::digest::opaque_idempotency_key_for_context(
            "raft-graph-scope",
            tenant_scope,
            graph_name,
            None,
            graph_fname,
        );
    medulla_server_batch_compile::batch_compile::digest::opaque_idempotency_key_for_context(
        namespace,
        tenant_scope,
        &graph_scope,
        Some(principal_fingerprint),
        idempotency_key,
    )
}

/// Replicate one durable mutation through Raft consensus instead of applying it
/// locally.
///
/// Takes the ALREADY-UNWRAPPED [`RoutedRaftHandle`]: the barrier is only reachable
/// with a routed group, and the caller's `if let Some(routed)` is that proof. The
/// durability guard stays at the call site because a non-durable mutation must keep
/// ownership of `method` for the local pipeline below.
#[cfg(feature = "raft")]
pub async fn dispatch_op_raft_write_routing_barrier(
    ctx: RaftWriteBarrierCtx<'_>,
    routed: medulla_raft::raft::multi::RoutedRaftHandle,
    method: Method,
) -> Response {
    let RaftWriteBarrierCtx {
        state,
        req_id,
        graph_name,
        verified_context,
        tenant_scope,
        graph_type,
    } = ctx;
    let created_at_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let method = match stamp_proposed_nodes(state, graph_name, method, created_at_ms).await {
        Ok(method) => method,
        Err(refusal) => return Response::err(req_id, refusal),
    };
    let graph_fname = medulla_kernel::persist::sanitize(graph_name);
    let principal_fingerprint = verified_context.principal_persistence_id();
    let batch_id = replicated_graph_batch_id(
        "raft-rpc",
        tenant_scope,
        graph_name,
        &graph_fname,
        &principal_fingerprint,
        verified_context.idempotency_key(),
    );
    let mutation = match medulla_server_request_identity::raft_authority::RaftMutationContext::from_verified_request(
        batch_id,
        req_id,
        verified_context.attempt_nonce(),
        tenant_scope,
        principal_fingerprint,
        false,
        medulla_server_request_identity::raft_authority::RaftMutationTiming {
            placement_epoch: routed.epoch,
            fencing_token: Some(routed.group_id),
            created_at_ms,
        },
    ) {
        Ok(context) => context,
        Err(error) => return Response::err(req_id, error),
    };
    let server_secret = timed_read(state).await.auth_secret.clone();
    let req = match build_bound_graph_request(BoundGraphRequest {
        graph_name,
        graph_fname,
        graph_type,
        committed_at_ms: created_at_ms,
        mutation,
        method,
        server_secret: &server_secret,
        group_id: routed.group_id,
    }) {
        Ok(request) => request,
        Err(error) => return Response::err(req_id, error),
    };
    match routed.handle.client_write(req).await {
        Ok(response) => {
            if let Some(error) = response.native_error {
                Response::err(req_id, error)
            } else {
                Response::ok(
                    req_id,
                    ResultPayload::Json(serde_json::json!({
                        "replicated": true,
                        "group": routed.group_id,
                        "epoch": routed.epoch,
                        "fencing_token": routed.fencing_token(),
                    })),
                )
            }
        }
        Err(e) => {
            let leader = routed.handle.current_leader().await;
            Response::stale_route(req_id, graph_name, routed.group_id, routed.epoch, leader, e)
        }
    }
}

/// The proposed method with its nodes' transaction time (MEDULLA-DURABLE-KERNEL-R078.1): the
/// entry's own `committed_at_ms`, written before the proposal, so the log carries it and every
/// replica applies the same bytes without reading a clock.
#[cfg(feature = "raft")]
async fn stamp_proposed_nodes(
    state: &Arc<RwLock<ServerState>>,
    graph_name: &str,
    method: Method,
    committed_at_ms: u64,
) -> Result<Method, String> {
    let core = timed_read(state)
        .await
        .registry
        .get(graph_name)
        .map(|entry| entry.core.clone())
        .unwrap_or_default();
    medulla_server_request_context::mutation_batch::node_transaction_time::admit_node_write(
        &core,
        method,
        committed_at_ms,
    )
}

#[cfg(feature = "raft")]
struct BoundGraphRequest<'a> {
    graph_name: &'a str,
    graph_fname: String,
    graph_type: medulla_protocol_contracts::support_04::GraphType,
    committed_at_ms: u64,
    mutation: medulla_server_request_identity::raft_authority::RaftMutationContext,
    method: Method,
    server_secret: &'a str,
    group_id: medulla_direct_state::direct_state::GroupId,
}

#[cfg(feature = "raft")]
fn build_bound_graph_request(
    input: BoundGraphRequest<'_>,
) -> Result<medulla_raft_command::request::RaftRequest, String> {
    let command = medulla_raft_command::command::ReplicatedMutation::caller_graph(
        input.method,
        input.server_secret,
    )?;
    let mut request = medulla_raft_command::request::RaftRequest {
        graph_fname: input.graph_fname,
        graph_name: input.graph_name.to_string(),
        graph_type: input.graph_type,
        committed_at_ms: input.committed_at_ms,
        // The proposer names the counted writer; every replica counts it when it applies.
        mutation: input
            .mutation
            .with_write_principal(medulla_server_api::request_scope::current_writer()),
        command,
    };
    request.bind_graph_command(input.server_secret, input.group_id)?;
    Ok(request)
}

#[cfg(feature = "raft")]
pub async fn resolve_routed_raft(
    req_id: u64,
    graph_name: &str,
    multi_raft: Option<&std::sync::Arc<medulla_raft::raft::multi::MultiRaft>>,
) -> Result<Option<medulla_raft::raft::multi::RoutedRaftHandle>, Box<Response>> {
    let Some(multi) = multi_raft else {
        return Ok(None);
    };
    match multi.handle_for_graph(graph_name).await {
        Some(routed) => Ok(Some(routed)),
        None => {
            let route = multi.route_graph(graph_name).await;
            Err(Box::new(Response::stale_route(
                req_id,
                graph_name,
                route.group,
                route.epoch,
                None,
                "authoritative placement group is not running on this node",
            )))
        }
    }
}

#[cfg(all(test, feature = "security", feature = "redb"))]
mod tests {
    use super::*;
    use medulla_graph_core::graph::GraphCore;
    use medulla_persistence::redb_backend::audit_append_tests::seeded;
    use medulla_protocol_types::protocol::Method;
    use medulla_server_api::api::persistence::PersistenceBackend;
    use medulla_store_apply::redb_store::operation_audit_tests::event;
    use medulla_store_apply::redb_store::operation_audit_tests::TENANT;

    const GRAPH: &str = "audit_skew_graph";

    /// One change envelope whose graph version expectation was stamped from the
    /// serving version `stamped` — the same stamp a source ingest carries —
    /// committing one `AddNode` into `graph`.
    fn stamped_envelope(
        stamped: u64,
        graph: &str,
        node: &str,
    ) -> medulla_protocol_types::change_envelope::ChangeEnvelope {
        let mut envelope =
            medulla_protocol_types::protocol_fixtures::change_envelope::minimal_envelope();
        envelope.envelope_id = format!("envelope-audit-skew-{node}");
        let mutation = &mut envelope.mutation;
        mutation.batch_id = format!("batch-audit-skew-{node}");
        mutation.identity = medulla_mutation_types::mutation_scope::MutationScopeIdentity::graph(
            medulla_mutation_types::mutation_scope::ScopeTenantId::new(TENANT).expect("tenant id"),
            medulla_mutation_types::mutation_scope::LogicalName::new(graph).expect("graph name"),
            medulla_mutation_types::mutation_scope::IncarnationId::new(
                "incarnation:test:audit-skew",
            )
            .expect("incarnation"),
        );
        mutation.version_expectation =
            medulla_protocol_types::mutation_batch::VersionExpectation::Graph(stamped);
        mutation.operations = vec![medulla_protocol_types::mutation_batch::MutationOperation {
            ordinal: 0,
            surface: medulla_mutation_types::mutation_scope::MutationSurface::Graph,
            domain: medulla_mutation_types::mutation_scope::DurabilityDomain::GraphRows,
            method: Method::AddNode {
                node_id: node.into(),
                properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"value": "skew"}))
                    .expect("encode"),
            },
        }]
        .into();
        if let medulla_protocol_types::mutation_batch::MutationEnvelope::Operation(operation) =
            &mut mutation.envelope
        {
            // The fixture's authority context was minted for the fixture's own
            // scope; the batch now carries a different graph identity, so the
            // context must describe THIS batch: the authority scope is derived
            // from the scope identity, the purpose names the same target
            // resource, and the context digest covers both.
            let scope =
                medulla_protocol_types::mutation_batch::authority_scope_for(&mutation.identity)
                    .expect("authority scope for the batch identity");
            operation.authority.purpose_resource = Some(scope.scope_id.clone());
            operation.authority.authority_scope = scope;
            operation.authority.context_digest = operation
                .authority
                .recompute_context_digest()
                .expect("context digest");
        } else {
            panic!("the fixture envelope carries an operation envelope");
        }
        // Re-mint the envelope's method identity and canonical payload digest
        // from the batch's current operations (the fixture's cover its own).
        mutation
            .reseal_envelope(medulla_method_contract::contract::Digest256::from_bytes(
                [1_u8; 32],
            ))
            .expect("reseal");
        envelope
    }

    /// The audit append commits a maintenance batch in the graph's scope, so it runs with
    /// its publication under the graph lock: while another writer holds the lock between
    /// its version read and its commit, the append does not start.
    // spec: MEDULLA-DURABLE-KERNEL-R031.4
    #[tokio::test(flavor = "multi_thread")]
    async fn an_audit_append_waits_for_the_graph_lock_a_writer_holds() {
        let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir = tempfile::tempdir().expect("tempdir");
        let backend = Arc::new(seeded(&dir.path().to_string_lossy(), GRAPH).await);
        let core = Arc::new(GraphCore::new());
        core.adopt_materialized_version(1)
            .expect("adopt the watermark");

        let writer =
            medulla_server_request_context::routed_write_coalescer::lock_graph(GRAPH).await;
        let append = tokio::spawn(dispatch_op_audit_append(
            1,
            GRAPH,
            core.clone(),
            Some(backend.clone()),
            event("serialized-request", "reserved"),
        ));
        for _ in 0..64 {
            tokio::task::yield_now().await;
        }
        assert!(
            !append.is_finished(),
            "the append committed while a writer held the graph lock"
        );
        let before = backend
            .read_mutation_graph_version(GRAPH)
            .await
            .expect("read the authoritative version");
        drop(writer);
        let response = append.await.expect("the append task ends");
        assert!(response.error.is_none(), "{:?}", response.error);
        let after = backend
            .read_mutation_graph_version(GRAPH)
            .await
            .expect("read the authoritative version");
        assert_ne!(
            before, after,
            "the append advanced the scope after the lock was free"
        );
        assert_eq!(Some(core.version()), after);
        backend.shutdown();
    }

    /// Every successful `AuditAppend` — a replayed reservation included,
    /// because each attempt is admitted as a fresh maintenance batch — commits
    /// one batch in the graph's mutation scope, and the kernel advances the
    /// scope's authoritative version by exactly one per admitted batch,
    /// maintenance included. The served append must therefore account that
    /// durable commit in the serving projection: one `audit_append` followed
    /// by the next write stamped from the serving version (a source ingest's
    /// `VersionExpectation::Graph`) must not meet a +1 skew — `STALE_VERSION`
    /// at the kernel — on an otherwise quiet graph.
    // spec: MEDULLA-DURABLE-KERNEL-R031.1
    #[tokio::test(flavor = "multi_thread")]
    async fn an_audit_append_accounts_the_serving_version_for_stamped_writes() {
        let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir = tempfile::tempdir().expect("tempdir");

        // One ordinary audited write creates the graph: the authoritative
        // scope version and the serving projection agree at 1.
        let backend = Arc::new(seeded(&dir.path().to_string_lossy(), GRAPH).await);
        let core = Arc::new(GraphCore::new());
        core.adopt_materialized_version(1)
            .expect("adopt the watermark");

        let receipt_of =
            |response: &Response| -> medulla_protocol_contracts::result_contract::security::AuditAppendReceipt {
                match &response.result {
                    Some(ResultPayload::Raw(bytes)) => {
                        rmp_serde::from_slice(bytes).expect("receipt")
                    }
                    other => panic!(
                        "audit append did not answer with a receipt: {other:?} / error={:?}",
                        response.error
                    ),
                }
            };

        // One audit append — a durable scope commit the kernel counts.
        let appended = dispatch_op_audit_append(
            1,
            GRAPH,
            core.clone(),
            Some(backend.clone()),
            event("skew-request", "reserved"),
        )
        .await;
        assert!(
            appended.error.is_none(),
            "audit append refused: {:?}",
            appended.error
        );
        assert!(
            !receipt_of(&appended).replayed,
            "the first append must not replay"
        );

        // The serving projection accounted for the durable commit: its version
        // equals the authoritative scope version.
        let authoritative = backend
            .read_mutation_graph_version(GRAPH)
            .await
            .expect("read the authoritative version")
            .expect("the graph scope has an authoritative version");
        assert_eq!(
            core.version(),
            authoritative,
            "the audit append advanced the authoritative version without accounting it in the serving projection"
        );

        // The banked repro: the next write stamped from the serving version
        // commits, instead of meeting `STALE_VERSION` at the kernel (the
        // refusal a quiet tenant's ingest met: the append advanced the
        // authoritative scope version by one, the stamp did not).
        let stamped = core.version();
        let committed = backend
            .commit_change_envelope(GRAPH, &stamped_envelope(stamped, GRAPH, "stamped-node"), 2)
            .await;
        assert!(
            committed.is_ok(),
            "the write stamped from the serving version was refused: {committed:?}"
        );
        // The served commit path publishes the committed write to the
        // projection with one version bump (the `commit_change_envelope`
        // backend call above is pre-projection); account it the same way.
        core.install_committed_snapshot(core.snapshot(), core.version() + 1)
            .expect("publish the committed write");

        // A replay of the same reservation appends no new audit entry, but
        // the attempt still committed its fresh maintenance batch under a
        // unique attempt id: the serving version must account that one too,
        // or the same +1 skew returns.
        let replayed = dispatch_op_audit_append(
            2,
            GRAPH,
            core.clone(),
            Some(backend.clone()),
            event("skew-request", "reserved"),
        )
        .await;
        assert!(
            replayed.error.is_none(),
            "the replay was refused: {:?}",
            replayed.error
        );
        assert!(
            receipt_of(&replayed).replayed,
            "the second append must replay"
        );
        let authoritative = backend
            .read_mutation_graph_version(GRAPH)
            .await
            .expect("read the authoritative version")
            .expect("the graph scope has an authoritative version");
        assert_eq!(
            core.version(),
            authoritative,
            "the replayed audit append committed a maintenance batch without accounting it in the serving projection"
        );

        backend.shutdown();
    }
}

#[cfg(all(test, feature = "raft"))]
mod write_principal_tests {
    use super::*;

    // spec: MEDULLA-IDENTITY-R700.7
    #[tokio::test]
    async fn the_proposer_fills_the_counted_writer_into_the_replicated_request() {
        let build = |method: Method| {
            build_bound_graph_request(BoundGraphRequest {
                graph_name: "ledger_graph",
                graph_fname: medulla_kernel::persist::sanitize("ledger_graph"),
                graph_type: medulla_protocol_contracts::support_04::GraphType::Global,
                committed_at_ms: 5,
                mutation:
                    medulla_server_request_identity::raft_authority::RaftMutationContext::internal(
                        "write-principal-test",
                        "ledger_graph",
                        "coordinator",
                        1,
                        5,
                    ),
                method,
                server_secret: "write-principal-secret", // sanitizer:ignore - synthetic test secret
                group_id: medulla_direct_state::direct_state::DEFAULT_GROUP,
            })
            .expect("bound request")
        };
        let method = || Method::AddNode {
            node_id: "n".to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({})).expect("encode"),
        };
        let counted =
            medulla_server_api::request_scope::with_writer("writer-a".to_string(), async {
                build(method())
            })
            .await;
        assert_eq!(
            counted.mutation.write_principal.as_deref(),
            Some("writer-a")
        );
        // The apply on a replica reads it back from the log entry.
        let wire = serde_json::to_vec(&counted.mutation).expect("encode context");
        let replica: medulla_server_request_identity::raft_authority::RaftMutationContext =
            serde_json::from_slice(&wire).expect("decode context");
        assert_eq!(replica.write_principal.as_deref(), Some("writer-a"));
        // A write outside a counted request carries no writer.
        assert_eq!(build(method()).mutation.write_principal, None);
    }
}
