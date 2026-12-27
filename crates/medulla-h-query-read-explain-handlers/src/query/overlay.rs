use super::*;

/// Resolve an OPEN txn, build a snapshot OVERLAID with its staged write-set +
/// embeddings, and run a unified cross-modal plan over it with read-your-own-writes
/// (CONCEPT:MEDULLA-KG.query.txn-cross-modal-ryow). The overlay is built under the (brief) state read + per-txn
/// lock, then the CPU-heavy plan runs OFF-lock on the blocking pool — the same
/// off-lock idiom as `run_unified`. Not result-cached (staged writes don't bump
/// `version()`). The rows the caller may not read stay absent, also when the txn writes to
/// their ids ([`overlay_own_writes`](medulla_server_api_knob_config::read_scope::overlay_own_writes)).
#[cfg(feature = "query")]
/// The txn-resolution half of [`run_unified_overlaid`]: verify the txn exists and is
/// owned by the caller, then snapshot its target graph's complete committed base, which the
/// caller of this function narrows, plus its staged write-set/embeddings, holding only the cheap state read + per-txn
/// lock for the duration — everything returned is OWNED, so no lock is held across
/// the off-lock compute the caller runs next.
#[cfg(feature = "query")]
#[allow(clippy::type_complexity)]
pub async fn run_unified_overlaid_resolve_txn(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    txn_id: &str,
    read_authority: Option<&GraphReadAuthority>,
) -> Result<
    (
        medulla_graph_core::graph::GraphView,
        Vec<medulla_protocol_types::protocol::Method>,
        Vec<(String, Vec<f32>)>,
        Arc<GraphCore>,
        String,
    ),
    Response,
> {
    let s = state.read().await;
    let Some(entry) = s.open_txns.get(txn_id) else {
        return Err(Response::err(
            req_id,
            medulla_server_auth::access::TRANSACTION_NOT_OF_CALLER,
        ));
    };
    let guard = entry.value().lock();
    let Some(expected_owner) = read_authority
        .and_then(GraphReadAuthority::carrier)
        .map(medulla_server_api_knob_config::carrier::CarrierAuthority::owner_scope)
    else {
        medulla_kernel::metrics::process().access_denied();
        return Err(Response::err(
            req_id,
            "ACCESS_DENIED: transaction read requires verified owner authority",
        ));
    };
    if guard.agent != expected_owner {
        medulla_kernel::metrics::process().access_denied();
        return Err(Response::err(
            req_id,
            medulla_server_auth::access::TRANSACTION_NOT_OF_CALLER,
        ));
    }
    let Some(g) = s.registry.get(&guard.graph) else {
        return Err(Response::err(
            req_id,
            format!("Graph '{}' not found", guard.graph),
        ));
    };
    let core = g.core.clone();
    // Committed base snapshot (O(V+E) structural copy), taken at ONE point in time
    // so the cross-modal read is snapshot-isolated.
    let view = core.analysis_snapshot();
    Ok((
        view,
        guard.write_set.clone(),
        guard.vectors.clone(),
        core,
        guard.graph.clone(),
    ))
    // `guard` + `s` drop here — no lock held across the compute the caller runs next.
}

/// CONCEPT:MEDULLA-KG.query.txn-tsdb-read-your — the in-txn tsdb read-your-own-writes overlay of
/// [`run_unified_overlaid`]: seed a `StagedSeries` from the txn's OWN staged,
/// uncommitted `GraphTxnState.measurements` so an in-txn `Op::TsScan` sees its own
/// points (merged BEFORE the committed store), while an off-txn read (no overlay)
/// still sees committed only. `SeriesStore` is redb-file-backed with no in-memory
/// overlay, so this dep-free map is the RYOW source. Empty when the txn is gone by
/// the time this runs (best-effort, never an error).
#[cfg(all(feature = "query", feature = "tsdb"))]
pub async fn run_unified_overlaid_staged_series(
    state: &Arc<RwLock<ServerState>>,
    txn_id: &str,
) -> medulla_exec_incremental::exec::StagedSeries {
    let s = state.read().await;
    let mut staged = medulla_exec_incremental::exec::StagedSeries::new();
    let Some(entry) = s.open_txns.get(txn_id) else {
        return staged;
    };
    let guard = entry.value().lock();
    for m in &guard.measurements {
        let series = medulla_tsdb::store::SeriesKey::decode(&m.series)
            .map(|key| key.series)
            .unwrap_or_else(|| m.series.clone());
        staged.push_points(&series, m.points.iter().cloned());
    }
    staged
}

#[cfg(feature = "query")]
// The unified-overlaid query entry carries the full request context (txn, plan,
// latency class, read authority, caller) plus the cfg-gated RLS layer; splitting
// the parameter bundle would ripple every call site — precedent: try_handle_gateway's
// own too_many_arguments allow in medulla-h-graph-gateway.
#[allow(clippy::too_many_arguments)]
pub async fn run_unified_overlaid<M>(
    txn: OverlaidTxn<'_>,
    plan: medulla_query_types::wire::Plan,
    latency_class: medulla_query_types::wire::LatencyClass,
) -> Response
where
    M: MethodResult<Body = Vec<medulla_types::unified_row::UnifiedRow>, Encoding = encoding::Raw>,
    M::Encoding: EncodeRef<M::Body>,
{
    // MEDULLA-FEDERATED-QUERY-R731: an in-transaction plan is interactive by default, like the
    // served read: it runs no live reasoning and stays within the node budget of
    // `query.interactive_node_budget`. A caller-declared `analytical` class is honoured: the plan
    // runs under the analytical budget, as outside a transaction (no interactive node meter; the result-row and traversal bounds still apply).
    let max_nodes = usize::try_from(
        medulla_server_api_knob_config::knob_config::knobs().query_interactive_node_budget,
    )
    .unwrap_or(usize::MAX);
    let finish = move |plan: &medulla_query_types::wire::Plan,
                       plan_ctx: &medulla_exec_incremental::exec::PlanCtx| {
        let bounded = plan_ctx
            .clone()
            .with_budget(medulla_exec_incremental::budget::Budget {
                max_interactive_nodes: latency_class.is_interactive().then_some(max_nodes),
                ..plan_ctx.budget
            });
        execute_rows(plan, &bounded)
    };
    match run_unified_overlaid_with(txn, plan, finish).await {
        Ok(Ok(rows)) => result_response::<M>(txn.req_id, &rows),
        Ok(Err(msg)) => Response::err(txn.req_id, msg),
        Err(resp) => resp,
    }
}

/// The transaction a read overlays, and who reads it.
#[cfg(feature = "query")]
#[derive(Clone, Copy)]
pub struct OverlaidTxn<'a> {
    pub state: &'a Arc<RwLock<ServerState>>,
    pub req_id: u64,
    pub txn_id: &'a str,
    pub read_authority: Option<&'a GraphReadAuthority>,
}

/// [`run_unified_overlaid`] with a caller-chosen finisher over the fully bound, txn-
/// overlaid `PlanCtx` — `TxnUnifiedQuery` executes rows; `TxnUql` runs a whole UQL
/// statement (EH-434: one query-text surface, inside the transaction).
#[cfg(feature = "query")]
pub async fn run_unified_overlaid_with<T>(
    txn: OverlaidTxn<'_>,
    plan: medulla_query_types::wire::Plan,
    finish: impl FnOnce(
            &medulla_query_types::wire::Plan,
            &medulla_exec_incremental::exec::PlanCtx,
        ) -> Result<T, String>
        + Send
        + 'static,
) -> Result<Result<T, String>, Response>
where
    T: Send + 'static,
{
    let OverlaidTxn {
        state,
        req_id,
        txn_id,
        read_authority,
    } = txn;
    // Resolve the txn's target core + snapshot its staged write-set/embeddings while
    // holding only the cheap state read + per-txn lock; everything moved into the
    // off-lock closure is OWNED, so no lock is held across the compute.
    // `core` itself (an `Arc`) is threaded OUT of this block too — CONCEPT:MEDULLA-KG.query.served-vector-index-binding
    // / served-text-index-binding: the committed `SemanticStore`/text index are pushed
    // down via a guard taken INSIDE the off-lock closure below (not cloned here), so
    // `committed_semantic` is no longer materialized eagerly — see the closure.
    let (mut view, write_set, vectors, core, _tsdb_graph) =
        run_unified_overlaid_resolve_txn(state, req_id, txn_id, read_authority).await?;
    // MEDULLA-FEDERATED-QUERY-R769.1: the kept indexes hold the committed rows only.
    if let Some(what) = unindexed_leg(&plan.ops, &write_set) {
        let refusal = medulla_exec_incremental::exec::index_not_ready(
            what,
            "without the rows that this transaction has not committed",
        );
        return Err(Response::err(req_id, refusal));
    }
    #[cfg(feature = "tsdb")]
    let tsdb_scope = served_tsdb_scope(&plan, &_tsdb_graph, read_authority)
        .map_err(|denied| Response::err(req_id, denied))?;
    // RECONCILE (CONCEPT:MEDULLA-KG.query.native-time-series): the committed tsdb `SeriesStore` for `Op::TsScan`
    // fusion inside the txn, so an in-txn UQL reads COMMITTED series.
    #[cfg(feature = "tsdb")]
    let (tsdb, tsdb_tenant, tsdb_graph_scope) = bound_tsdb_leg(state, tsdb_scope).await;
    // CONCEPT:MEDULLA-KG.query.closure-backed-source — the CALLER'S owner-scoped foreign
    // registry (EH-373): an in-txn `FOREIGN "<name>"` / `Named` `ForeignScan` leg
    // resolves only sources the caller (tenant+principal) registered.
    #[cfg(feature = "federation")]
    let foreign = served_foreign_leg(state, &plan, read_authority, None, &[], None)
        .await
        .map(|leg| leg.registry)
        .map_err(|denied| Response::err(req_id, denied))?;
    // CONCEPT:MEDULLA-KG.query.txn-tsdb-read-your — the in-txn tsdb read-your-own-writes overlay: seed a `StagedSeries`
    // from the txn's OWN staged, uncommitted `GraphTxnState.measurements` so an in-txn
    // `Op::TsScan` sees its own points (merged BEFORE the committed store), while an
    // off-txn read (no overlay) still sees committed only. `SeriesStore` is redb-file-
    // backed with no in-memory overlay, so this dep-free map is the RYOW source.
    #[cfg(feature = "tsdb")]
    let staged_series = run_unified_overlaid_staged_series(state, txn_id).await;
    // CONCEPT:MEDULLA-KG.query.overlay-leg-rls-filter: the caller's row view holds for the committed
    // rows and for the staged ones laid over them.
    let narrow = |view: &mut medulla_graph_core::graph::GraphView| {
        if let Some(authority) = read_authority {
            authority.filter_view(view);
        }
    };
    medulla_server_api_knob_config::read_scope::overlay_own_writes(&mut view, narrow, |view| {
        overlay_write_set(view, &write_set)
    });
    compute_off_lock(req_id, move || {
        run_unified_with_staged_finish(
            plan,
            &view,
            (&core, &vectors),
            #[cfg(feature = "federation")]
            bound_registry(&foreign),
            #[cfg(feature = "tsdb")]
            TsdbLegBind {
                tsdb: tsdb.as_deref(),
                tsdb_tenant: tsdb_tenant.as_deref(),
                tsdb_graph: tsdb_graph_scope.as_deref(),
                staged_series: Some(&staged_series),
            },
            None,
            finish,
        )
    })
    .await
}

/// The index a stage of `ops` searches, when the transaction wrote a row that is not in it.
#[cfg(feature = "query")]
fn unindexed_leg(
    ops: &[medulla_query_types::wire::Op],
    write_set: &[Method],
) -> Option<&'static str> {
    let wrote = write_set.iter().any(|write| {
        matches!(
            write,
            Method::AddNode { .. } | Method::CompareAndSetNodeFields { .. }
        )
    });
    #[cfg(feature = "text")]
    if wrote && plan_needs_text(ops) {
        return Some("text index");
    }
    #[cfg(feature = "geo")]
    if wrote && plan_needs_spatial(ops) {
        return Some("spatial index");
    }
    let _ = (wrote, ops);
    None
}

/// Run `plan` over the staged view with core indexes, committed and staged
/// embeddings, and the caller's governed foreign and time-series legs bound.
/// With no staged embeddings, the committed store is searched through a guard.
/// The caller chooses the row projection through `finish`.
#[cfg(feature = "query")]
pub fn run_unified_with_staged_finish<T>(
    plan: medulla_query_types::wire::Plan,
    view: &medulla_graph_core::graph::GraphView,
    (core, staged): (&Arc<GraphCore>, &[(String, Vec<f32>)]),
    #[cfg(feature = "federation")] foreign: Option<
        &medulla_federation_engine::federation::ForeignSourceRegistry,
    >,
    #[cfg(feature = "tsdb")] tsdb_ctx: TsdbLegBind<'_>,
    retrieval: Option<&medulla_index_types::retrieval_request::RetrievalRequest>,
    finish: impl FnOnce(
        &medulla_query_types::wire::Plan,
        &medulla_exec_incremental::exec::PlanCtx,
    ) -> Result<T, String>,
) -> Result<T, String> {
    let indexes = CoreIndexes::open(core);
    let mut served = indexes.served(
        #[cfg(feature = "federation")]
        foreign,
    );
    // MEDULLA-FEDERATED-QUERY-R040.1.4: the revision a constraint pin is compared with
    // is the graph's version when the served indexes are opened.
    served.graph_revision = Some(core.version());
    if staged.is_empty() {
        let committed = core.semantic_store.read();
        return run_unified_with(
            plan,
            view,
            &committed,
            served,
            #[cfg(feature = "tsdb")]
            tsdb_ctx,
            retrieval,
            finish,
        );
    }
    let committed = core.semantic_store.read().clone();
    let semantic = medulla_semantic_index::semantic::semantic_overlay(committed, staged);
    run_unified_with(
        plan,
        view,
        &semantic,
        served,
        #[cfg(feature = "tsdb")]
        tsdb_ctx,
        retrieval,
        finish,
    )
}
