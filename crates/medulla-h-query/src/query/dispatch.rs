#[cfg(feature = "query")]
use super::live_artifact::{dispatch_live_artifact, is_live_artifact_method};
#[cfg(feature = "query")]
use super::uql_statement::handle_uql;
use super::*;
use medulla_server_api::api::reentry::TryHandleContext;
#[cfg(feature = "query")]
use {
    medulla_h_query_read::query::argument_map::dispatch_argument_map,
    medulla_h_query_read::query::argument_map::is_argument_map_method,
};

#[cfg(feature = "query")]
mod edge_index;

pub fn try_handle<'a>(
    state: &'a Arc<RwLock<ServerState>>,
    ctx: TryHandleContext<'a>,
    core: Arc<GraphCore>,
    method: Method,
    #[cfg(feature = "security")] rls: &'a Arc<medulla_isolation::isolation::IsolationLayer>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Response, Method>> + Send + 'a>> {
    Box::pin(try_handle_inner(
        state,
        ctx,
        core,
        method,
        #[cfg(feature = "security")]
        rls,
    ))
}

async fn try_handle_inner(
    state: &Arc<RwLock<ServerState>>,
    ctx: TryHandleContext<'_>,
    core: Arc<GraphCore>,
    method: Method,
    #[cfg(feature = "security")] rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
) -> Result<Response, Method> {
    let TryHandleContext {
        req_id,
        graph_name,
        read_authority,
        caller,
    } = ctx;
    #[cfg(not(feature = "security"))]
    let _ = caller;
    // `state` is consumed only by the `query`-gated in-txn cross-modal RYOW arms
    // (CONCEPT:MEDULLA-KG.query.txn-cross-modal-ryow — TxnUnifiedQuery{,Text}); keep it referenced in a
    // cypher/graphql-only build (no `query`) so no dead-param warning fires.
    #[cfg(not(feature = "query"))]
    let _ = (state, read_authority);
    // `graph_name` is consumed only by the `graphql`-gated cross-modal durable commit
    // (CONCEPT:MEDULLA-KG.query.facade-reconcile-hook); keep it referenced in a query/cypher-only build so no dead-param
    // warning fires.
    #[cfg(not(feature = "graphql"))]
    let _ = graph_name;
    // MEDULLA-IDENTITY-R944: these handlers read the rows of their core as the caller's own.
    let core = match read_authority {
        Some(authority) if reads_the_callers_copy(&method) => authority.project_core(&core),
        _ => core,
    };
    let hctx = QueryHandlerCtx {
        state,
        req_id,
        graph_name,
        read_authority,
        caller,
        now_secs: medulla_kernel::kernel::dispatch_support::authoritative_now_ms() as f64 / 1_000.0,
        core: &core,
        #[cfg(feature = "security")]
        rls,
    };

    // MEDULLA-FEDERATED-QUERY-R745: one `query` observer event per answered query method.
    let call = super::observer_feed::QueryCall::of(&method);
    let answered = dispatch_query_family(&hctx, method).await;
    if let (Some(call), Ok(response), Some(authority)) = (call, &answered, read_authority) {
        if let Some(carrier) = authority.carrier() {
            let feed = state.read().await.observer_feed.clone();
            super::observer_feed::emit_query_event(&feed, carrier.log_owner().0, &call, response);
        }
    }
    answered
}

/// The methods whose handlers read rows straight from their core, without a rule of their own. They
/// get the copy that holds only what the caller sees. Every other handler narrows its own snapshot
/// or judges each row it reads. A handler that runs a statement stays off this list: the statement
/// takes the query policies of the tenant from the whole graph, also those the caller does not see
/// (MEDULLA-FEDERATED-QUERY-R706.7).
fn reads_the_callers_copy(method: &Method) -> bool {
    matches!(
        method,
        Method::ContextCompile { .. }
            | Method::CorpusRetrieve { .. }
            | Method::EncodedDocumentSearch { .. }
            | Method::CodeContext { .. }
            | Method::CodeHealthSweep { .. }
            | Method::CodeNavigation { .. }
            | Method::Diagnose { .. }
    )
}

/// Route one query-surface method to its family's dispatcher.
async fn dispatch_query_family(
    hctx: &QueryHandlerCtx<'_>,
    method: Method,
) -> Result<Response, Method> {
    #[cfg(all(feature = "query", feature = "result-cache"))]
    if let Method::FreshnessFeed {
        after_version,
        limit,
        policy_after,
    } = method
    {
        let request = FeedRequest {
            after_version,
            limit,
            policy_after,
        };
        return Ok(handle_freshness_feed(hctx, request).await);
    }
    #[cfg(feature = "query")]
    let method = match edge_index::dispatch_edge_method(hctx, method).await {
        Ok(response) => return Ok(response),
        Err(method) => method,
    };
    // MEDULLA-UNIFIED-DATA-PLANE-R763.2: pure compute over the request's own SQL and catalog.
    #[cfg(feature = "query")]
    let method = match method {
        Method::ColumnLineage { op } => return Ok(handle_column_lineage(hctx, op).await),
        // MEDULLA-UNIFIED-DATA-PLANE-R764.8: reads the usage series of the caller's own scope.
        Method::CatalogUsage { asset, top_n } => {
            return Ok(medulla_h_query_read::query::catalog_search::handle_usage(
                hctx, asset, top_n,
            )
            .await)
        }
        // MEDULLA-UNIFIED-DATA-PLANE-R029.2: reads the baselined catalog of the caller's own source.
        Method::SchemaContext {
            source_id,
            schema,
            object,
            intent,
        } => return Ok(handle_schema_context(hctx, source_id, schema, object, intent).await),
        // MEDULLA-UNIFIED-DATA-PLANE-R701.3: scores the caller tenant's standard and asset nodes.
        Method::StandardsDrift { scope, standard } => {
            return Ok(handle_standards_drift(hctx, scope, standard))
        }
        // MEDULLA-ORCH-VOCAB-R820.1: cost, tokens and solved count per run group.
        Method::RunMetrics { request } => {
            return Ok(
                medulla_h_query_read_explain_handlers::query::run_metrics::handle_run_metrics(
                    hctx, *request,
                ),
            )
        }
        // MEDULLA-ORCH-VOCAB-R820.3: the engine's usage query limit, read from its knobs.
        Method::UsageLiveLimits => {
            return Ok(
                medulla_h_query_read_explain_handlers::query::run_metrics::handle_usage_live_limits(
                    hctx,
                ),
            )
        }
        // MEDULLA-INGEST-WORKER-R003.21: the stored body text of one node at a revision.
        Method::NodeBody { request } => {
            return Ok(medulla_h_query_read::query::node_body::handle_node_body(
                hctx, *request,
            ))
        }
        // MEDULLA-ORCH-VOCAB-R009.100: one page of the records correlated to a root run.
        Method::RunTraceExport { request } => return Ok(
            medulla_h_query_read_explain_handlers::query::run_trace_export::handle_run_trace_export(
                hctx, *request,
            ),
        ),
        other => other,
    };
    // MEDULLA-FEDERATED-QUERY-R702.3: one search-task synthesis over the caller's projected evidence.
    #[cfg(feature = "query")]
    let method = match method {
        Method::SynthesizeSearchTask { request } => {
            return Ok(handle_synthesize(hctx, *request).await)
        }
        other => other,
    };
    // MEDULLA-DECISION-ENGINE-R100.100.4: one context search over the caller's visible documents.
    #[cfg(feature = "query")]
    let method = match method {
        Method::RetrievalContextSearch { request } => {
            return Ok(handle_context_search(hctx, *request).await)
        }
        other => other,
    };
    // MEDULLA-DECISION-ENGINE-R144.3: indexless operations over the caller's visible documents.
    #[cfg(feature = "query")]
    let method = match method {
        Method::IndexlessRetrieve { request } => {
            return Ok(handle_indexless_retrieve(hctx, *request).await)
        }
        other => other,
    };
    // MEDULLA-FEDERATED-QUERY-R650.3: one bundle compile over the caller's projected core.
    #[cfg(feature = "query")]
    let method = match method {
        Method::ContextCompile { request } => {
            return Ok(handle_context_compile(hctx, *request).await)
        }
        other => other,
    };
    // MEDULLA-FEDERATED-QUERY-R081.11: one retrieval round over the caller's projected snapshot.
    #[cfg(feature = "query")]
    let method = match method {
        Method::RetrievalRound { request } => {
            return Ok(handle_retrieval_round(hctx, *request).await)
        }
        other => other,
    };
    // MEDULLA-FEDERATED-QUERY-R039.2.5: one search over the caller's encoded documents.
    #[cfg(feature = "query")]
    let method = match method {
        Method::EncodedDocumentSearch { request } => return Ok(
            medulla_h_query_read_explain_handlers::query::document_encoding::handle_encoded_search(
                hctx, *request,
            ),
        ),
        other => other,
    };
    // MEDULLA-UNIFIED-DATA-PLANE-R026.4.1: one projected-table read over the caller's graph.
    #[cfg(feature = "query")]
    let method =
        match method {
            Method::ProjectionRead { request } => return Ok(
                medulla_h_query_read_explain_handlers::query::projection::handle_projection_read(
                    hctx, *request,
                ),
            ),
            other => other,
        };
    // MEDULLA-DECISION-ENGINE-R100.100.4: one context search over the caller's visible documents.
    #[cfg(feature = "query")]
    let method = match method {
        Method::RetrievalContextSearch { request } => {
            return Ok(handle_context_search(hctx, *request).await)
        }
        other => other,
    };
    // MEDULLA-MEDIA-VOCAB-R001.102.3: the authorized relations among bookmark nodes.
    #[cfg(all(feature = "query", feature = "ann-redb"))]
    let method = match method {
        Method::BookmarkRelations { request } => {
            return Ok(super::bookmark_relations::handle_bookmark_relations(hctx, *request).await)
        }
        other => other,
    };
    #[cfg(all(feature = "query", not(feature = "ann-redb")))]
    let method = match method {
        Method::BookmarkRelations { .. } => {
            return Ok(Response::err(
                hctx.req_id,
                "Bookmark relations are not available in this build (requires `ann-redb`)",
            ))
        }
        other => other,
    };
    // MEDULLA-FEDERATED-QUERY-R654.3: code context and symptom diagnosis over the projected core.
    #[cfg(feature = "query")]
    let method = match method {
        Method::CodeContext { request } => return Ok(handle_code_context(hctx, *request).await),
        Method::CodeHealthSweep { request } => {
            return Ok(handle_code_health_sweep(hctx, *request).await)
        }
        Method::CodeNavigation { request } => {
            return Ok(handle_code_navigation(hctx, *request).await)
        }
        Method::Diagnose { request } => return Ok(handle_diagnose(hctx, *request).await),
        other => other,
    };
    // MEDULLA-FEDERATED-QUERY-R653.3: one corpus read over the caller's projected core.
    #[cfg(feature = "query")]
    let method = match method {
        Method::CorpusRetrieve { request } => {
            return Ok(handle_corpus_retrieve(hctx, *request).await)
        }
        other => other,
    };
    // MEDULLA-FEDERATED-QUERY-R081.103.3: viewport bins and selection resolve over the caller's series.
    #[cfg(feature = "query")]
    let method = match method {
        Method::ViewportQuery { request } => return Ok(handle_viewport_query(hctx, *request).await),
        Method::ResolveViewportSelection { request, token } => {
            return Ok(handle_resolve_viewport_selection(hctx, *request, token).await)
        }
        other => other,
    };
    // MEDULLA-SRC-AUTH-R004.6.1: which connected source is authoritative per class.
    #[cfg(all(feature = "query", feature = "federation", feature = "rdf"))]
    let method = match method {
        Method::SourceCoverage {
            classes,
            facets,
            hop_budget,
            needs_current_state,
        } => {
            return Ok(handle_source_coverage(
                hctx,
                classes,
                facets,
                hop_budget,
                needs_current_state,
            )
            .await)
        }
        other => other,
    };
    #[cfg(feature = "query")]
    if is_sql_query_method(&method) {
        return dispatch_sql_query(hctx, method).await;
    }
    #[cfg(feature = "query")]
    if is_live_artifact_method(&method) {
        return dispatch_live_artifact(hctx, method).await;
    }
    #[cfg(feature = "query")]
    if is_argument_map_method(&method) {
        return dispatch_argument_map(hctx, method).await;
    }
    #[cfg(feature = "query")]
    if is_explain_method(&method) {
        return dispatch_explain_method(hctx, method).await;
    }
    #[cfg(all(feature = "query", feature = "epistemic-tms"))]
    if is_epistemic_tms_method(&method) {
        return dispatch_epistemic_tms_method(hctx, method).await;
    }
    #[cfg(all(
        feature = "query",
        any(feature = "evidence-graph", feature = "epistemic-causal")
    ))]
    if is_evidence_causal_method(&method) {
        return dispatch_evidence_causal_method(hctx, method).await;
    }
    #[cfg(feature = "query")]
    if is_txn_query_method(&method) {
        return dispatch_txn_query_method(hctx, method).await;
    }
    #[cfg(any(feature = "nl-query", feature = "graphql", feature = "cypher"))]
    return dispatch_external_query_method(hctx, method).await;
    #[cfg(not(any(feature = "nl-query", feature = "graphql", feature = "cypher")))]
    Err(method)
}

#[cfg(feature = "query")]
fn is_sql_query_method(method: &Method) -> bool {
    matches!(
        method,
        Method::Sql { .. }
            | Method::UnifiedQuery { .. }
            | Method::Uql { .. }
            | Method::SchemaProjections { .. }
            | Method::StoredQueryPut { .. }
            | Method::ApproveEntityLink { .. }
            | Method::StoredQueryCall { .. }
            | Method::StoredQueryGet { .. }
            | Method::StoredQueryList { .. }
            | Method::StoredQueryRetire { .. }
            | Method::CatalogRead { .. }
            | Method::EncodeDocument { .. }
    )
}

#[cfg(feature = "query")]
async fn dispatch_sql_query(ctx: &QueryHandlerCtx<'_>, method: Method) -> Result<Response, Method> {
    // MEDULLA-UNIFIED-DATA-PLANE-R764.3.1: the assets are read off the verified method before it
    // is consumed; usage is recorded only after the server answered it successfully.
    let assets = medulla_h_query_read_explain_handlers::query::asset_usage::query_assets(&method);
    // MEDULLA-TYPED-PACKS-R108.8: the question digest, never the answer.
    let digest =
        medulla_h_query_read_explain_handlers::query::asset_usage::question_digest(&method);
    let result = run_sql_query(ctx, method).await;
    if let Ok(response) = &result {
        if medulla_h_query_read_explain_handlers::query::asset_usage::answered(response) {
            medulla_h_query_read_explain_handlers::query::asset_usage::record_query_usage(
                ctx, assets, digest,
            )
            .await;
        }
    }
    result
}

#[cfg(feature = "query")]
async fn run_sql_query(ctx: &QueryHandlerCtx<'_>, method: Method) -> Result<Response, Method> {
    match method {
        Method::Sql {
            query,
            params_msgpack,
        } => handle_sql(ctx, query, params_msgpack).await,
        Method::UnifiedQuery {
            plan,
            foreign_execution,
            foreign_executions,
            code_map,
            spec_report,
            latency_class,
            retrieval,
        } => {
            // MEDULLA-SDLC-R014.13: the report takes no other body, so it refuses first.
            if let Some(query) = spec_report {
                let alongside = code_map.is_some()
                    || retrieval.is_some()
                    || foreign_execution.is_some()
                    || !foreign_executions.is_empty();
                return Ok(medulla_h_query_read::query::spec_intelligence::serve(
                    ctx, &plan, &query, alongside,
                )
                .await);
            }
            if let Some(query) = code_map {
                return Ok(
                    medulla_h_query_read_explain_handlers::query::code_map::serve(
                        ctx, &plan, &query,
                    )
                    .await,
                );
            }
            handle_unified_query(
                ctx,
                plan,
                foreign_execution,
                foreign_executions,
                latency_class,
                retrieval.map(|request| *request),
            )
            .await
        }
        Method::Uql {
            text,
            params,
            prepare,
            foreign_executions,
            budget,
        } => handle_uql(ctx, text, params, prepare, foreign_executions, budget).await,
        // MEDULLA-FEDERATED-QUERY-R724: the scope-filtered boundary list.
        Method::SchemaProjections { op } => handle_schema_projections(ctx, op),
        // MEDULLA-UNIFIED-DATA-PLANE-R030.3: approving one entity link writes its owl:sameAs edge.
        Method::ApproveEntityLink { left, right } => Ok(
            medulla_h_query_read_explain_handlers::query::entity_link::handle_approve(
                ctx, left, right,
            ),
        ),
        // MEDULLA-FEDERATED-QUERY-R708.3: stored, versioned queries.
        other @ (Method::StoredQueryPut { .. }
        | Method::StoredQueryCall { .. }
        | Method::StoredQueryGet { .. }
        | Method::StoredQueryList { .. }
        | Method::StoredQueryRetire { .. }) => {
            super::stored_query::dispatch_stored_query(ctx, other).await
        }
        // MEDULLA-TYPED-PACKS-R108.17: browse, search and detail run the registered stored queries.
        Method::CatalogRead { op } => Ok(super::catalog_read::handle_catalog_read(ctx, *op).await),
        // MEDULLA-FEDERATED-QUERY-R039.2.5: one document encoded and published as a generation.
        Method::EncodeDocument {
            document_id,
            token_ids,
            text,
            policy,
        } => Ok(
            medulla_h_query_read_explain_handlers::query::document_encoding::handle_encode_document(
                ctx,
                document_id,
                token_ids,
                text,
                policy,
            ),
        ),
        other => Err(other),
    }
}

#[cfg(feature = "query")]
fn is_explain_method(method: &Method) -> bool {
    let core = matches!(
        method,
        Method::ExplainPlan { .. }
            | Method::ExplainProvenance { .. }
            | Method::ExplainProvenanceByIds { .. }
            | Method::ExplainPolicy { .. }
    );
    #[cfg(feature = "epistemic")]
    return core || matches!(method, Method::ExplainBelief { .. });
    #[cfg(not(feature = "epistemic"))]
    core
}

#[cfg(feature = "query")]
async fn dispatch_explain_method(
    ctx: &QueryHandlerCtx<'_>,
    method: Method,
) -> Result<Response, Method> {
    match method {
        Method::ExplainPlan { plan } => handle_explain_plan(ctx, plan).await,
        Method::ExplainProvenance { plan } => handle_explain_provenance(ctx, plan).await,
        Method::ExplainProvenanceByIds { ids } => handle_explain_provenance_by_ids(ctx, ids).await,
        Method::ExplainPolicy { plan } => handle_explain_policy(ctx, plan).await,
        #[cfg(feature = "epistemic-redaction")]
        Method::ExplainBelief {
            node_id,
            disclosure_level,
        } => handle_explain_belief(ctx, node_id, disclosure_level).await,
        #[cfg(all(feature = "epistemic", not(feature = "epistemic-redaction")))]
        Method::ExplainBelief {
            node_id,
            disclosure_level,
        } => handle_explain_belief(ctx, node_id, disclosure_level).await,
        other => Err(other),
    }
}

#[cfg(all(feature = "query", feature = "epistemic-tms"))]
fn is_epistemic_tms_method(method: &Method) -> bool {
    matches!(
        method,
        Method::EpistemicStatus { .. }
            | Method::WhatChanged { .. }
            | Method::RecomputeMaterialization { .. }
            | Method::MaterializationStatus { .. }
            | Method::StaleMaterializations
            | Method::ResolveConflict { .. }
    )
}

#[cfg(all(feature = "query", feature = "epistemic-tms"))]
async fn dispatch_epistemic_tms_method(
    ctx: &QueryHandlerCtx<'_>,
    method: Method,
) -> Result<Response, Method> {
    match method {
        #[cfg(feature = "epistemic-tms")]
        Method::EpistemicStatus { node_id } => handle_epistemic_status(ctx, node_id).await,
        #[cfg(feature = "epistemic-tms")]
        Method::WhatChanged { tx_from, tx_to } => handle_what_changed(ctx, tx_from, tx_to).await,
        #[cfg(feature = "epistemic-tms")]
        Method::RecomputeMaterialization {
            derived_id,
            expected_source_graph_version,
        } => handle_recompute_materialization(ctx, derived_id, expected_source_graph_version).await,
        #[cfg(feature = "epistemic-tms")]
        Method::MaterializationStatus { id } => handle_materialization_status(ctx, id).await,
        #[cfg(feature = "epistemic-tms")]
        Method::StaleMaterializations => handle_stale_materializations(ctx).await,
        #[cfg(feature = "epistemic-tms")]
        Method::ResolveConflict {
            node_ids,
            semantics,
        } => handle_resolve_conflict(ctx, node_ids, semantics).await,
        other => Err(other),
    }
}

#[cfg(all(
    feature = "query",
    any(feature = "evidence-graph", feature = "epistemic-causal")
))]
fn is_evidence_causal_method(method: &Method) -> bool {
    #[cfg(feature = "evidence-graph")]
    if matches!(method, Method::ExplainEvidence { .. }) {
        return true;
    }
    #[cfg(feature = "epistemic-causal")]
    if matches!(
        method,
        Method::CausalEstimate { .. }
            | Method::CausalVerify { .. }
            | Method::CausalCounterfactual { .. }
            | Method::RankByProvenance { .. }
    ) {
        return true;
    }
    false
}

#[cfg(all(
    feature = "query",
    any(feature = "evidence-graph", feature = "epistemic-causal")
))]
async fn dispatch_evidence_causal_method(
    ctx: &QueryHandlerCtx<'_>,
    method: Method,
) -> Result<Response, Method> {
    match method {
        #[cfg(all(feature = "evidence-graph", feature = "alignment"))]
        Method::ExplainEvidence { node_id } => handle_explain_evidence(ctx, node_id).await,
        #[cfg(all(feature = "evidence-graph", not(feature = "alignment")))]
        Method::ExplainEvidence { node_id } => handle_explain_evidence(ctx, node_id).await,
        #[cfg(feature = "epistemic-causal")]
        Method::CausalEstimate {
            variables,
            do_values,
            mode,
        } => handle_causal_estimate(ctx, variables, do_values, mode).await,
        #[cfg(feature = "epistemic-causal")]
        Method::CausalVerify {
            variables,
            observations,
        } => handle_causal_verify(ctx, variables, observations).await,
        #[cfg(feature = "epistemic-causal")]
        Method::CausalCounterfactual {
            variables,
            actual,
            do_values,
        } => handle_causal_counterfactual(ctx, variables, actual, do_values).await,
        #[cfg(feature = "epistemic-causal")]
        Method::RankByProvenance {
            candidates,
            weights,
        } => handle_rank_by_provenance(ctx, candidates, weights).await,
        other => Err(other),
    }
}

#[cfg(feature = "query")]
fn is_txn_query_method(method: &Method) -> bool {
    matches!(
        method,
        Method::TxnUnifiedQuery { .. } | Method::TxnUql { .. }
    )
}

#[cfg(feature = "query")]
async fn dispatch_txn_query_method(
    ctx: &QueryHandlerCtx<'_>,
    method: Method,
) -> Result<Response, Method> {
    match method {
        Method::TxnUnifiedQuery {
            txn_id,
            plan,
            latency_class,
        } => Ok(run_unified_overlaid::<query_results::TxnUnifiedQuery>(
            OverlaidTxn {
                state: ctx.state,
                req_id: ctx.req_id,
                txn_id: &txn_id,
                read_authority: ctx.read_authority,
            },
            plan,
            latency_class,
        )
        .await),
        Method::TxnUql {
            txn_id,
            text,
            params,
        } => handle_txn_uql(ctx, txn_id, text, params).await,
        other => Err(other),
    }
}

#[cfg(any(feature = "nl-query", feature = "graphql", feature = "cypher"))]
async fn dispatch_external_query_method(
    ctx: &QueryHandlerCtx<'_>,
    method: Method,
) -> Result<Response, Method> {
    match method {
        #[cfg(feature = "nl-query")]
        Method::NlQuery {
            text,
            graph,
            history,
            dialect,
            max_steps,
        } => handle_nl_query(ctx, text, graph, history, dialect, max_steps).await,
        #[cfg(feature = "nl-query")]
        Method::NlQueryExplain {
            text,
            graph,
            history,
        } => handle_nl_query_explain(ctx, text, graph, history).await,
        #[cfg(feature = "nl-query")]
        Method::NlQueryPlan {
            text,
            graph,
            history,
        } => handle_nl_query_plan_only(ctx, text, graph, history).await,
        #[cfg(feature = "graphql")]
        Method::GraphQl { query, variables } => handle_graphql(ctx, query, variables).await,
        #[cfg(feature = "cypher")]
        Method::CypherQuery { query, mode, view } => {
            handle_cypher_query(ctx, query, mode, view).await
        }
        other => Err(other),
    }
}

// ── Policy-lease-aware entry point (GRAPH-POLICY-LEASE-CONTRACT.md §6) ──────
//
// `KnowledgeStream`'s `execute_sql`/`execute_cross_modal` families
// (`medulla_server::handlers::knowledge_stream::families`) delegate their read here
// instead of the shared `try_handle` above, so that a lease-bearing call uses
// `lease.filter_view` as the SOLE row-visibility authority — never
// `rls.filter_view(caller, ..)` — exactly like `execute_graph`'s own
// `filtered_snapshot` comment requires for graph/vector reads. A closed,
// two-variant `PolicyAwareQuery` (R7) rather than the full `Method` +
// `Err(method)` fallthrough `try_handle` uses: a fallthrough would let a
// future `Method` variant silently inherit stream authorization without a
// compile-time decision to add lease-based filtering for it.
#[cfg(feature = "query")]
pub enum PolicyAwareQuery {
    Sql {
        query: String,
        params_msgpack: Vec<u8>,
    },
    /// One UQL pipeline answered as `[id, score|nil]` rows (the `cross_modal` family).
    CrossModal { text: String },
}

#[cfg(all(feature = "query", feature = "security"))]
pub fn try_handle_with_policy<'a>(
    state: &'a Arc<RwLock<ServerState>>,
    ctx: TryHandleContext<'a>,
    core: Arc<GraphCore>,
    query: PolicyAwareQuery,
    policy_lease: &'a Arc<medulla_isolation::isolation::PolicyDecisionLease>,
    rls: &'a Arc<medulla_isolation::isolation::IsolationLayer>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Response, String>> + Send + 'a>> {
    Box::pin(try_handle_with_policy_inner(
        state,
        ctx,
        core,
        query,
        policy_lease,
        rls,
    ))
}

/// A build without `security` has no `PolicyDecisionLease` to bind — and every
/// production caller of this function is itself gated `feature = "security"`
/// upstream (`KnowledgeStreamAuthority::validate_request_binding` denies
/// unconditionally without it, mod.rs). This arm exists purely so
/// `families.rs`'s call site — which references this function unconditionally,
/// only its trailing `policy_lease`/`rls` ARGUMENTS are `#[cfg]`-gated —
/// compiles in that configuration too; it is never reachable in practice.
#[cfg(all(feature = "query", not(feature = "security")))]
pub fn try_handle_with_policy<'a>(
    state: &'a Arc<RwLock<ServerState>>,
    ctx: TryHandleContext<'a>,
    core: Arc<GraphCore>,
    query: PolicyAwareQuery,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Response, String>> + Send + 'a>> {
    let _ = (state, ctx, core, query);
    Box::pin(async {
        Err("KnowledgeStream requires the security policy lease feature".to_string())
    })
}

#[cfg(all(feature = "query", feature = "security"))]
async fn try_handle_with_policy_inner(
    state: &Arc<RwLock<ServerState>>,
    ctx: TryHandleContext<'_>,
    core: Arc<GraphCore>,
    query: PolicyAwareQuery,
    policy_lease: &Arc<medulla_isolation::isolation::PolicyDecisionLease>,
    rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
) -> Result<Response, String> {
    let TryHandleContext {
        req_id,
        graph_name,
        read_authority,
        caller,
    } = ctx;
    // R6/§8 item 13's mint-time case has an execution-time analogue: a lease
    // was minted against a bound store, but this specific call's
    // `IsolationLayer` has none. Fail closed with the same generic message
    // `KnowledgeStreamAuthority::filter_view`/`validate_lease` already use
    // for exactly this condition (mod.rs).
    let store = rls
        .policy_store()
        .ok_or_else(|| "KnowledgeStream policy authority is unavailable".to_string())?;
    let lease_ctx = LeaseQueryCtx {
        state,
        req_id,
        graph_name,
        read_authority,
        caller,
        core: &core,
        policy_lease,
        store: store.as_ref(),
    };
    match query {
        PolicyAwareQuery::Sql {
            query,
            params_msgpack,
        } => handle_sql_with_lease(&lease_ctx, query, params_msgpack).await,
        PolicyAwareQuery::CrossModal { text } => {
            handle_cross_modal_with_lease(&lease_ctx, text).await
        }
    }
}

/// The fields `handle_sql_with_lease`/`handle_cross_modal_with_lease`
/// need beyond their own per-query payload, bundled so each stays under the
/// clippy argument-count ceiling — the same `QueryHandlerCtx`/
/// `FamilyExecutionCtx` bundling idiom this file and `families.rs` already
/// use for the same reason.
#[cfg(all(feature = "query", feature = "security"))]
struct LeaseQueryCtx<'a> {
    state: &'a Arc<RwLock<ServerState>>,
    req_id: u64,
    graph_name: &'a str,
    read_authority: Option<&'a GraphReadAuthority>,
    caller: &'a str,
    core: &'a Arc<GraphCore>,
    policy_lease: &'a Arc<medulla_isolation::isolation::PolicyDecisionLease>,
    store: &'a dyn medulla_isolation::rbac_persist::RbacPolicyStore,
}

/// Fresh, per-call row-visibility snapshot using the lease as the sole
/// filtering authority (contract §5/§6, `execute_graph`'s `filtered_snapshot`
/// comment). Deliberately bypasses BOTH `FilteredViewCache`
/// (`(actor, version)`-keyed, `crate::graph::GraphCore::cached_filtered_view`)
/// and `ResultCache` entirely — R2/§4's option (a) — rather than re-keying
/// them to fold in the lease's policy/identity digest: neither cache's key
/// includes anything RBAC-derived today (SEC-FINDING-RLS-VIEW-CACHE-STALENESS-20260902.md),
/// so a policy/identity mutation with no accompanying graph write leaves a
/// stale entry servable through EITHER cache indefinitely; always recomputing
/// `lease.filter_view` here closes that hole for this lease-bound path without
/// having to widen every probe/put call site `versioned_rls_snapshot`/
/// `rls_snapshot`/`ResultCache` use elsewhere in this file.
#[cfg(all(feature = "query", feature = "security"))]
fn lease_filtered_snapshot(
    core: &Arc<GraphCore>,
    lease: &Arc<medulla_isolation::isolation::PolicyDecisionLease>,
    store: &dyn medulla_isolation::rbac_persist::RbacPolicyStore,
) -> Result<(Arc<medulla_graph_core::graph::GraphView>, u64), String> {
    // `version` is read before the snapshot, the same "safe LOWER BOUND"
    // idiom `rls_snapshot`'s `not(result-cache)` branch documents above — a
    // concurrent write racing the two reads can only make `view` reflect
    // content NEWER than `version` claims, never older. This path never
    // stores the pair under `version` as a cache key (bypass, not reuse), so
    // the only consumer of `version` here is the SQL executor's node-batch
    // sub-cache key, a perf concern, not a correctness one.
    let version = core.version();
    let mut view = core.analysis_snapshot();
    lease
        .filter_view(store, &mut view)
        .map_err(|_| "KnowledgeStream policy decision lease is stale".to_string())?;
    Ok((Arc::new(view), version))
}

#[cfg(all(feature = "query", feature = "security"))]
async fn handle_sql_with_lease(
    ctx: &LeaseQueryCtx<'_>,
    query: String,
    params_msgpack: Vec<u8>,
) -> Result<Response, String> {
    let state = ctx.state;
    let req_id = ctx.req_id;
    let read_authority = ctx.read_authority;
    let core = ctx.core;
    let policy_lease = ctx.policy_lease;
    let store = ctx.store;
    bind_sql_text_embedder();
    // KnowledgeStream's policy-aware SQL surface is READ-ONLY by contract
    // (§2.1 — the lease only ever binds `AccessLevel::Read`).
    // `families::execute_sql` already rejects a write statement before this
    // is reached; reject again here so this function is safe to call on its
    // own, never a second, wider-scoped SQL entry point.
    if medulla_server_auth::access::sql_is_write(&query) {
        return Err("KnowledgeStream SQL accepts read-only statements".to_string());
    }
    // `params_msgpack` is unused on the read path, exactly like `handle_sql`'s
    // own read arm (it is only ever consumed by the write-classification arm
    // this function deliberately does not implement).
    let _ = params_msgpack;
    let Some(read_authority) = read_authority else {
        medulla_kernel::metrics::process().access_denied();
        return Err("ACCESS_DENIED: current signed tenant authority is required".to_string());
    };
    let Some(authority) = read_authority.carrier() else {
        medulla_kernel::metrics::process().access_denied();
        return Err("ACCESS_DENIED: current signed tenant authority is required".to_string());
    };
    let persist_dir = state.read().await.persist_dir.clone().ok_or_else(|| {
        "ENGINE_UNAVAILABLE: SQL error: tenant SQL catalog requires the configured persistence directory".to_string()
    })?;
    let (snap, graph_version) = lease_filtered_snapshot(core, policy_lease, store)?;
    // MEDULLA-IDENTITY-R023.3 / R610.3: the policy-aware SQL read is narrowed too.
    let read_scope = ReadScope::resolve(state, Some(read_authority), ctx.graph_name).await;
    let snap = match read_scope.narrow(req_id, graph_version, snap, &["n".to_owned()]) {
        Ok(snap) => snap,
        Err(refusal) => return Ok(refusal),
    };
    // MEDULLA-FEDERATED-QUERY-R706: the policies of the tenant hold for a stream as well.
    let governed = StatementPolicies::of(core, Some(read_authority), ctx.graph_name, ctx.caller)
        .and_then(|policies| match policies {
            Some(policies) => policies.govern_sql(
                &query,
                &medulla_server_auth::sql_tables::tenant_table_store(
                    authority.tenant_scope(),
                    std::path::Path::new(&persist_dir),
                )?,
            ),
            None => Ok((
                medulla_sql_lang::sql::governed_read::ReadStatement::Text(query),
                None,
            )),
        });
    let (query, gate) = match governed {
        Ok(governed) => governed,
        Err(refusal) => return Ok(Response::err(req_id, refusal)),
    };
    let evaluations = gate.as_ref().map(|gate| Arc::clone(&gate.log));
    let graph = medulla_server_auth::sql_catalog_acl::RequestGraph {
        name: ctx.graph_name.to_string(),
        core: Arc::clone(core),
    };
    let response = medulla_h_query_read_explain_handlers::query::sql_read::catalog_sql_response(
        state,
        req_id,
        snap,
        authority.clone(),
        std::path::PathBuf::from(persist_dir),
        (query, graph),
        gate,
    )
    .await;
    if let Err(code) = read_scope.audit_policy_log(req_id, evaluations.as_ref()) {
        return Ok(Response::err(req_id, code.as_str()));
    }
    // MEDULLA-IDENTITY-R023.5: the read ran, so its audit outcome is owed.
    Ok(match read_scope.close(response.error.is_none()) {
        Ok(()) => response,
        Err(code) => Response::err(req_id, code.as_str()),
    })
}

#[cfg(all(feature = "query", feature = "security"))]
async fn handle_cross_modal_with_lease(
    ctx: &LeaseQueryCtx<'_>,
    text: String,
) -> Result<Response, String> {
    let state = ctx.state;
    let req_id = ctx.req_id;
    let core = ctx.core;
    let policy_lease = ctx.policy_lease;
    let store = ctx.store;
    let plan = match parse_uql(req_id, &text) {
        Ok(plan) => plan,
        Err(refusal) => return Ok(refusal),
    };
    // Verified-carrier legs (tsdb scope + the caller's owner-scoped foreign registry, EH-373).
    let legs = ServedPlanLegs::resolve(
        state,
        ctx.graph_name,
        ctx.read_authority,
        &plan,
        None,
        &[],
        None,
    )
    .await?;
    let (snap, _version) = lease_filtered_snapshot(core, policy_lease, store)?;
    let scope = ReadScope::resolve(state, ctx.read_authority, ctx.graph_name).await;
    let policies = match StatementPolicies::of(core, ctx.read_authority, ctx.graph_name, ctx.caller)
    {
        Ok(policies) => policies,
        Err(refusal) => return Ok(Response::err(req_id, refusal)),
    };
    let read = UnifiedRead {
        snap,
        plan,
        legs,
        retrieval: None,
        policies,
    };
    let resp = match run_unified_off_lock(state, req_id, core, read, &scope).await {
        Ok(Ok(rows)) => result_response::<query_results::UnifiedQuery>(req_id, &rows),
        Ok(Err(msg)) => Response::err(
            req_id,
            medulla_protocol_types_result_contract::error_registry::classify_refusal(
                "INVALID_ARGUMENT",
                "UnifiedQuery error: ",
                &msg,
            ),
        ),
        Err(resp) => resp,
    };
    // MEDULLA-IDENTITY-R023.5: the read ran, so its audit outcome is owed.
    Ok(match scope.close(resp.error.is_none()) {
        Ok(()) => resp,
        Err(code) => Response::err(req_id, code.as_str()),
    })
}
