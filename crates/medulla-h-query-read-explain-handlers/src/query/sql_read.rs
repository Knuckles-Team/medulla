use super::*;
#[cfg(feature = "query")]
use medulla_sql_lang::sql::governed_read::ReadStatement;

#[cfg(feature = "query")]
#[derive(Clone, Copy)]
struct SqlReadScope<'a> {
    state: &'a Arc<RwLock<ServerState>>,
    req_id: u64,
    core: &'a Arc<GraphCore>,
    graph_name: &'a str,
    caller: &'a str,
    authority: &'a medulla_server_api_knob_config::carrier::CarrierAuthority,
    read_authority: &'a GraphReadAuthority,
    persist_dir: &'a std::path::Path,
    #[cfg(feature = "security")]
    rls: &'a Arc<medulla_isolation::isolation::IsolationLayer>,
}

#[cfg(feature = "query")]
pub fn required_sql_authority(
    req_id: u64,
    read_authority: Option<&GraphReadAuthority>,
) -> Result<
    (
        &GraphReadAuthority,
        &medulla_server_api_knob_config::carrier::CarrierAuthority,
    ),
    Response,
> {
    let Some(read_authority) = read_authority else {
        medulla_kernel::metrics::process().access_denied();
        return Err(Response::err(
            req_id,
            "ACCESS_DENIED: current signed tenant authority is required".to_string(),
        ));
    };
    let Some(authority) = read_authority.carrier() else {
        medulla_kernel::metrics::process().access_denied();
        return Err(Response::err(
            req_id,
            "ACCESS_DENIED: current signed tenant authority is required".to_string(),
        ));
    };
    Ok((read_authority, authority))
}

#[cfg(feature = "query")]
pub async fn sql_persist_dir(
    state: &Arc<RwLock<ServerState>>,
) -> Result<std::path::PathBuf, String> {
    state
        .read()
        .await
        .persist_dir
        .clone()
        .map(std::path::PathBuf::from)
        .ok_or_else(|| {
            "ENGINE_UNAVAILABLE: SQL error: tenant SQL catalog requires the configured persistence directory"
                .to_string()
        })
}

#[cfg(feature = "query")]
fn sql_tenant_store(
    authority: &medulla_server_api_knob_config::carrier::CarrierAuthority,
    persist_dir: &std::path::Path,
    req_id: u64,
) -> Result<medulla_table_store::tables::TableStore, Response> {
    medulla_server_auth::sql_tables::tenant_table_store(authority.tenant_scope(), persist_dir)
        .map_err(|error| Response::err(req_id, sql_refusal(error)))
}

#[cfg(feature = "query")]
pub fn sql_read_snapshot(
    core: &Arc<GraphCore>,
    #[cfg(feature = "security")] caller: &str,
    #[cfg(feature = "security")] rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
    #[cfg(feature = "security")] authority: Option<&GraphReadAuthority>,
) -> (Arc<medulla_graph_core::graph::GraphView>, u64) {
    #[cfg(feature = "result-cache")]
    {
        #[cfg(feature = "security")]
        let (snap, version) = versioned_rls_snapshot(core, caller, rls, authority);
        #[cfg(not(feature = "security"))]
        let (snap, version) = core.analysis_snapshot_versioned();
        (snap, version)
    }
    #[cfg(not(feature = "result-cache"))]
    {
        let snap = rls_snapshot(
            core,
            #[cfg(feature = "security")]
            caller,
            #[cfg(feature = "security")]
            rls,
            #[cfg(feature = "security")]
            authority,
        );
        let version = core.version();
        (snap, version)
    }
}

/// The shape policies a SQL read is held to, and where the record of their evaluation goes
/// (MEDULLA-FEDERATED-QUERY-R706.12).
#[cfg(feature = "query")]
pub struct SqlShapeGate {
    pub policies: medulla_exec_incremental::policy_mask::PolicySet,
    pub principal: String,
    pub log: Arc<medulla_exec_incremental::policy_mask::PolicyEvaluationLog>,
}

/// Hold a typed SQL result to the shape policies (MEDULLA-FEDERATED-QUERY-R706.12).
///
/// A SQL row is a node when it names one: its `id` column holds the id of a node of `view`,
/// the key of the `nodes` relation. A row of a table that names no node, such as a user table
/// with no mapping to a graph class, is not shape-checked. A `filtered` row leaves the
/// result; a `violation` refuses the request with `POLICY_VIOLATION`. The evaluation is
/// recorded once, answered or refused.
#[cfg(feature = "query")]
fn apply_sql_shapes(
    typed: &mut medulla_sql_lang::sql::typed_result::TypedQueryResult,
    gate: &SqlShapeGate,
    view: &medulla_graph_core::graph::GraphView,
) -> Result<(), String> {
    use medulla_exec_incremental::policy_mask::PolicyAuditSink as _;
    let id_column = typed
        .columns
        .iter()
        .position(|column| column.name.eq_ignore_ascii_case("id"));
    let row_nodes: Vec<Vec<String>> = typed
        .rows
        .iter()
        .map(|row| {
            id_column
                .and_then(|index| row.get(index))
                .and_then(serde_json::Value::as_str)
                .filter(|id| view.node_properties.contains_key(*id))
                .map(|id| vec![id.to_string()])
                .unwrap_or_default()
        })
        .collect();
    let verdicts =
        medulla_exec_incremental::policy_mask::judge_rows(&gate.policies, view, &row_nodes)?;
    gate.log
        .record(medulla_exec_incremental::policy_mask::PolicyEvaluation {
            policy_digest: medulla_exec_incremental::policy_mask::policy_digest(&gate.policies),
            principal: gate.principal.clone(),
            counts: verdicts.counts,
        });
    if let Some(policy_id) = verdicts.violated_policy {
        return Err(medulla_exec_incremental::policy_mask::violation_refusal(
            &policy_id,
        ));
    }
    let mut keep = verdicts.keep.iter();
    typed.rows.retain(|_| keep.next().copied().unwrap_or(true));
    Ok(())
}

#[cfg(feature = "query")]
async fn handle_sql_read(scope: SqlReadScope<'_>, query: String) -> Response {
    let SqlReadScope {
        state,
        req_id,
        core,
        graph_name,
        caller,
        authority,
        read_authority,
        persist_dir,
        #[cfg(feature = "security")]
        rls,
    } = scope;
    let (snap, graph_version) = sql_read_snapshot(
        core,
        #[cfg(feature = "security")]
        caller,
        #[cfg(feature = "security")]
        rls,
        #[cfg(feature = "security")]
        Some(read_authority),
    );
    // MEDULLA-IDENTITY-R023.3 / R610.3: the served SQL read is narrowed to the verified
    // caller's tenant and visible knowledge units like every other entry point.
    let read_scope = ReadScope::resolve(state, Some(read_authority), graph_name).await;
    let snap = match read_scope.narrow(req_id, graph_version, snap, &["n".to_owned()]) {
        Ok(snap) => snap,
        Err(refusal) => return refusal,
    };
    // MEDULLA-FEDERATED-QUERY-R706.3: the masks and row filters of the tenant are spliced into the
    // query, and its shape policies judge the result; a malformed record refuses the read.
    let governed = StatementPolicies::of(core, Some(read_authority), graph_name, caller).and_then(
        |policies| match policies {
            Some(policies) => policies.govern_sql(
                &query,
                &medulla_server_auth::sql_tables::tenant_table_store(
                    authority.tenant_scope(),
                    persist_dir,
                )?,
            ),
            None => Ok((ReadStatement::Text(query), None)),
        },
    );
    let (query, gate) = match governed {
        Ok(governed) => governed,
        Err(refusal) => return Response::err(req_id, refusal),
    };
    let graph = medulla_server_auth::sql_catalog_acl::RequestGraph {
        name: graph_name.to_string(),
        core: Arc::clone(core),
    };
    let evaluations = gate.as_ref().map(|gate| Arc::clone(&gate.log));
    let response = catalog_sql_response(
        state,
        req_id,
        snap,
        authority.clone(),
        persist_dir.to_path_buf(),
        (query, graph),
        gate,
    )
    .await;
    if let Err(code) = read_scope.audit_policy_log(req_id, evaluations.as_ref()) {
        return Response::err(req_id, code.as_str());
    }
    // MEDULLA-IDENTITY-R023.5: the read ran, so its audit outcome is owed.
    match read_scope.close(response.error.is_none()) {
        Ok(()) => response,
        Err(code) => Response::err(req_id, code.as_str()),
    }
}

/// Hand the tenant store the change feed as the sink of its committed row
/// changes (MEDULLA-ENGINE-PARITY-R015.1). The store keeps the first sink it is
/// given, so installing on every SQL request is one cheap no-op after the first.
#[cfg(feature = "query")]
async fn install_row_change_sink(
    state: &Arc<RwLock<ServerState>>,
    store: &medulla_table_store::tables::TableStore,
) {
    #[cfg(feature = "streaming")]
    {
        use medulla_server_cdc::cdc::CdcStateExt;
        let hub = state.read().await.cdc_hub().cloned();
        if let Some(hub) = hub {
            store.install_row_change_sink(hub);
        }
    }
    #[cfg(not(feature = "streaming"))]
    let _ = (state, store);
}

#[cfg(feature = "query")]
pub async fn handle_sql(
    ctx: &QueryHandlerCtx<'_>,
    query: String,
    params_msgpack: Vec<u8>,
) -> Result<Response, Method> {
    bind_sql_text_embedder();
    let req_id = ctx.req_id;
    let (read_authority, authority) = match required_sql_authority(req_id, ctx.read_authority) {
        Ok(authority) => authority,
        Err(response) => return Ok(response),
    };
    let persist_dir = match sql_persist_dir(ctx.state).await {
        Ok(persist_dir) => persist_dir,
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let persist_path = persist_dir.as_path();
    let wire = medulla_server_ops::api::query_txn::wire_seam(ctx.state).await;
    let store = match sql_tenant_store(authority, persist_path, req_id) {
        Ok(store) => store,
        Err(response) => return Ok(response),
    };
    install_row_change_sink(ctx.state, &store).await;
    let sql_method = Method::Sql {
        query: query.clone(),
        params_msgpack,
    };
    match medulla_sql_lang::sql::classify::classify(&query) {
        Ok(kind)
            if !matches!(
                kind,
                medulla_sql_lang::sql::classify::StatementKind::Read
                    | medulla_sql_lang::sql::classify::StatementKind::Explain
            ) =>
        {
            Ok(exec_sql_write(
                req_id,
                SqlWriteScope {
                    graph_name: ctx.graph_name,
                    tenant_scope: authority.tenant_scope(),
                    caller: Some(authority.actor_scope()),
                    authority,
                    persist_dir: persist_path,
                    wire: wire.as_ref(),
                },
                read_authority,
                sql_method,
                ctx.core,
                &store,
                kind,
            )
            .await)
        }
        _ => Ok(handle_sql_read(
            SqlReadScope {
                state: ctx.state,
                req_id,
                core: ctx.core,
                graph_name: ctx.graph_name,
                caller: ctx.caller,
                authority,
                read_authority,
                persist_dir: persist_path,
                #[cfg(feature = "security")]
                rls: ctx.rls,
            },
            query,
        )
        .await),
    }
}

/// Where one served read's answer is cached: version-keyed and RLS-aware, in the
/// dependency-scoped namespace when the read has a bounded dependency set (it then
/// survives writes disjoint from it), stamped with the version of the snapshot it was
/// computed over.
#[cfg(all(feature = "query", feature = "result-cache"))]
pub struct CacheSlot {
    pub hash: u128,
    pub dep: Option<medulla_query_cache::dep_scope::DepSet>,
    pub version: u64,
    /// How long that snapshot may be kept (`GraphView::kept_until_ms`).
    pub until_ms: Option<u64>,
    /// The graph whose tenant owns the answer.
    pub tenant: String,
    /// When execution began: the answer's rebuild cost is the time since.
    pub started: std::time::Instant,
}

#[cfg(all(feature = "query", feature = "result-cache"))]
impl CacheSlot {
    /// Store `payload` under this slot.
    pub fn store(&self, core: &GraphCore, payload: &ResultPayload) {
        match &self.dep {
            Some(deps) => {
                let admission = medulla_query_cache::result_cache::DepAdmission {
                    tenant: &self.tenant,
                    // Whole milliseconds, at least one: the clock's resolution is the cheapest
                    // an answer can claim to cost.
                    rebuild_cost_ms: (self.started.elapsed().as_millis() as u64).max(1),
                    generations: medulla_query_cache::result_cache::dep_generations(
                        deps,
                        &core.dep_probe(),
                    ),
                    until_ms: self.until_ms,
                };
                medulla_query_cache::result_cache::cache_dep_result(
                    &core.result_cache(),
                    self.hash,
                    0,
                    self.version,
                    deps.clone(),
                    admission,
                    payload,
                )
            }
            None => medulla_query_cache::result_cache::cache_result(
                &core.result_cache(),
                self.hash,
                self.version,
                self.until_ms,
                payload,
            ),
        }
    }
}

/// The cache key of one served read: `payload` salted with the verified legs, hashed
/// under the caller's RLS context so agent A's answer never reaches agent B.
#[cfg(all(feature = "query", feature = "result-cache"))]
pub fn served_cache_hash(
    ctx: &QueryHandlerCtx<'_>,
    kind: &str,
    mut payload: Vec<u8>,
    legs: &ServedPlanLegs,
) -> u128 {
    #[cfg(not(feature = "security"))]
    let _ = ctx;
    legs.salt_cache_key(&mut payload);
    legs.salt_watermarks(&mut payload);
    // MEDULLA-IDENTITY-R023.3, MEDULLA-TYPED-PACKS-R652.6: the read is narrowed to the verified
    // request principal's visible units and by its marking clearance, and one agent may carry
    // several principals, so the answer is keyed by both as well as by the carrying agent.
    rls_cache_hash(
        kind,
        &payload,
        #[cfg(feature = "security")]
        ctx.caller,
        #[cfg(feature = "security")]
        ctx.rls,
        #[cfg(feature = "security")]
        ctx.read_authority,
    )
}

/// The cached answer for `hash`, probed BEFORE the O(V+E) snapshot so a hit never
/// materializes the graph (BUG-267), and exactly once per request (each probe bumps
/// the hit/miss counters).
#[cfg(all(feature = "query", feature = "result-cache"))]
pub fn cached_payload(
    core: &GraphCore,
    tenant: &str,
    hash: u128,
    dep: &Option<medulla_query_cache::dep_scope::DepSet>,
) -> Option<Vec<u8>> {
    match dep {
        Some(_) => core
            .result_cache()
            .get_dep_admitted(tenant, hash, 0, core.dep_probe()),
        None => core.result_cache().get(hash, core.version()),
    }
}

/// Encode one served read's answer as `M`'s result, caching it under `slot` when there
/// is one; an execution error is `"{label} error: …"`.
#[cfg(feature = "query")]
pub fn served_response<M>(
    req_id: u64,
    result: Result<Result<M::Body, String>, Response>,
    label: &str,
    #[cfg(feature = "result-cache")] core: &Arc<GraphCore>,
    #[cfg(feature = "result-cache")] slot: Option<CacheSlot>,
) -> Response
where
    M: MethodResult,
    M::Encoding: EncodeRef<M::Body>,
{
    match result {
        Ok(Ok(body)) => match ResultPayload::of_ref::<M>(&body) {
            Ok(payload) => {
                #[cfg(feature = "result-cache")]
                if let Some(slot) = slot {
                    slot.store(core, &payload);
                }
                Response::ok(req_id, payload)
            }
            Err(error) => Response::err(req_id, error),
        },
        Ok(Err(message)) => Response::err(
            req_id,
            medulla_protocol_types_result_contract::error_registry::classify_refusal(
                "INVALID_ARGUMENT",
                &format!("{label} error: "),
                &message,
            ),
        ),
        Err(response) => response,
    }
}

/// The cache payload of one served `UnifiedQuery`: the plan bytes, then the retrieval
/// request bytes when one is set, so two requests that differ only in `retrieval`
/// never share a cached answer (MEDULLA-FEDERATED-QUERY-R040.1.7).
#[cfg(feature = "query")]
pub fn unified_cache_payload(
    plan: &medulla_query_types::wire::Plan,
    retrieval: Option<&medulla_index_types::retrieval_request::RetrievalRequest>,
) -> Result<Vec<u8>, String> {
    let mut payload = msgpack_bytes(plan)?;
    if let Some(request) = retrieval {
        payload.extend_from_slice(b"\0retrieval\0");
        payload.extend_from_slice(&msgpack_bytes(request)?);
    }
    Ok(payload)
}

#[cfg(feature = "query")]
pub async fn handle_unified_query(
    ctx: &QueryHandlerCtx<'_>,
    plan: medulla_query_types::wire::Plan,
    foreign_execution: Option<medulla_catalog_types::foreign_read::ForeignReadExecutionRef>,
    foreign_executions: medulla_types_contract::contract::BoundedVec<
        medulla_catalog_types::foreign_read::ForeignReadExecutionRef,
        16,
    >,
    latency_class: medulla_query_types::wire::LatencyClass,
    retrieval: Option<medulla_index_types::retrieval_request::RetrievalRequest>,
) -> Result<Response, Method> {
    let state = ctx.state;
    let req_id = ctx.req_id;
    let core = ctx.core.clone();
    // MEDULLA-FEDERATED-QUERY-R731: an analytical query is submitted as a durable job before
    // it reaches this handler; one that arrives here is never run unbounded in the read path.
    if !latency_class.is_interactive() {
        return Ok(Response::err(
            req_id,
            "INVALID_ARGUMENT: an analytical query is submitted as a job, not run as a read",
        ));
    }
    // MEDULLA-FEDERATED-QUERY-R040.1.7: the retrieval request is validated before any
    // snapshot is taken; a failing part answers its registered code and runs nothing.
    if let Some(request) = &retrieval {
        if let Err(error) = request.validate() {
            return Ok(Response::err(req_id, error.to_string()));
        }
    }
    if foreign_execution.is_some() && !foreign_executions.is_empty() {
        return Ok(Response::err(
            req_id,
            "INVALID_ARGUMENT: single and multiple foreign executions are mutually exclusive",
        ));
    }
    if foreign_execution.is_some() || !foreign_executions.is_empty() {
        let expected =
            match medulla_server_ops::api::query_txn::query_support::canonical_plan_digest(&plan) {
                Ok(digest) => digest,
                Err(error) => return Ok(Response::err(req_id, error)),
            };
        if foreign_execution
            .iter()
            .chain(foreign_executions.as_slice())
            .any(|execution| execution.query_digest != expected)
        {
            return Ok(Response::err(
                req_id,
                format!(
                    "FOREIGN_READ_QUERY_MISMATCH: {}",
                    medulla_server_ops::api::query_txn::query_support::STALE_PLAN_PIN
                ),
            ));
        }
    }
    #[cfg(feature = "security")]
    let rls = ctx.rls;
    // Verified-carrier legs (tsdb scope + the caller's owner-scoped foreign registry, EH-373).
    let legs = match ctx
        .served_legs_with_foreign_executions(
            &plan,
            foreign_execution.as_ref(),
            foreign_executions.as_slice(),
        )
        .await
    {
        Ok(legs) => legs,
        Err(refusal) => return Ok(refusal),
    };
    // ONE cross-modal plan (CONCEPT:AU-KG.compute.vector/209): filter (DataFusion) →
    // traverse (BFS) → rank (kNN) over ONE consistent off-lock snapshot, run on the
    // blocking pool. Version-keyed, RLS-aware result cache
    // (CONCEPT:MEDULLA-KG.coordination.distributed-cache-coherence × KG-2.231) keyed on the
    // plan bytes + the verified legs; a plan whose reads reduce to a dependency set (labels,
    // edge types, row visibility, the embedding generation — EH-393) is cached in the
    // dependency-scoped namespace
    // (CONCEPT:MEDULLA-KG.coordination.dependency-scoped-cache-invalidation, W1.6/P7) so it
    // survives writes disjoint from it. A plan whose legs read state outside the graph
    // version (the decision log, a foreign source without a fresh watermark — EH-400) is
    // never cached; a fresh foreign source's watermark joins the key.
    // MEDULLA-FEDERATED-QUERY-R039: a plan that reports its shortfall answers `RankedRows`
    // and is never cached.
    let report_shortfall = plan.report_shortfall;
    // The snapshot comes before the policies, so no row in it is newer than they are
    // (MEDULLA-FEDERATED-QUERY-R706.13), and after the stamp a kept answer is known by.
    #[cfg(feature = "result-cache")]
    let embeddings = core.dep_probe().embedding_generation();
    let (snap, version) = sql_read_snapshot(
        &core,
        #[cfg(feature = "security")]
        ctx.caller,
        #[cfg(feature = "security")]
        rls,
        #[cfg(feature = "security")]
        ctx.read_authority,
    );
    // MEDULLA-FEDERATED-QUERY-R706: the plan runs under the query policies of the tenant. A kept
    // answer says neither which policies it ran under nor that a shape judged it, so a read under
    // policies is neither served from the cache nor stored in it.
    let policies =
        match StatementPolicies::of(&core, ctx.read_authority, ctx.graph_name, ctx.caller) {
            Ok(policies) => policies,
            Err(refusal) => return Ok(Response::err(req_id, refusal)),
        };
    #[cfg(feature = "result-cache")]
    let key = match (foreign_execution.is_none()
        && foreign_executions.is_empty()
        && !report_shortfall
        && policies.is_none()
        && legs.cache_admissible())
    .then(|| unified_cache_payload(&plan, retrieval.as_ref()))
    .transpose()
    {
        Ok(bytes) => bytes.map(|bytes| {
            let hash = served_cache_hash(ctx, "unified", bytes, &legs);
            let stamp = embeddings;
            (hash, served_dependency_set(&plan, stamp, &snap))
        }),
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    #[cfg(not(feature = "result-cache"))]
    let _ = version;
    let scope = ReadScope::resolve(state, ctx.read_authority, ctx.graph_name).await;
    #[cfg(feature = "result-cache")]
    if let Some(response) =
        cached_served_response::<query_results::UnifiedQuery>(req_id, &core, ctx.graph_name, &key)
    {
        return Ok(scope.answer_kept(req_id, version, snap, &plan, response));
    }
    #[cfg(feature = "result-cache")]
    let until_ms = snap.kept_until_ms;
    // CONCEPT:MEDULLA-KG.query.served-vector-index-binding / served-text-index-binding — push the
    // vector kNN AND lexical legs down into the LIVE persistent indexes instead
    // of cloning/rebuilding them per request, via the shared off-lock runner.
    #[cfg(feature = "result-cache")]
    let started = std::time::Instant::now();
    // MEDULLA-FEDERATED-QUERY-R731: an interactive query runs within the node budget of the
    // knob `query.interactive_node_budget` and refuses `QUERY_BUDGET_EXCEEDED` past it.
    let max_nodes = usize::try_from(
        medulla_server_api_knob_config::knob_config::knobs().query_interactive_node_budget,
    )
    .unwrap_or(usize::MAX);
    if report_shortfall {
        let result = run_unified_off_lock_with(
            state,
            req_id,
            &core,
            UnifiedRead {
                snap,
                plan,
                legs,
                retrieval,
                policies,
            },
            &scope,
            move |plan, plan_ctx| {
                let bounded =
                    plan_ctx
                        .clone()
                        .with_budget(medulla_exec_incremental::budget::Budget {
                            max_interactive_nodes: Some(max_nodes),
                            ..plan_ctx.budget
                        });
                execute_ranked(plan, &bounded)
            },
        )
        .await;
        let response = served_response::<query_results::UnifiedQueryShortfall>(
            req_id,
            result,
            "UnifiedQuery",
            #[cfg(feature = "result-cache")]
            &core,
            #[cfg(feature = "result-cache")]
            None,
        );
        return Ok(scope.answered(req_id, response));
    }
    let result = run_unified_off_lock_with(
        state,
        req_id,
        &core,
        UnifiedRead {
            snap,
            plan,
            legs,
            retrieval,
            policies,
        },
        &scope,
        move |plan, plan_ctx| {
            let bounded = plan_ctx
                .clone()
                .with_budget(medulla_exec_incremental::budget::Budget {
                    max_interactive_nodes: Some(max_nodes),
                    ..plan_ctx.budget
                });
            execute_rows(plan, &bounded)
        },
    )
    .await;
    let response = served_response::<query_results::UnifiedQuery>(
        req_id,
        result,
        "UnifiedQuery",
        #[cfg(feature = "result-cache")]
        &core,
        #[cfg(feature = "result-cache")]
        key.map(|(hash, dep)| CacheSlot {
            hash,
            dep,
            version,
            until_ms,
            tenant: ctx.graph_name.to_string(),
            started,
        }),
    );
    Ok(scope.answered(req_id, response))
}

/// The caller's metastore sources for `hive()`: only the sources the verified caller owns or
/// holds a share grant for. Without the federation build no source can be registered, so no
/// scope is bound and a `hive()` call refuses.
#[cfg(all(feature = "query", feature = "federation"))]
async fn hive_scope(
    state: &Arc<RwLock<ServerState>>,
    authority: &medulla_server_api_knob_config::carrier::CarrierAuthority,
) -> Option<Arc<medulla_sql::sql::metastore_federation::HiveScope>> {
    use medulla_server_ops::api::query_txn::ForeignStateExt;
    let guard = state.read().await;
    let owned = guard
        .foreign_sources()
        .registry_for(authority, &guard.isolation);
    let registry = owned.registry();
    let specs: Vec<_> = registry
        .names()
        .into_iter()
        .filter_map(|name| registry.spec(&name).cloned().map(|spec| (name, spec)))
        .collect();
    let sources = medulla_server_ops::api::query_txn::hive_sources::OwnedHiveSources::from_specs(
        specs.iter().map(|(name, spec)| (name.as_str(), spec)),
        medulla_federation_engine::federation_ssrf::OutboundAllow::from_entries(
            guard.federation_allow.iter().cloned(),
        ),
    );
    Some(medulla_sql::sql::metastore_federation::HiveScope::new(
        Arc::new(sources),
    ))
}

#[cfg(all(feature = "query", not(feature = "federation")))]
async fn hive_scope(
    _state: &Arc<RwLock<ServerState>>,
    _authority: &medulla_server_api_knob_config::carrier::CarrierAuthority,
) -> Option<Arc<medulla_sql::sql::metastore_federation::HiveScope>> {
    None
}

/// Run one read statement against the tenant's authorized SQL catalog off the
/// async runtime, cancellable by the request's cancel token and timeout: the
/// execution both served SQL read paths (`handle_sql`, KnowledgeStream) share. The
/// caller's read-only relations (the decision record views, EH-066) join the catalog
/// when the statement can see them.
#[cfg(feature = "query")]
pub async fn catalog_sql_response(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    snap: Arc<medulla_graph_core::graph::GraphView>,
    authority: medulla_server_api_knob_config::carrier::CarrierAuthority,
    persist_dir: std::path::PathBuf,
    (statement, graph): (
        ReadStatement,
        medulla_server_auth::sql_catalog_acl::RequestGraph,
    ),
    shapes: Option<SqlShapeGate>,
) -> Response {
    // The catalog is told which table a governed read names; the read itself is run as judged
    // (MEDULLA-FEDERATED-QUERY-R706.13).
    let (query, governed) = match statement {
        ReadStatement::Text(query) => (query, None),
        ReadStatement::Governed(read) => {
            let table = read.table.replace('"', "\"\"");
            (format!("SELECT * FROM \"{table}\""), Some(read))
        }
    };
    // MEDULLA-TYPED-PACKS-R108.16: a statement that ranks assets gets the caller's usage counts
    // from the one usage store as the third argument of each `catalog_relevance` call.
    let query = if governed.is_none()
        && medulla_catalog_source_types::catalog_relevance::ranks_assets(&query)
    {
        let usage = medulla_server_api::catalog_usage::load_reads_index(
            state,
            &graph.name,
            Some(&authority),
        )
        .await
        .unwrap_or_default();
        let literal = medulla_catalog_source_types::catalog_relevance::usage_sql_literal(&usage);
        match medulla_catalog_source_types::catalog_relevance::inject_usage_argument(
            &query, &literal,
        ) {
            Ok(rewritten) => rewritten,
            Err(refusal) => return Response::err(req_id, refusal),
        }
    } else {
        query
    };
    let (read_only, system) = match medulla_server_ops::api::admin::decide_seam(state).await {
        Some(decide) => (
            decide.read_only_relations(state, &authority, &query).await,
            decide.system_relations(state, &authority).await,
        ),
        None => (None, None),
    };
    // MEDULLA-UNIFIED-DATA-PLANE-R038.4.3: the metastore sources this caller may name, built
    // from the caller's own registry, and the receipts their scans return as warnings.
    let hive = hive_scope(state, &authority).await;
    let hive_for_task = hive.clone();
    let cancel = medulla_sql::sql::CancellationToken::new();
    let _cancel_guard = crate::request_cancel::register(
        crate::request_cancel::Caller::of_carrier(&authority),
        req_id,
        cancel.clone(),
    );
    let timeout_task = crate::request_cancel::spawn_timeout(cancel.clone());
    let cancel_for_task = cancel.clone();
    let resp = match compute_off_lock(req_id, move || {
        // MEDULLA-FEDERATED-QUERY-R077.5: a `NEAREST` read probes its column's live generation
        // before the projection is built; any other statement has no probe.
        let nearest = match governed {
            None => super::sql_nearest::plan_nearest(&authority, &persist_dir, &query)?,
            Some(_) => None,
        };
        let authorized = medulla_server_auth::sql_catalog_acl::authorized_read_store_for_query(
            &authority,
            &persist_dir,
            &query,
            read_only.as_deref(),
            &graph,
            nearest.as_ref(),
        )?
        .with_system_relations(system);
        let store = authorized.store();
        let mut typed = match &governed {
            Some(read) => {
                medulla_sql::sql::exec_governed_read(&snap, store, read, &cancel_for_task)?
            }
            None => medulla_sql::sql::exec_sql_typed_with_tables_hive(
                &snap,
                store,
                &query,
                &cancel_for_task,
                hive_for_task,
            )?,
        };
        // MEDULLA-FEDERATED-QUERY-R706.12: the shape policies rewrite the result after the
        // read ran, over the caller's own view.
        if let Some(gate) = &shapes {
            apply_sql_shapes(&mut typed, gate, &snap)?;
        }
        Ok::<_, String>(typed)
    })
    .await
    {
        Ok(Ok(typed)) => typed_sql_response(
            req_id,
            typed,
            hive.as_ref()
                .map(|scope| scope.warnings())
                .unwrap_or_default(),
        ),
        Ok(Err(message)) => Response::err(req_id, sql_refusal(message)),
        Err(response) => response,
    };
    if let Some(task) = timeout_task {
        task.abort();
    }
    resp
}

#[cfg(all(test, feature = "query"))]
mod retrieval_request_tests {
    use super::unified_cache_payload;
    use medulla_index_types::retrieval_request::RetrievalRequest;
    use medulla_query_types::wire::{EntityPredicate, PredLiteral, RetrievalConstraints};
    use medulla_query_types::wire::{Op, Plan};
    use medulla_types_contract::contract::BoundedVec;

    fn request(kind: &str) -> RetrievalRequest {
        RetrievalRequest {
            constraints: Some(RetrievalConstraints {
                graph_revision: 0,
                entity_predicates: BoundedVec::new(vec![EntityPredicate::Eq {
                    property: "kind".into(),
                    value: PredLiteral::Str(kind.into()),
                }])
                .unwrap(),
                relationship_predicates: Default::default(),
            }),
            topic: None,
            modality: None,
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R040.1.7
    #[test]
    fn retrieval_request_salts_the_cache_key() {
        let plan = Plan::new(vec![Op::ScanAll {}]);
        let bare = unified_cache_payload(&plan, None).unwrap();
        let person = unified_cache_payload(&plan, Some(&request("person"))).unwrap();
        let company = unified_cache_payload(&plan, Some(&request("company"))).unwrap();
        // The served cache hash is a pure function of this payload and the verified legs,
        // so payloads that differ here never share a cached answer.
        assert_ne!(bare, person);
        assert_ne!(person, company);
        assert_eq!(
            person,
            unified_cache_payload(&plan, Some(&request("person"))).unwrap()
        );
    }
}
