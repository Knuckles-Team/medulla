use super::*;

/// Shared conversion tail for graph, query, and RDF gateway closures
/// (CONCEPT:MEDULLA-KG.mining.tsdb-typed-absent): a handler `Response` carries its own
/// refusal/result, so folding it into the
/// `apply: FnOnce(&GraphCore) -> Result<ResultPayload, String>` shape `commit_conditional_mutation`
/// expects is identical work at every one of the 17 `Mine*` call sites, plus the
/// GraphLearn*/MiningPipeline* families (same `commit_conditional_mutation` shape,
/// gated on different features). Not itself `mining`-gated since
/// GraphLearn*/MiningPipeline* need it under their own, different features.
#[cfg(any(
    feature = "query",
    feature = "cypher",
    feature = "graphql",
    feature = "rdf",
    feature = "graphlearn",
    feature = "ml-pipeline"
))]
pub fn mining_response_to_gateway_result(resp: Response) -> Result<ResultPayload, String> {
    mutation::response_to_gateway_result(resp)
}

/// Route a [`mutation::GATEWAY_ROUTED`] method through the single commit gateway
/// (CONCEPT:MEDULLA-P0-2). Called from `dispatch_graph_op` AHEAD of both the write-
/// coalescer and the terminal exhaustive match below, so a routed method NEVER falls
/// through to `g.add_node(...)` etc. directly — the only path left for it is this
/// one, which builds a [`MutationPlan`] straight from `medulla_capabilities::policy` and
/// calls [`mutation::commit_mutation`]. A method NOT in the routed set is handed
/// straight back (`Err(method)`), unchanged, exactly like every other domain
/// router in `dispatch.rs`'s routing chain.
#[allow(clippy::too_many_arguments)]
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-h-compute's router modules).
#[allow(clippy::result_large_err)]
pub async fn try_handle_gateway(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    caller: Option<&str>,
    attempt_nonce: Option<medulla_types_contract::contract::Nonce>,
    idempotency_key: &str,
    tenant_scope: &str,
    tenant_id: &str,
    graph_name: &str,
    core: &Arc<GraphCore>,
    materialization_manifest: Option<
        &Arc<std::sync::RwLock<medulla_core::registry::MaterializationManifest>>,
    >,
    read_authority: Option<&GraphReadAuthority>,
    persistence: Option<&Arc<dyn PersistenceBackend>>,
    #[cfg(feature = "streaming")] cdc: Option<&Arc<medulla_server_cdc::cdc::CdcHub>>,
    write_coalescer: Option<
        &Arc<medulla_server_api_knob_config::routed_write_coalescer::RoutedWriteCoalescerRegistry>,
    >,
    authz_ctx: Option<&GatewayAuthzCtx>,
    // CONCEPT:MEDULLA-KG.mining.tsdb-typed-absent — the server's live tsdb store, needed ONLY by
    // the gateway-routed `Mine*` arms below to bind a plan-sourced `Op::TsScan` leg (mirrors
    // `mining::try_handle`'s own binding for the one Mine* method NOT gateway-routed).
    #[cfg(all(feature = "mining", feature = "query", feature = "tsdb"))] tsdb_store: Option<
        &Arc<medulla_tsdb::store::SeriesStore>,
    >,
    method: Method,
) -> Result<Response, Method> {
    if !mutation::is_gateway_routed(&method) {
        return Err(method);
    }
    // L11 batch 4: the query surface (`Sql`/`CypherQuery`/`GraphQl`) and the native
    // RDF write surface (`AddTriples`/`RemoveTriples`/`DropNamedGraph`) ARE
    // `GATEWAY_ROUTED`, but their execution is `async` and needs `state`/`rls` that this graph-ops entry point
    // does not carry — so they are routed via `commit_conditional_mutation_async` at
    // their OWN dispatch sites in `dispatch.rs`. Hand them back here so they reach
    // those sites; the `record_method`/`cdc_*` gating in `dispatch.rs` already keys
    // off the SAME `is_gateway_routed`, so nothing double-applies.
    if mutation::is_query_gateway_method(&method) || mutation::is_rdf_gateway_method(&method) {
        return Err(method);
    }
    // Runtime-conditional gateway methods may be reads (`writeback = false`).
    // Give those closures a detached, row-filtered core; writes ignore any read
    // authority and must keep operating on the authoritative graph. This is
    // deliberately after both hand-back checks above, so SQL/RDF reads retain
    // their existing snapshot-level RLS path without paying for a second copy.
    let mutates = requires_write(&method);
    let projected_core = if mutates {
        None
    } else {
        read_authority.map(|authority| authority.project_core(core))
    };
    let selected_core = projected_core.as_ref().unwrap_or(core);
    debug_assert!(
        !mutates || Arc::ptr_eq(selected_core, core),
        "mutation gateway must retain the authoritative serving projection"
    );
    let core = selected_core;
    // MEDULLA-DURABLE-KERNEL-R078.1: judged on the caller's own bytes, before any engine
    // admission below records a transaction time.
    if let Err(refusal) =
        medulla_server_api_knob_config::mutation_batch::node_transaction_time::refuse_caller_transaction_time(&method)
    {
        return Ok(Response::err(req_id, refusal));
    }
    let (isolation, graph_type, owner) = authz_ctx.expect(
        "dispatch_graph_op must capture a GatewayAuthzCtx for every mutation::is_gateway_routed method",
    );

    // MEDULLA-IDENTITY-R760.9: an end of an edge the caller cannot read is a missing one.
    let method = match mutation::with_readable_ends(
        isolation,
        caller,
        tenant_scope,
        state.read().await.local_anonymous,
        core,
        read_authority,
        method,
    ) {
        Ok(method) => method,
        Err(refusal) => return Ok(Response::err(req_id, refusal)),
    };

    // A node the graph holds is no node this write creates: the create-aware stamp below names
    // the writer on its own row, and on no row of somebody else or of nobody (R760.6).
    #[cfg(feature = "security")]
    let method = match method {
        Method::AddNode { ref node_id, .. } if core.has_node(node_id) => method,
        method => medulla_h_graph_ops::graph_ops::gateway_graph::stamp_owner_id_if_applicable(
            method, caller, isolation,
        ),
    };

    // MEDULLA-IDENTITY-R727.1: a node a verified writer creates carries the writer's tenant and
    // owner before it is applied, so the live graph and the durable batch agree on the stamp.
    // MEDULLA-IDENTITY-R760.6 (amendment 2026-12-17): the stamp is CREATE-AWARE — a node the
    // authoritative graph already holds keeps its stored `_owner_id`, so a member's
    // upsert/merge onto the owner's stored row is not injected with `_owner_id=member` and
    // the R760.4 authority guard does not refuse the merge as conferring authority.
    let method = medulla_server_api_knob_config::mutation_batch::node_stamp::stamp_one_create_aware(
        method,
        &medulla_server_api_knob_config::mutation_batch::node_stamp::NodeWriter {
            principal: caller,
            tenant: tenant_scope,
            owner: gateway_owner_stamp(caller, isolation),
        },
        // The probe answers "held by someone else": a node the writer owns is re-stamped
        // with its own owner, so a replace of the writer's own row keeps its access.
        &|node_id: &str| {
            core.has_node(node_id)
                && !caller.is_some_and(|writer| {
                    core.get_node_properties(node_id).is_some_and(|stored| {
                        medulla_server_api_knob_config::mutation_batch::node_stamp::row_owned_by(
                            &stored, writer,
                        )
                    })
                })
        },
    );

    // MEDULLA-SRC-AUTH-R011.3: the trust mark is stamped (AddNode) or change-checked
    // (CompareAndSetNodeFields) at the same pre-commit point, so the persisted blob and the
    // applied one carry the same mark.
    #[cfg(feature = "security")]
    let method = match medulla_h_graph_ops::graph_ops::gateway_graph::stamp_trust_mark_if_applicable(
        method, core, caller, isolation,
    ) {
        Ok(stamped) => stamped,
        Err(error) => return Ok(Response::err(req_id, error)),
    };

    // MEDULLA-ORCH-VOCAB-R801.3: a harness-component version write is admitted at
    // the SAME pre-commit point — validated, bitemporally stamped and linked
    // to the current version before either the durable commit or the apply
    // closure sees the method. The admitted (possibly stamped) method is the
    // one that commits.
    // MEDULLA-ORCH-VOCAB-R013.7.2: a walkthrough's repository-index and blob checks
    // run here, through the injected read seams, before admission; admission reads
    // only their result. A failed check refuses before any harness admission runs.
    let walkthrough_checks = {
        let readers = state.read().await.seams.walkthrough.get().cloned();
        // The artifact blob is owned by the carrier owner scope of the writing request;
        // a request with no verified carrier owns nothing, so its artifact reads as absent.
        let blob_owner = read_authority
            .and_then(|authority| authority.carrier())
            .map_or("", |carrier| carrier.owner_scope());
        medulla_h_graph_ops::harness_admission::resolve_walkthrough_checks(
            &method,
            tenant_id,
            blob_owner,
            readers.as_ref(),
        )
    };
    if let medulla_h_graph_ops::harness_admission::WalkthroughChecks::Refused(refusal) =
        walkthrough_checks
    {
        return Ok(Response::err(
            req_id,
            format!(
                "{}: the walkthrough does not resolve against the repository index or blob store",
                refusal.code().as_str()
            ),
        ));
    }
    let method = match medulla_h_graph_ops::harness_admission::direct_add_node_checked(
        &method,
        core,
        medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
        caller,
        walkthrough_checks,
    ) {
        Ok(admitted) => admitted,
        Err(error) => return Ok(Response::err(req_id, error)),
    };

    // MEDULLA-IDENTITY-R023.9: a typed metadata node write is admitted here with
    // the verified principal's hashed identity, so the write the graph applies
    // and the write that commits carry the same engine-stamped owner and actor.
    let method = match admit_metadata_write(method, read_authority, tenant_scope) {
        Ok(admitted) => admitted,
        Err(error) => return Ok(Response::err(req_id, error)),
    };

    let plan = MutationPlan::for_method(&method);
    // The verified request principal, hashed for persistence: ownership
    // bindings (the runtime ontology importer, R103.3) key on it, not on the agent.
    let principal = read_authority.map(|authority| {
        medulla_server_api_knob_config::mutation_batch::identity_metadata::principal_persistence_id(
            authority.verified_principal(),
        )
    });
    let ctx = MutationCtx {
        status_writer: medulla_types::edit_machine::StatusWriter::Caller,
        anonymous: state.read().await.local_anonymous,
        req_id,
        caller,
        principal: principal.as_deref(),
        read_authority,
        attempt_nonce,
        idempotency_key,
        tenant_scope,
        graph_name,
        graph_type: *graph_type,
        owner: owner.as_deref(),
        importing: None,
        isolation,
        core,
        persistence,
        #[cfg(feature = "streaming")]
        cdc,
        materialization_manifest,
        write_coalescer,
    };
    // MEDULLA-SRC-AUTH-R012.6: a source sync plans against the caller's visible
    // graph and takes its rows under the verified carrier, so it enters here,
    // where both are in hand, before the carrier-less route table.
    if matches!(method, Method::SourceSync { .. }) {
        let visible =
            read_authority.map_or_else(|| core.clone(), |authority| authority.project_core(core));
        return Ok(super::source_sync::handle_source_sync(
            state,
            &ctx,
            &visible,
            read_authority.and_then(|authority| authority.carrier()),
            &method,
        )
        .await);
    }
    // MEDULLA-SRC-AUTH-R801: a policy source bind reads the head component of its
    // tenant and commits the one activation node.
    if matches!(method, Method::PolicySourceBind { .. }) {
        return Ok(
            medulla_h_graph_ops::graph_ops::policy_source::handle_policy_source_bind(
                state, &ctx, tenant_id, &method,
            )
            .await,
        );
    }
    // MEDULLA-DURABLE-KERNEL-R700.3: the step commits under the request's own verified
    // caller — the sweep's originator (the policy's installer, MEDULLA-IDENTITY-R761.1)
    // or the calling principal — with `engine:retention-cleanup` riding as the acting
    // host. The actor inventory (specs/engine-identity-and-scope/research.md, the
    // Retention-cleanup row) rules the cleanup is not housekeeping: a maintenance
    // principal must not do it, and no standing service identity commits its removals.
    // Handing the commit chokepoint the acting-host id as its caller would ask it to
    // authorize an identity the engine provisions nowhere, refusing every real run.
    if matches!(method, Method::RetentionCleanupRun { .. }) {
        return Ok(super::retention_cleanup::handle_retention_cleanup_run(&ctx, &method).await);
    }
    // MEDULLA-MEDIA-VOCAB-R650.3: the attachment digests of a remember that the carrier's owner
    // scope holds, read here where the carrier and the blob state are in hand.
    let known_digests = super::memory_surface::known_attachment_digests(
        state,
        read_authority
            .and_then(|authority| authority.carrier())
            .map_or("", |carrier| carrier.owner_scope()),
        &method,
    )
    .await;
    if let Err(error) =
        super::memory_surface::check_attachment_types(state, &method, &known_digests).await
    {
        return Ok(Response::err(req_id, error));
    }
    // MEDULLA-SDLC-R003.3: a failed run trace is planned with its defect BEFORE the commit and
    // written in the same batch, so the trace and its defect commit together or not at all.
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    // A trace under the id of a record that others keep is judged like any other write of it.
    let ordinary = !matches!(&method, Method::AddNode { node_id, .. }
        if medulla_server_api_knob_config::caller_rows::names_a_judged_record(node_id));
    let (method, plan, folded) =
        match medulla_h_graph_ops::graph_ops::run_failure_defect::plan_failed_run(
            state, tenant_id, &ctx, &method, now_ms,
        )
        .await
        {
            Ok(Some(batch)) => {
                let batch_plan = MutationPlan::for_method(&batch);
                (batch, batch_plan, true)
            }
            Ok(None) => (method, plan, false),
            Err(error) => return Ok(Response::err(req_id, error)),
        };
    let commit = crate::graph_ops::gateway_graph_routes::try_handle(
        state,
        tenant_id,
        &ctx,
        &plan,
        &method,
        &known_digests,
    );
    // The filing of the engine joins the defect somebody else's run opened.
    let answer = if folded && ordinary {
        use medulla_kernel::kernel::dispatch_support::{with_marked_row_work, MarkedRowWork};
        with_marked_row_work(MarkedRowWork::JudgedRecord, commit).await
    } else {
        commit.await
    };
    if let Some(resp) = answer {
        return Ok(if folded {
            medulla_h_graph_ops::graph_ops::run_failure_defect::answer_as_add_node(resp)
        } else {
            resp
        });
    }
    #[cfg(feature = "broker")]
    if let Some(resp) = super::gateway_broker::try_handle(&ctx, &plan, &method).await {
        return Ok(resp);
    }
    #[cfg(any(feature = "graphlearn", feature = "ml-pipeline"))]
    if let Some(resp) = super::gateway_mining_ml::try_handle(&ctx, &plan, &method).await {
        return Ok(resp);
    }
    // The data-mining gateway lives with the mining handler (a sibling crate): reach it
    // through the query seam. An absent seam leaves the method to the unreachable below,
    // the same as a build without `mining`.
    #[cfg(feature = "mining")]
    {
        let query = medulla_server_ops::api::query_txn::query_seam(state).await;
        if let Some(query) = query {
            if let Some(resp) = query
                .mining_gateway_try_handle(
                    &ctx,
                    &plan,
                    &method,
                    graph_name,
                    read_authority,
                    #[cfg(all(feature = "query", feature = "tsdb"))]
                    tsdb_store,
                )
                .await
            {
                return Ok(resp);
            }
        }
    }
    unreachable!("mutation::is_gateway_routed guarantees method is one of the routed variants")
}

/// Admit a typed metadata node write before it is applied. Only a node write
/// that carries a metadata label changes; every other method passes through.
/// Without a verified carrier there is no principal here, and the
/// compile-time admission alone decides.
fn admit_metadata_write(
    method: Method,
    read_authority: Option<&GraphReadAuthority>,
    tenant_scope: &str,
) -> Result<Method, String> {
    use medulla_server_api_knob_config::mutation_batch::identity_metadata::{
        admit, principal_persistence_id, MetadataCaller,
    };
    // The owner is the verified request principal (MEDULLA-IDENTITY-R023.3),
    // not the agent carrying a delegated request.
    let Some(principal) = read_authority
        .filter(|authority| authority.carrier().is_some())
        .map(GraphReadAuthority::verified_principal)
        .filter(|principal| !principal.is_empty())
        .map(principal_persistence_id)
    else {
        return Ok(method);
    };
    // Only gateway-routed node writes reach this function; a staged
    // transaction node write is admitted when it commits.
    if !matches!(
        method,
        Method::AddNode { .. } | Method::CreateNodeIfAbsent { .. }
    ) {
        return Ok(method);
    }
    let caller = MetadataCaller {
        principal: Some(&principal),
        tenant: tenant_scope,
    };
    let mut admitted = admit(method, &caller).map_err(|refusal| refusal.to_string())?;
    // The first method is the node write itself; the interaction edges an
    // `InteractionNetwork` adds are compiled from it again at commit.
    Ok(admitted.swap_remove(0))
}

/// Whether a gateway write names its writer as owner: not a `System` writer (BUG-193).
fn gateway_owner_stamp(
    caller: Option<&str>,
    isolation: &medulla_isolation::isolation::IsolationLayer,
) -> medulla_server_api_knob_config::mutation_batch::node_stamp::OwnerStamp {
    use medulla_server_api_knob_config::mutation_batch::node_stamp::OwnerStamp;
    #[cfg(feature = "security")]
    if caller.is_some_and(|agent| isolation.is_system(agent)) {
        return OwnerStamp::Never;
    }
    #[cfg(not(feature = "security"))]
    let _ = (caller, isolation);
    OwnerStamp::Always
}
