#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving",
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
use std::sync::Arc;

#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving",
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
use medulla_capabilities::DurabilityDomain;

#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving",
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
use medulla_graph_core::graph::GraphCore;
#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving",
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
use medulla_isolation::isolation::AccessLevel;
use medulla_protocol_types::protocol::Method;
#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving",
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
use medulla_protocol_types_result_contract::support_04::Response;
#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving",
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
use medulla_protocol_types_result_contract::support_04::ResultPayload;
#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving",
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
use medulla_server_api::api::persistence::PersistenceBackend;
#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving",
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
use medulla_server_auth::access::check_graph_access;

use super::method_variant_name;
#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving",
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
use super::{
    advance_authoritative_manifest, commit_finalize, commit_prepare, commit_staged_replay_probe,
    commit_staged_with_receipt, consensus_apply_is_authorized, diff_and_serialize_staged_mutation,
    resolve_authoritative_base_snapshot, CommitFinalizeOptions, CommitPrep, DurableBatchAttempt,
    DurableBatchTarget, MutationCtx, MutationPlan, StagedMutation, StagedReceipt,
};

// Only the runtime-conditional entry point below commits a full mutation, so this
// import follows that function's feature gate, not the wider one above.
#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving"
))]
use super::commit_mutation;

/// The gateway entry point for a RUNTIME-CONDITIONAL method (CONCEPT:MEDULLA-P0-2, L11
/// rollout continued) -- one whose `medulla_capabilities::policy()` `mutates: true` is
/// a conservative UPPER BOUND (see the `RUNTIME_CONDITIONAL` divergence table in
/// `medulla-capabilities/tests/consistency.rs`) because the REAL answer depends on a
/// per-invocation field (a `writeback: bool`, or a parsed query) that a static
/// per-variant table cannot see. `mutates_now` is that resolved, per-call truth,
/// decided by the CALLER (the gateway match arm) from the request's own field --
/// never re-derived here, and never a second classifier: this function still
/// drives everything through the SAME `plan` (sourced from `policy()`) on the
/// `mutates_now == true` branch.
///
/// - `mutates_now == true`: identical to [`commit_mutation`] -- full authz
///   (Write) + durability + audit + CDC + idempotency-replay, driven by `plan`.
/// - `mutates_now == false`: THIS INVOCATION is a plain read (the upper bound
///   didn't materialize), so it is treated as one: a Read-only ACL check (never
///   Write), `apply` runs, and NOTHING durable/audited/CDC-emitted/cached happens
///   -- exactly what a method never in [`GATEWAY_ROUTED`] does for an ordinary
///   read. This is what keeps a `writeback: false` call from being incorrectly
///   gated behind Write access or persisted as a phantom mutation (the bug this
///   whole function exists to prevent -- see the module docs' RUNTIME_CONDITIONAL
///   discussion).
#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving"
))]
pub async fn commit_conditional_mutation<F>(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
    mutates_now: bool,
    apply: F,
) -> Response
where
    F: FnOnce(&GraphCore) -> Result<ResultPayload, String>,
{
    if mutates_now {
        return commit_mutation(ctx, plan, method, apply).await;
    }
    // Read-only path: same ACL surface every other read-only graph method goes
    // through (`access::check_graph_access`), just Read instead of Write.
    if !consensus_apply_is_authorized() {
        if let Err(denied) = check_graph_access(
            ctx.isolation,
            ctx.caller,
            ctx.graph_name,
            ctx.graph_type,
            ctx.owner,
            ctx.importing,
            AccessLevel::Read,
        ) {
            return Response::err(ctx.req_id, denied);
        }
    }
    match apply(ctx.core) {
        Ok(payload) => Response::ok(ctx.req_id, payload),
        Err(e) => Response::err(ctx.req_id, e),
    }
}

/// The ASYNC-apply twin of [`commit_conditional_mutation`] (CONCEPT:MEDULLA-P0-2, L11):
/// for a routed method whose EXECUTION is itself `async` and needs more than a bare
/// `&GraphCore` — the query surface (`Sql`/`CypherQuery`/`GraphQl`, run on the
/// blocking pool via `medulla_h_query::query::try_handle`, needing `state`/`caller`/`rls`)
/// and the native RDF surface (`AddTriples`/`RemoveTriples`/`DropNamedGraph`, run
/// via `medulla_h_query::rdf::try_handle`; lossless multi-valued literals live inside the
/// staged graph image). The `apply` closure captures whatever
/// state it needs and returns the payload; the gateway wraps it with the IDENTICAL
/// authz / durability / audit / CDC / idempotency contract as the sync path (via the
/// shared [`commit_prepare`] / [`commit_finalize`]).
///
/// `mutates_now` is the resolved, per-call truth (never `policy()`'s conservative
/// upper bound): the RDF ops pass `true` (they always mutate), while the query ops
/// pass the SAME runtime parse `access::requires_write` already uses
/// (`sql_is_write` / `cypher_is_write` / `graphql_is_mutation`) — so a `SELECT` /
/// read-only Cypher / GraphQL `query` is a Read-authz passthrough with NO
/// durability/audit/CDC, while a SQL write / Cypher `CREATE|SET|DELETE` / GraphQL
/// `mutation` goes through the full Write-authz commit.
#[cfg(any(
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
pub async fn commit_conditional_mutation_async<F, Fut>(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
    mutates_now: bool,
    apply: F,
) -> Response
where
    F: FnOnce(Arc<GraphCore>) -> Fut,
    Fut: std::future::Future<Output = Result<ResultPayload, String>>,
{
    let response =
        commit_conditional_mutation_async_inner(ctx, plan, method, mutates_now, apply).await;
    if mutates_now {
        advance_authoritative_manifest(ctx, plan, &response);
    }
    response
}

#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving",
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
pub(super) async fn commit_conditional_mutation_async_inner<F, Fut>(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
    mutates_now: bool,
    apply: F,
) -> Response
where
    F: FnOnce(Arc<GraphCore>) -> Fut,
    Fut: std::future::Future<Output = Result<ResultPayload, String>>,
{
    if !mutates_now {
        return commit_conditional_read_only(ctx, apply).await;
    }

    // Mutating path: stage against a complete authoritative image. Query/RDF
    // handlers never receive the live serving core, so an execution or durable
    // commit failure cannot leak a partial mutation into RAM.
    let _mutation_guard =
        medulla_server_api_knob_config::routed_write_coalescer::lock_graph(ctx.graph_name).await;
    let prep = match commit_prepare(ctx, plan, method) {
        Ok(p) => p,
        Err(short_circuit) => return *short_circuit,
    };
    if let Err(refusal) = medulla_graph_core::unreadable::refuse_commit() {
        return Response::err(ctx.req_id, refusal);
    }
    if matches!(plan.durability_domain, DurabilityDomain::None) {
        let response = match apply(Arc::clone(ctx.core)).await {
            Ok(payload) => Response::ok(ctx.req_id, payload),
            Err(error) => Response::err(ctx.req_id, error),
        };
        return commit_finalize(
            ctx,
            plan,
            method,
            response,
            prep,
            CommitFinalizeOptions {
                preserve_node_indexes: false,
                committed_version: None,
            },
        );
    }
    let Some(persistence) = ctx.persistence else {
        return Response::err(
            ctx.req_id,
            "authoritative MutationBatch commit requires a persistence backend",
        );
    };

    let fname = medulla_kernel::persist::sanitize(ctx.graph_name);
    let batch_id = medulla_server_api::batch_compile::opaque_idempotency_key_for_context(
        "rpc-async",
        ctx.tenant_scope,
        ctx.graph_name,
        ctx.caller,
        ctx.idempotency_key,
    );
    if let Some(response) =
        commit_conditional_replay_check(ctx, plan, method, persistence, &fname, &batch_id, &prep)
            .await
    {
        return response;
    }

    let created_at_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    match commit_conditional_stage_and_diff(ctx, method, persistence, &fname, apply).await {
        Ok(staged) => {
            commit_conditional_commit_staged(
                ctx,
                plan,
                method,
                DurableBatchAttempt {
                    target: DurableBatchTarget {
                        persistence,
                        fname: &fname,
                        batch_id: &batch_id,
                    },
                    created_at_ms,
                },
                prep,
                staged,
            )
            .await
        }
        Err(response) => response,
    }
}

/// The `!mutates_now` arm of [`commit_conditional_mutation_async_inner`]: Read-ACL
/// only, apply, and NOTHING durable/audited/CDC-emitted/cached — exactly what any
/// non-mutating graph read does.
#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving",
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
pub(super) async fn commit_conditional_read_only<F, Fut>(
    ctx: &MutationCtx<'_>,
    apply: F,
) -> Response
where
    F: FnOnce(Arc<GraphCore>) -> Fut,
    Fut: std::future::Future<Output = Result<ResultPayload, String>>,
{
    if !consensus_apply_is_authorized() {
        if let Err(denied) = check_graph_access(
            ctx.isolation,
            ctx.caller,
            ctx.graph_name,
            ctx.graph_type,
            ctx.owner,
            ctx.importing,
            AccessLevel::Read,
        ) {
            return Response::err(ctx.req_id, denied);
        }
    }
    match apply(Arc::clone(ctx.core)).await {
        Ok(payload) => Response::ok(ctx.req_id, payload),
        Err(e) => Response::err(ctx.req_id, e),
    }
}

/// The replay-repair check of [`commit_conditional_mutation_async_inner`]'s durable
/// path — the async-apply twin of [`commit_mutation_body_replay_check`]. `Some(
/// response)` is the caller's immediate return; `None` means no prior committed
/// batch exists.
#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving",
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
pub(super) async fn commit_conditional_replay_check(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
    persistence: &Arc<dyn PersistenceBackend>,
    fname: &str,
    batch_id: &str,
    prep: &CommitPrep,
) -> Option<Response> {
    let default_surface = if is_rdf_gateway_method(method) {
        medulla_mutation_types::mutation_scope::MutationSurface::Rdf
    } else {
        medulla_mutation_types::mutation_scope::MutationSurface::Query
    };
    commit_staged_replay_probe(
        ctx,
        plan,
        vec![method.clone()],
        default_surface,
        DurableBatchTarget {
            persistence,
            fname,
            batch_id,
        },
        prep,
    )
    .await
}

/// The staged apply + diff half of [`commit_conditional_mutation_async_inner`]'s
/// durable path — the async-apply twin of
/// [`super::commit_paths::commit_mutation_body_stage_and_diff`].
/// Query handlers never receive the live serving core, so an execution or durable
/// commit failure cannot leak a partial mutation into RAM.
#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving",
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
// Err carries the protocol Response verbatim; boxing ripples through callers (precedent: medulla-h-compute).
#[allow(clippy::result_large_err)]
pub(super) async fn commit_conditional_stage_and_diff<F, Fut>(
    ctx: &MutationCtx<'_>,
    method: &Method,
    persistence: &Arc<dyn PersistenceBackend>,
    fname: &str,
    apply: F,
) -> Result<StagedMutation, Response>
where
    F: FnOnce(Arc<GraphCore>) -> Fut,
    Fut: std::future::Future<Output = Result<ResultPayload, String>>,
{
    let rights = ctx.core.rights_mark();
    let (base_snapshot, source_version) =
        resolve_authoritative_base_snapshot(ctx, persistence, fname).await?;
    let base_snapshot_for_delta = base_snapshot.clone();
    let staged = match GraphCore::from_snapshot(base_snapshot, source_version) {
        Ok(staged) => Arc::new(staged),
        Err(error) => {
            return Err(Response::err(
                ctx.req_id,
                format!("graph staging failed: {error}"),
            ));
        }
    };
    let rows = super::row_write_guard::statement_rows(ctx, method, staged)
        .map_err(|error| Response::err(ctx.req_id, error))?;
    rows.core().carry_rights_mark(rights);
    let payload = match apply(Arc::clone(rows.core())).await {
        Ok(payload) => payload,
        Err(error) => return Err(Response::err(ctx.req_id, error)),
    };
    medulla_graph_core::unreadable::refuse_commit()
        .map_err(|refusal| Response::err(ctx.req_id, refusal))?;
    // X5-enforce, native writes (W4.13, CONCEPT:MEDULLA-KG.ontology.rdf-update-guard): this
    // is the path `CypherQuery` writes actually take (see the doc comment above) —
    // the RDF surface routed here (AddTriples/RemoveTriples/DropNamedGraph) already
    // enforces via `check_before_write` inside its own handler before the staged
    // mutation lands, so this call is a fast no-op for those (no diff to find);
    // for a native Cypher write it is the ONLY enforcement point.
    // The statement's own rows are checked, so a refusal names nothing it could not read.
    #[cfg(feature = "shacl")]
    if medulla_server_api::icv_guard::native_write_gate_enabled() {
        let before = rows
            .before(ctx.core)
            .map_err(|error| Response::err(ctx.req_id, error))?;
        if let Err(rejection) =
            medulla_server_api::icv_guard::check_native_write(ctx.graph_name, &before, rows.core())
        {
            return Err(Response::err(
                ctx.req_id,
                format!("mutation rejected by integrity policy: {rejection}"),
            ));
        }
        rows.keep_log(&before);
    }
    let staged = super::row_write_guard::judged_as_what_it_keeps(method, || rows.settle())
        .map_err(|error| Response::err(ctx.req_id, error))?;
    // MEDULLA-IDENTITY-R760.6, staged residual: this is the path `CypherQuery` writes
    // actually take, so a Cypher-created node never meets the method stamp — stamp what
    // the write creates here, before the image is diffed. The created set is
    // `staged − base`: a base node is never retro-stamped, and a create naming a
    // foreign owner or tenant is refused here, where the method guards never meet it.
    let base_ids: std::collections::HashSet<String> = base_snapshot_for_delta
        .nodes
        .iter()
        .map(|(node_id, _)| node_id.clone())
        .collect();
    medulla_server_api_knob_config::mutation_batch::node_stamp::stamp_staged_nodes_keeping(
        &staged,
        &base_ids,
        &medulla_server_api_knob_config::mutation_batch::node_stamp::NodeWriter {
            principal: ctx.caller,
            tenant: ctx.tenant_scope,
            owner: super::row_write_guard::staged_owner(ctx, method),
        },
        super::row_write_guard::results_of(ctx, method).as_deref(),
        super::row_write_guard::keeps_named_owners(ctx, method),
    )
    .map_err(|error| Response::err(ctx.req_id, error))?;
    let staged_snapshot = staged.snapshot();
    let (row_delta, state_msgpack) =
        diff_and_serialize_staged_mutation(ctx, method, &base_snapshot_for_delta, &staged_snapshot)
            .map_err(|response| *response)?;
    Ok(StagedMutation {
        payload,
        row_delta,
        state_msgpack,
        source_version,
    })
}

/// The durable-commit + publish half of
/// [`commit_conditional_mutation_async_inner`]'s durable path — the async-apply
/// twin of [`commit_mutation_body_commit_staged`]. The default mutation surface
/// (RDF vs Query) is derived from `method` since this gateway serves both.
#[cfg(any(
    feature = "mining",
    feature = "graphlearn",
    feature = "ml-pipeline",
    feature = "modality-serving",
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf"
))]
pub(super) async fn commit_conditional_commit_staged(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
    attempt: DurableBatchAttempt<'_>,
    prep: CommitPrep,
    staged: StagedMutation,
) -> Response {
    let surface = if is_rdf_gateway_method(method) {
        medulla_mutation_types::mutation_scope::MutationSurface::Rdf
    } else {
        medulla_mutation_types::mutation_scope::MutationSurface::Query
    };
    commit_staged_with_receipt(
        ctx,
        plan,
        method,
        attempt,
        prep,
        staged,
        StagedReceipt {
            surface,
            methods: vec![method.clone()],
        },
    )
    .await
}

/// Is `m` one of the query-surface gateway methods routed via
/// [`commit_conditional_mutation_async`] at the query dispatch site (they need
/// `state`/`rls` the graph-ops `try_handle_gateway` entry point does not carry)?
/// Part of [`GATEWAY_ROUTED`], but handed back by `try_handle_gateway` so it reaches
/// its dedicated wrap in `dispatch.rs`.
pub fn is_query_gateway_method(m: &Method) -> bool {
    matches!(
        method_variant_name(m),
        "Sql"
            | "CypherQuery"
            | "GraphQl"
            | "LiveArtifactPut"
            | "LiveArtifactRefresh"
            | "StoredQueryPut"
            | "ApproveEntityLink"
            | "EncodeDocument"
            | "StoredQueryCall"
            | "StoredQueryRetire"
    )
}

/// SQL table/catalog writes and GraphQL cross-modal operations own native domain
/// coordinators. Their commit points now include universal MutationBatch status,
/// fences, idempotency and outbox, but they must not also be wrapped in a second
/// graph-snapshot batch. Ordinary graph SQL/GraphQL mutations still return `false`
/// and use the universal staged gateway.
#[cfg(any(feature = "query", feature = "cypher", feature = "graphql"))]
pub fn is_query_native_coordinator(m: &Method) -> bool {
    #[cfg(feature = "query")]
    if let Method::Sql { query, .. } = m {
        use medulla_sql_lang::sql::classify::StatementKind;
        return match medulla_sql_lang::sql::classify::classify(query) {
            Ok(
                StatementKind::InsertNodes(_)
                | StatementKind::InsertNodesSelect(_)
                | StatementKind::UpdateNodes(_)
                | StatementKind::UpdateNodesJoin(_)
                | StatementKind::DeleteNodes(_)
                | StatementKind::DeleteNodesJoin(_),
            ) => false,
            // User-table/catalog statements atomically commit their rows and
            // universal batch metadata inside TableStore. Running them against a
            // graph staging closure would introduce a second, unrelated authority.
            Ok(_) => true,
            Err(_) => false,
        };
    }
    #[cfg(feature = "graphql")]
    if let Method::GraphQl { query, .. } = m {
        return !matches!(
            medulla_graphql::classify_crossmodal(query),
            medulla_graphql::CrossModalRoute::NotCrossModal
        );
    }
    let _ = m;
    false
}

/// Is `m` one of the native-RDF gateway methods routed via
/// [`commit_conditional_mutation_async`] at the rdf dispatch site (their durable
/// write carries the lossless RDF dataset in the staged graph image)? Part of
/// [`GATEWAY_ROUTED`]; handed back by `try_handle_gateway` for the same reason as
/// [`is_query_gateway_method`].
pub fn is_rdf_gateway_method(m: &Method) -> bool {
    matches!(
        method_variant_name(m),
        "AddTriples" | "RemoveTriples" | "DropNamedGraph"
    )
}
