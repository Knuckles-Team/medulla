use super::*;
#[cfg(all(feature = "evidence-graph", feature = "alignment"))]
use medulla_server_blob::blob::BlobStateExt;

// ── EXPLAIN surfaces (CONCEPT:MEDULLA-KG.query.plan-dag, E5 phase 4) ──────────────
#[cfg(feature = "query")]
pub async fn handle_explain_plan(
    ctx: &QueryHandlerCtx<'_>,
    plan: medulla_query_types::wire::Plan,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    #[cfg(feature = "security")]
    let caller = ctx.caller;
    let core = ctx.core.clone();
    #[cfg(feature = "security")]
    let rls = ctx.rls;
    let snap = explain_snapshot(
        &core,
        #[cfg(feature = "security")]
        caller,
        #[cfg(feature = "security")]
        rls,
        #[cfg(feature = "security")]
        ctx.read_authority,
    );
    // L34: reuse the served `UnifiedQuery` idiom instead of a per-request
    // `SemanticStore` clone — move the cheap `Arc<GraphCore>` clone into the
    // off-lock closure and take the read guard THERE, on the blocking pool. This
    // diagnostic surface is low-traffic, but the fix costs nothing (same clone
    // count: an `Arc` clone instead of a whole-store clone) so there is no reason
    // to keep the heavier path.
    let core_for_ctx = core.clone();
    let resp = match compute_off_lock(req_id, move || {
        let semantic = core_for_ctx.semantic_store.read();
        explain_plan(plan, &snap, &semantic)
    })
    .await
    {
        Ok(Ok(result)) => result_response::<query_results::ExplainPlan>(req_id, &result),
        Ok(Err(msg)) => Response::err(
            req_id,
            medulla_protocol_types_result_contract::error_registry::classify_refusal(
                "INVALID_ARGUMENT",
                "ExplainPlan error: ",
                &msg,
            ),
        ),
        Err(resp) => resp,
    };
    Ok(resp)
}

#[cfg(feature = "query")]
pub async fn handle_explain_provenance(
    ctx: &QueryHandlerCtx<'_>,
    plan: medulla_query_types::wire::Plan,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    #[cfg(feature = "security")]
    let caller = ctx.caller;
    let core = ctx.core.clone();
    #[cfg(feature = "security")]
    let rls = ctx.rls;
    let snap = explain_snapshot(
        &core,
        #[cfg(feature = "security")]
        caller,
        #[cfg(feature = "security")]
        rls,
        #[cfg(feature = "security")]
        ctx.read_authority,
    );
    // L34: see `ExplainPlan` above — clone the cheap `Arc<GraphCore>` into the
    // closure and take the `SemanticStore` read guard inside it, instead of
    // cloning the whole store per request.
    let core_for_ctx = core.clone();
    let resp = match compute_off_lock(req_id, move || {
        let semantic = core_for_ctx.semantic_store.read();
        explain_provenance(req_id, plan, &snap, &semantic)
    })
    .await
    {
        Ok(Ok(result)) => result_response::<query_results::ExplainProvenance>(req_id, &result),
        Ok(Err(msg)) => Response::err(
            req_id,
            medulla_protocol_types_result_contract::error_registry::classify_refusal(
                "INVALID_ARGUMENT",
                "ExplainProvenance error: ",
                &msg,
            ),
        ),
        Err(resp) => resp,
    };
    Ok(resp)
}

// CONCEPT:MEDULLA-KB-CURRENCY — ID-seeded sibling of `ExplainProvenance`: same
// per-row epistemic wire shape, no `Op` plan needed.
#[cfg(feature = "query")]
pub async fn handle_explain_provenance_by_ids(
    ctx: &QueryHandlerCtx<'_>,
    ids: Vec<String>,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    #[cfg(feature = "security")]
    let caller = ctx.caller;
    let core = ctx.core.clone();
    #[cfg(feature = "security")]
    let rls = ctx.rls;
    let snap = explain_snapshot(
        &core,
        #[cfg(feature = "security")]
        caller,
        #[cfg(feature = "security")]
        rls,
        #[cfg(feature = "security")]
        ctx.read_authority,
    );
    let core_for_ctx = core.clone();
    let resp = match compute_off_lock(req_id, move || {
        let semantic = core_for_ctx.semantic_store.read();
        explain_provenance_by_ids(req_id, ids, &snap, &semantic)
    })
    .await
    {
        Ok(Ok(result)) => result_response::<query_results::ExplainProvenanceByIds>(req_id, &result),
        Ok(Err(msg)) => Response::err(
            req_id,
            medulla_protocol_types_result_contract::error_registry::classify_refusal(
                "INVALID_ARGUMENT",
                "ExplainProvenanceByIds error: ",
                &msg,
            ),
        ),
        Err(resp) => resp,
    };
    Ok(resp)
}

#[cfg(feature = "query")]
pub async fn handle_explain_policy(
    ctx: &QueryHandlerCtx<'_>,
    plan: medulla_query_types::wire::Plan,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    #[cfg(feature = "security")]
    let caller = ctx.caller;
    let core = ctx.core.clone();
    #[cfg(feature = "security")]
    let rls = ctx.rls;
    // BOTH the unfiltered snapshot and the caller's RLS-filtered one, so the
    // diagnostic can report exactly which rows the policy denied (reuses the
    // SAME `IsolationLayer::filter_view` every other read path applies).
    // Which rows a policy hid is told to the policy administrator only, and never for a row whose
    // markings the caller lacks: a hidden row that matches the plan tells its content
    // (MEDULLA-IDENTITY-R944).
    let administers_policy = ctx
        .read_authority
        .and_then(GraphReadAuthority::carrier)
        .is_some_and(|carrier| carrier.reads_schema_provenance());
    let full = administers_policy.then(|| {
        let mut full = core.analysis_snapshot();
        medulla_server_api_knob_config::row_sight::withhold_marked_rows(
            &mut full,
            &ctx.read_authority
                .map(|authority| authority.held_markings())
                .unwrap_or_default(),
        );
        full
    });
    let filtered = explain_snapshot(
        &core,
        #[cfg(feature = "security")]
        caller,
        #[cfg(feature = "security")]
        rls,
        #[cfg(feature = "security")]
        ctx.read_authority,
    );
    // L34: see `ExplainPlan` above — clone the cheap `Arc<GraphCore>` into the
    // closure and take the `SemanticStore` read guard inside it, instead of
    // cloning the whole store per request.
    let core_for_ctx = core.clone();
    let resp = match compute_off_lock(req_id, move || {
        let semantic = core_for_ctx.semantic_store.read();
        explain_policy(
            plan,
            full.as_ref().unwrap_or(&filtered),
            &filtered,
            &semantic,
        )
    })
    .await
    {
        Ok(Ok(result)) => result_response::<query_results::ExplainPolicy>(req_id, &result),
        Ok(Err(msg)) => Response::err(
            req_id,
            medulla_protocol_types_result_contract::error_registry::classify_refusal(
                "INVALID_ARGUMENT",
                "ExplainPolicy error: ",
                &msg,
            ),
        ),
        Err(resp) => resp,
    };
    Ok(resp)
}

// L51: redaction-aware arm. Handles BOTH `disclosure_level: None` (byte-for-
// byte the classic path below) AND `Some(_)` (routes through
// `medulla_epistemic::redact::explain_belief_redacted_capped` under the caller's
// own RLS actor). Mutually exclusive with the arm below via `cfg` — exactly
// one of the two is ever compiled for a given `Method::ExplainBelief` pattern.
#[cfg(feature = "epistemic-redaction")]
pub async fn handle_explain_belief(
    ctx: &QueryHandlerCtx<'_>,
    node_id: String,
    disclosure_level: Option<
        medulla_protocol_types_result_contract::support_02::DisclosureLevelWire,
    >,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    let caller = ctx.caller;
    let core = ctx.core.clone();
    #[cfg(feature = "security")]
    let rls = ctx.rls;
    // The rows of the caller, by every rule of a read (MEDULLA-IDENTITY-R944).
    let own = explain_snapshot(
        &core,
        #[cfg(feature = "security")]
        caller,
        #[cfg(feature = "security")]
        rls,
        #[cfg(feature = "security")]
        ctx.read_authority,
    );
    let resp = match disclosure_level {
        // The whole proof is read from the rows of the caller.
        None => match compute_off_lock(req_id, move || explain_belief(&node_id, &own)).await {
            Ok(result) => result_response::<query_results::ExplainBelief>(
                req_id,
                &medulla_protocol_types_result_contract::support_02::ExplainBeliefResponse::Classic(
                    result,
                ),
            ),
            Err(resp) => resp,
        },
        Some(cap) => {
            // The skeleton counts the premises the caller does not see and names none of them: only
            // the ids of the caller's own rows are told. The content of a marked row takes no part.
            let mut snap = core.analysis_snapshot();
            medulla_server_api_knob_config::row_sight::withhold_marked_rows(
                &mut snap,
                &ctx.read_authority
                    .map(|authority| authority.held_markings())
                    .unwrap_or_default(),
            );
            match compute_off_lock(req_id, move || {
                explain_belief_redacted_wire(&node_id, &snap, cap, &|id| {
                    own.node_map.contains_key(id)
                })
            })
            .await
            {
                Ok(result) => result_response::<query_results::ExplainBelief>(
                    req_id,
                    &medulla_protocol_types_result_contract::support_02::ExplainBeliefResponse::Redacted(result),
                ),
                Err(resp) => resp,
            }
        }
    };
    Ok(resp)
}

// Classic-only arm: compiled when `epistemic` is on but `epistemic-redaction`
// is off. `disclosure_level: Some(_)` gets an explicit error — never a silent
// fall-back to the un-redacted tree, which would leak exactly what redaction
// exists to hide.
#[cfg(all(feature = "epistemic", not(feature = "epistemic-redaction")))]
pub async fn handle_explain_belief(
    ctx: &QueryHandlerCtx<'_>,
    node_id: String,
    disclosure_level: Option<
        medulla_protocol_types_result_contract::support_02::DisclosureLevelWire,
    >,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    let core = ctx.core.clone();
    if disclosure_level.is_some() {
        return Ok(Response::err(
            req_id,
            "ExplainBelief.disclosure_level requires the epistemic-redaction \
                     feature, not enabled in this build"
                .to_string(),
        ));
    }
    let snap = explain_snapshot(
        &core,
        #[cfg(feature = "security")]
        ctx.caller,
        #[cfg(feature = "security")]
        ctx.rls,
        #[cfg(feature = "security")]
        ctx.read_authority,
    );
    let resp = match compute_off_lock(req_id, move || explain_belief(&node_id, &snap)).await {
        Ok(result) => result_response::<query_results::ExplainBelief>(
            req_id,
            &medulla_protocol_types_result_contract::support_02::ExplainBeliefResponse::Classic(
                result,
            ),
        ),
        Err(resp) => resp,
    };
    Ok(resp)
}

// L53 (EPI-P3-5): the acceptance capstone.
#[cfg(feature = "epistemic-tms")]
pub async fn handle_epistemic_status(
    ctx: &QueryHandlerCtx<'_>,
    node_id: String,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    let core = ctx.core.clone();
    let snap = explain_snapshot(
        &core,
        #[cfg(feature = "security")]
        ctx.caller,
        #[cfg(feature = "security")]
        ctx.rls,
        #[cfg(feature = "security")]
        ctx.read_authority,
    );
    let decisions = reputation_source(ctx).await;
    let resp = match compute_off_lock(req_id, move || {
        epistemic_status_wire(&node_id, &snap, decisions.as_deref())
    })
    .await
    {
        Ok(Ok(result)) => result_response::<query_results::EpistemicStatus>(req_id, &result),
        Ok(Err(msg)) => Response::err(
            req_id,
            medulla_protocol_types_result_contract::error_registry::classify_refusal(
                "INVALID_ARGUMENT",
                "EpistemicStatus error: ",
                &msg,
            ),
        ),
        Err(resp) => resp,
    };
    Ok(resp)
}

/// The caller's visible decision log for the readers of learned source reliability
/// (MEDULLA-DECISION-ENGINE-R118.1.2.3); `None` where the build has no decide handler or the
/// caller carries no verified tenant, and the reader then keeps the belief-graph prior.
#[cfg(feature = "epistemic")]
async fn reputation_source(
    ctx: &QueryHandlerCtx<'_>,
) -> Option<std::sync::Arc<dyn medulla_exec_incremental::exec::DecisionSource>> {
    #[cfg(feature = "decide")]
    {
        served_reputation_source(ctx.state, ctx.read_authority).await
    }
    #[cfg(not(feature = "decide"))]
    {
        let _ = ctx;
        None
    }
}

// L53 (EPI-P3-5): the one facet not subsumed by `EpistemicStatus` — a
// whole-graph bitemporal diff between two transaction times.
#[cfg(feature = "epistemic-tms")]
pub async fn handle_what_changed(
    ctx: &QueryHandlerCtx<'_>,
    tx_from: u64,
    tx_to: u64,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    let core = ctx.core.clone();
    let snap = explain_snapshot(
        &core,
        #[cfg(feature = "security")]
        ctx.caller,
        #[cfg(feature = "security")]
        ctx.rls,
        #[cfg(feature = "security")]
        ctx.read_authority,
    );
    let resp =
        match compute_off_lock(req_id, move || what_changed_wire(&snap, tx_from, tx_to)).await {
            Ok(result) => result_response::<query_results::WhatChanged>(req_id, &result),
            Err(resp) => resp,
        };
    Ok(resp)
}

// Fenced recompute/writeback against the durable per-graph projection. The
// graph snapshot supplies current provenance; request data cannot choose the
// dependency set or generator persisted by the projection.
#[cfg(feature = "epistemic-tms")]
pub async fn handle_recompute_materialization(
    ctx: &QueryHandlerCtx<'_>,
    derived_id: String,
    expected_source_graph_version: u64,
) -> Result<Response, Method> {
    let state = ctx.state;
    let req_id = ctx.req_id;
    let graph_name = ctx.graph_name;
    let caller = ctx.caller;
    // `caller` is consumed only by the `raft`-gated replicated-apply fast path
    // below; keep it referenced in a non-`raft` build so no dead-param warning
    // fires (mirrors the SAME convention `try_handle`'s own preamble already
    // used for `state`/`read_authority`/`graph_name` before this extraction).
    #[cfg(not(feature = "raft"))]
    let _ = caller;
    let core = ctx.core.clone();
    #[cfg(feature = "raft")]
    if medulla_kernel::kernel::dispatch_support::is_replicated_apply() {
        let method = Method::RecomputeMaterialization {
            derived_id: derived_id.clone(),
            expected_source_graph_version,
        };
        let persistence = state.read().await.persistence.clone();
        let Some(persistence) = persistence else {
            return Ok(Response::err(
                req_id,
                "reasoning recompute requires an authoritative MutationBatch backend",
            ));
        };
        let graph_fname = medulla_kernel::persist::sanitize(graph_name);
        let authoritative_graph_version =
            match medulla_server_api::batch_compile::read_authoritative_graph_version(
                &persistence,
                &graph_fname,
                &core,
            )
            .await
            {
                Ok(version) => version,
                Err(error) => return Ok(Response::err(req_id, error)),
            };
        if authoritative_graph_version != expected_source_graph_version {
            return Ok(Response::err(
                req_id,
                "STALE_RECOMPUTE_FENCE: authoritative graph version changed",
            ));
        }
        let Some(target_graph_version) = expected_source_graph_version.checked_add(1) else {
            return Ok(Response::err(
                req_id,
                "reasoning recompute graph version exhausted",
            ));
        };
        let result =
            medulla_protocol_types_result_contract::support_03::RecomputeMaterializationResult {
                id: medulla_epistemic::projection_identity(&derived_id),
                depends_on: Vec::new(),
                generating_activity: None,
                outcome:
                    medulla_protocol_types_result_contract::support_03::RECOMPUTE_QUEUED_STATUS
                        .to_string(),
                source_graph_version: target_graph_version,
                fence_epoch: 0,
                projection_pending: true,
            };
        let payload =
            match ResultPayload::of_ref::<query_results::RecomputeMaterialization>(&result) {
                Ok(payload) => payload,
                Err(error) => return Ok(Response::err(req_id, error)),
            };
        let batch_id = medulla_server_api::batch_compile::opaque_request_key(
            "reasoning-recompute",
            graph_name,
            req_id,
            &method,
        );
        if let Err(error) = medulla_server_mutation::mutation_batch::commit_internal_graph_methods(
            medulla_server_mutation::mutation_batch::InternalGraphCommitRequest::new(
                Some(&persistence),
                &core,
                medulla_server_mutation::mutation_batch::CommitOrigin {
                    request_id: req_id,
                    principal: Some(caller),
                },
                medulla_server_mutation::mutation_batch::CommitScope {
                    tenant: medulla_mutation_types::mutation_scope::RESERVED_SYSTEM_TENANT,
                    graph: graph_name,
                },
                &batch_id,
                vec![method],
                &payload,
            ),
        )
        .await
        {
            return Ok(Response::err(req_id, error));
        }
        return Ok(Response::ok(req_id, payload));
    }
    // The row is named by its id or by the identity the projection answers with. A row the caller
    // does not see answers like an absent one, whose id no graph holds (MEDULLA-IDENTITY-R944).
    let identity = medulla_epistemic::projection_identity(&derived_id);
    let narrowed = ctx
        .read_authority
        .is_some_and(GraphReadAuthority::row_level_security_active);
    let mut rows = match rows_of_identities(ctx, Some(&derived_id), [&identity]).await {
        Ok(rows) => rows,
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let derived_id = match rows.remove(&identity) {
        Some(row) => row,
        None if narrowed => "\0".to_string(),
        None => derived_id,
    };
    let authoritative_graph_version = core.version();
    let snap = core.analysis_snapshot();
    let owner = match projection_owner(state, graph_name).await {
        Ok(owner) => owner,
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let (materialization, fence_epoch) =
        match medulla_h_retrieve::reasoning_projection::recompute_materialization(
            owner,
            snap,
            authoritative_graph_version,
            &derived_id,
            expected_source_graph_version,
        )
        .await
        {
            Ok(value) => value,
            Err(error) => return Ok(Response::err(req_id, error)),
        };
    // The digest of a row id can be guessed, so only the caller's own dependencies are told.
    let refs = materialization.dependency_refs.iter();
    let refs = refs.chain(&materialization.generator_ref);
    let readable = match readable_identities(ctx, None, refs).await {
        Ok(readable) => readable,
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let result =
        medulla_protocol_types_result_contract::support_03::RecomputeMaterializationResult {
            id: materialization.materialization_ref,
            depends_on: materialization
                .dependency_refs
                .into_iter()
                .filter(|identity| readable.contains(identity))
                .collect(),
            generating_activity: materialization
                .generator_ref
                .filter(|identity| readable.contains(identity)),
            outcome: materialization.status.result_text().to_string(),
            source_graph_version: materialization.source_graph_version,
            fence_epoch,
            projection_pending: false,
        };
    Ok(result_response::<query_results::RecomputeMaterialization>(
        req_id, &result,
    ))
}

// Read-only status lookup on the durable per-graph projection.
#[cfg(feature = "epistemic-tms")]
pub async fn handle_materialization_status(
    ctx: &QueryHandlerCtx<'_>,
    id: String,
) -> Result<Response, Method> {
    let state = ctx.state;
    let req_id = ctx.req_id;
    let graph_name = ctx.graph_name;
    let owner = match projection_owner(state, graph_name).await {
        Ok(owner) => owner,
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let (status, source_graph_version) =
        match medulla_h_retrieve::reasoning_projection::materialization_status(owner, &id).await {
            Ok(value) => value,
            Err(error) => return Ok(Response::err(req_id, error)),
        };
    // A row the caller does not see answers like one without a materialization.
    let identity = medulla_epistemic::projection_identity(&id);
    let readable = match readable_identities(ctx, Some(&id), [&identity]).await {
        Ok(readable) => readable,
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let status = status.filter(|_| readable.contains(&identity));
    let result = medulla_protocol_types_result_contract::support_03::MaterializationStatusResult {
        outcome: status.map(|status| status.result_text().to_string()),
        source_graph_version,
    };
    Ok(result_response::<query_results::MaterializationStatus>(
        req_id, &result,
    ))
}

/// The rows the caller sees among those `identities` stand for, by identity. The projection keeps
/// digests of row ids and nothing that says whose a row is, so the rows of the graph are asked,
/// each by its digest and off the async workers. `named` is the id a request gave: it is looked up.
#[cfg(feature = "epistemic-tms")]
async fn rows_of_identities<'a>(
    ctx: &QueryHandlerCtx<'_>,
    named: Option<&str>,
    identities: impl IntoIterator<Item = &'a String>,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let mut asked: std::collections::BTreeSet<String> = identities.into_iter().cloned().collect();
    let mut rows = std::collections::BTreeMap::new();
    let (core, authority) = (ctx.core.clone(), ctx.read_authority.cloned());
    let sees = move |core: &medulla_graph_core::graph::GraphCore, id: &str| {
        authority
            .as_ref()
            .is_none_or(|authority| authority.row_exists(core, id))
    };
    if let Some(id) = named.filter(|id| core.has_node(id)) {
        let identity = medulla_epistemic::projection_identity(id);
        if asked.remove(&identity) && sees(&core, id) {
            rows.insert(identity, id.to_string());
        }
    }
    if asked.is_empty() {
        return Ok(rows);
    }
    medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        for id in core.node_ids() {
            let identity = medulla_epistemic::projection_identity(&id);
            if asked.contains(&identity) && sees(&core, &id) {
                asked.remove(&identity);
                rows.insert(identity, id);
                if asked.is_empty() {
                    break;
                }
            }
        }
        rows
    })
    .await
    .map_err(|error| format!("INTERNAL: the rows of a materialization were not read: {error}"))
}

/// Those of `identities` that belong to a row the caller sees. An identity without such a row,
/// also one whose row is gone, is left out (MEDULLA-IDENTITY-R944). A caller whose reads no row
/// rule narrows gets all of them.
#[cfg(feature = "epistemic-tms")]
async fn readable_identities<'a>(
    ctx: &QueryHandlerCtx<'_>,
    named: Option<&str>,
    identities: impl IntoIterator<Item = &'a String>,
) -> Result<std::collections::BTreeSet<String>, String> {
    let narrowed = ctx
        .read_authority
        .is_some_and(GraphReadAuthority::row_level_security_active);
    if narrowed {
        let rows = rows_of_identities(ctx, named, identities).await?;
        Ok(rows.into_keys().collect())
    } else {
        Ok(identities.into_iter().cloned().collect())
    }
}

/// Whose projection a read of `graph` takes: the graph that has the name now.
#[cfg(feature = "epistemic-tms")]
async fn projection_owner(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
) -> Result<medulla_h_retrieve::reasoning_projection::ImageOwner, String> {
    let state = state.read().await;
    medulla_h_retrieve::reasoning_projection::ImageOwner::of(
        state.persistence.as_ref(),
        state.persist_dir.as_deref(),
        graph,
    )
}

// Bulk "what's stale" read on the same durable per-graph projection.
#[cfg(feature = "epistemic-tms")]
pub async fn handle_stale_materializations(ctx: &QueryHandlerCtx<'_>) -> Result<Response, Method> {
    let state = ctx.state;
    let req_id = ctx.req_id;
    let graph_name = ctx.graph_name;
    let owner = match projection_owner(state, graph_name).await {
        Ok(owner) => owner,
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let (ids, source_graph_version) =
        match medulla_h_retrieve::reasoning_projection::stale_materializations(owner).await {
            Ok(value) => value,
            Err(error) => return Ok(Response::err(req_id, error)),
        };
    let ids = match readable_identities(ctx, None, &ids).await {
        Ok(readable) => readable.into_iter().collect(),
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let result = medulla_protocol_types_result_contract::support_03::StaleMaterializationsResult {
        ids,
        source_graph_version,
    };
    Ok(result_response::<query_results::StaleMaterializations>(
        req_id, &result,
    ))
}

// EPI-P3-7 (gap-fill): standalone Dung argumentation conflict resolution. A
// pure classification over a `BeliefGraph` snapshot — no writes. Gated
// `epistemic-tms` at the handler (same fallback convention as
// `EpistemicStatus`/`WhatChanged`). L-RLS-1 (RLS_ROUTED): `node_ids` are
// caller-supplied, and the grounded/preferred/stable extension is computed
// over the WHOLE argumentation graph before `node_ids` is partitioned against
// it — an RLS-invisible node's own status would otherwise be classified
// directly, and its attack/support edges would still shape OTHER (visible)
// nodes' computed status. `rls.filter_view` the snapshot first, the SAME
// idiom every other read arm in this file applies, so an invisible node (and
// its edges) never enters `BeliefGraph::from_graph_view` at all.
#[cfg(feature = "epistemic-tms")]
pub async fn handle_resolve_conflict(
    ctx: &QueryHandlerCtx<'_>,
    node_ids: Vec<String>,
    semantics: String,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    let caller = ctx.caller;
    let core = ctx.core.clone();
    #[cfg(feature = "security")]
    let rls = ctx.rls;
    #[cfg_attr(not(feature = "security"), allow(unused_mut))]
    let mut snap = core.analysis_snapshot();
    #[cfg(feature = "security")]
    medulla_server_api_knob_config::row_sight::narrow_view(
        ctx.read_authority,
        rls,
        caller,
        &mut snap,
    );
    let resp = match compute_off_lock(req_id, move || {
        resolve_conflict_wire(&node_ids, &semantics, &snap)
    })
    .await
    {
        Ok(Ok(result)) => result_response::<query_results::ResolveConflict>(req_id, &result),
        Ok(Err(msg)) => Response::err(
            req_id,
            medulla_protocol_types_result_contract::error_registry::classify_refusal(
                "INVALID_ARGUMENT",
                "ResolveConflict error: ",
                &msg,
            ),
        ),
        Err(resp) => resp,
    };
    Ok(resp)
}

// X-1 (CONCEPT:MEDULLA-X1): the multimodal-evidence citation resolver. Gated
// `evidence-graph` at the handler; the wire `Method` variant itself is gated
// only `epistemic` (see its doc comment), so a build with `epistemic` but not
// `evidence-graph` falls through to the not-built catch-all. SURPASS
// gap-closure ("unify the two evidence resolvers"): with `alignment` ALSO
// compiled in, resolve the configured blob store (if any) BEFORE entering
// the off-lock closure (needs `state.read().await`, not available inside a
// `spawn_blocking` closure) and thread it through so citations carry REAL
// resolved content, not just locus metadata. L-RLS-1 (RLS_ROUTED): `node_id`
// is caller-supplied and `evidence_citations` walks the graph's incoming
// support/attack edges transitively — an unfiltered snapshot would resolve
// (and return) an RLS-invisible evidence node's citation. `rls.filter_view`
// the snapshot first, the SAME idiom every other read arm in this file
// applies, so a hidden node (and the edges naming it) never enters
// `BeliefGraph::from_graph_view` at all.
#[cfg(all(feature = "evidence-graph", feature = "alignment"))]
pub async fn handle_explain_evidence(
    ctx: &QueryHandlerCtx<'_>,
    node_id: String,
) -> Result<Response, Method> {
    let state = ctx.state;
    let req_id = ctx.req_id;
    let caller = ctx.caller;
    let core = ctx.core.clone();
    #[cfg(feature = "security")]
    let rls = ctx.rls;
    #[cfg_attr(not(feature = "security"), allow(unused_mut))]
    let mut snap = core.analysis_snapshot();
    #[cfg(feature = "security")]
    medulla_server_api_knob_config::row_sight::narrow_view(
        ctx.read_authority,
        rls,
        caller,
        &mut snap,
    );
    let blob_store = state.read().await.blob_cursors().map(|b| b.store.clone());
    let resp = match compute_off_lock(req_id, move || {
        explain_evidence_wire(&node_id, &snap, blob_store)
    })
    .await
    {
        Ok(result) => result_response::<query_results::ExplainEvidence>(req_id, &result),
        Err(resp) => resp,
    };
    Ok(resp)
}

#[cfg(all(feature = "evidence-graph", not(feature = "alignment")))]
pub async fn handle_explain_evidence(
    ctx: &QueryHandlerCtx<'_>,
    node_id: String,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    let caller = ctx.caller;
    let core = ctx.core.clone();
    #[cfg(feature = "security")]
    let rls = ctx.rls;
    #[cfg_attr(not(feature = "security"), allow(unused_mut))]
    let mut snap = core.analysis_snapshot();
    #[cfg(feature = "security")]
    medulla_server_api_knob_config::row_sight::narrow_view(
        ctx.read_authority,
        rls,
        caller,
        &mut snap,
    );
    let resp = match compute_off_lock(req_id, move || explain_evidence_wire(&node_id, &snap)).await
    {
        Ok(result) => result_response::<query_results::ExplainEvidence>(req_id, &result),
        Err(resp) => resp,
    };
    Ok(resp)
}

// EPI-P3-3/P3-6: do-calculus intervention OR observational conditioning
// (selected by `mode`) over a request-carried SCM. A pure function over
// `variables`/`do_values`/`mode` — no graph snapshot needed. Gated
// `epistemic-causal` at the handler (same fallback convention as above).
#[cfg(feature = "epistemic-causal")]
pub async fn handle_causal_estimate(
    ctx: &QueryHandlerCtx<'_>,
    variables: Vec<medulla_protocol_types_result_contract::support_03::StructuralEquationWire>,
    do_values: std::collections::BTreeMap<String, f64>,
    mode: medulla_protocol_types_result_contract::support_03::CausalQueryModeWire,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    let resp = match compute_off_lock(req_id, move || {
        causal_estimate_wire(&variables, &do_values, mode)
    })
    .await
    {
        Ok(Ok(result)) => result_response::<query_results::CausalEstimate>(req_id, &result),
        Ok(Err(msg)) => Response::err(
            req_id,
            medulla_protocol_types_result_contract::error_registry::classify_refusal(
                "INVALID_ARGUMENT",
                "CausalEstimate error: ",
                &msg,
            ),
        ),
        Err(resp) => resp,
    };
    Ok(resp)
}

// MEDULLA-FEDERATED-QUERY-R608.3: verify a request-carried SCM against observed
// rows. A pure read of request inputs plus the `reasoning.causal_nrmse_max` knob;
// no graph snapshot, nothing written. Gated `epistemic-causal` at the handler.
#[cfg(feature = "epistemic-causal")]
pub async fn handle_causal_verify(
    ctx: &QueryHandlerCtx<'_>,
    variables: Vec<medulla_protocol_types_result_contract::support_03::StructuralEquationWire>,
    observations: Vec<std::collections::BTreeMap<String, f64>>,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    let nrmse_max = medulla_work_types::scheduler_config::reasoning_knobs().causal_nrmse_max;
    // MEDULLA-FEDERATED-QUERY-R608.5: the evidence counts of the fit ride the span.
    let span = tracing::info_span!(
        "medulla.reasoning.causal_verify",
        variables = variables.len(),
        observations = observations.len(),
        over_limit = tracing::field::Empty,
    );
    let resp = match compute_off_lock(req_id, move || {
        causal_verify_wire(&variables, &observations, nrmse_max)
    })
    .await
    {
        Ok(Ok(verdict)) => {
            span.record(
                "over_limit",
                verdict
                    .per_variable
                    .iter()
                    .filter(|fit| fit.nrmse > fit.limit)
                    .count(),
            );
            result_response::<query_results::CausalVerify>(req_id, &verdict)
        }
        Ok(Err(msg)) => Response::err(
            req_id,
            medulla_protocol_types_result_contract::error_registry::classify_refusal(
                "INVALID_ARGUMENT",
                "CausalVerify error: ",
                &msg,
            ),
        ),
        Err(resp) => resp,
    };
    Ok(resp)
}

// EPI-P3-6: Pearl's point-counterfactual recipe over a request-carried SCM +
// a fully-observed `actual` unit. A pure function over request-carried
// inputs — no graph snapshot needed. Gated `epistemic-causal` at the
// handler (same fallback convention as `CausalEstimate`).
#[cfg(feature = "epistemic-causal")]
pub async fn handle_causal_counterfactual(
    ctx: &QueryHandlerCtx<'_>,
    variables: Vec<medulla_protocol_types_result_contract::support_03::StructuralEquationWire>,
    actual: std::collections::BTreeMap<String, f64>,
    do_values: std::collections::BTreeMap<String, f64>,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    let resp = match compute_off_lock(req_id, move || {
        causal_counterfactual_wire(&variables, &actual, &do_values)
    })
    .await
    {
        Ok(Ok(result)) => result_response::<query_results::CausalCounterfactual>(req_id, &result),
        Ok(Err(msg)) => Response::err(
            req_id,
            medulla_protocol_types_result_contract::error_registry::classify_refusal(
                "INVALID_ARGUMENT",
                "CausalCounterfactual error: ",
                &msg,
            ),
        ),
        Err(resp) => resp,
    };
    Ok(resp)
}

// EPI-P3-3: provenance-aware retrieval ranking. Each candidate's source is resolved
// through the governed reliability read (MEDULLA-DECISION-ENGINE-R118.1.2.3), which
// reads the graph's propagated belief as the prior: the snapshot is `rls.filter_view`ed
// first, the SAME idiom every other graph read applies, so an invisible node never
// shapes a prior. Gated `epistemic-causal` at the handler (same fallback convention
// as above).
#[cfg(feature = "epistemic-causal")]
pub async fn handle_rank_by_provenance(
    ctx: &QueryHandlerCtx<'_>,
    candidates: Vec<medulla_protocol_types_result_contract::support_03::RetrievalCandidateWire>,
    weights: medulla_protocol_types_result_contract::support_03::RankWeightsWire,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    #[cfg(feature = "security")]
    let caller = ctx.caller;
    #[cfg(feature = "security")]
    let rls = ctx.rls;
    #[cfg_attr(not(feature = "security"), allow(unused_mut))]
    let mut snap = ctx.core.analysis_snapshot();
    #[cfg(feature = "security")]
    medulla_server_api_knob_config::row_sight::narrow_view(
        ctx.read_authority,
        rls,
        caller,
        &mut snap,
    );
    let decisions = reputation_source(ctx).await;
    let resp = match compute_off_lock(req_id, move || {
        rank_by_provenance_wire(&candidates, weights, &snap, decisions.as_deref())
    })
    .await
    {
        Ok(Ok(result)) => result_response::<query_results::RankByProvenance>(req_id, &result),
        Ok(Err(msg)) => Response::err(
            req_id,
            medulla_protocol_types_result_contract::error_registry::classify_refusal(
                "INVALID_ARGUMENT",
                "RankByProvenance error: ",
                &msg,
            ),
        ),
        Err(resp) => resp,
    };
    Ok(resp)
}
