use super::*;
use medulla_server_graph_request_boundary::dispatch::policy_door::Judged;
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;

#[cfg(feature = "raft")]
pub async fn check_cluster_placement_before_consensus(
    state: &Arc<RwLock<ServerState>>,
    req: &Request,
) -> Result<(), Box<Response>> {
    if medulla_kernel::kernel::dispatch_support::is_replicated_apply() {
        // The command is already committed in the owning group's log. Its
        // domain kernel must apply locally on every replica without proposing
        // the same command again.
        return Ok(());
    }
    let placement = {
        let current = timed_read(state).await;
        current.placement_authority()
    };
    if !matches!(
        placement,
        medulla_server_api::state::PlacementAuthorityKind::Local
    ) {
        return clustered_route_admission(req, &placement);
    }
    Ok(())
}

/// Admission of one mutation under a non-local placement authority: refuse
/// local-only mutations and missing placement before any proposal.
#[cfg(feature = "raft")]
fn clustered_route_admission(
    req: &Request,
    placement: &medulla_server_api::state::PlacementAuthorityKind,
) -> Result<(), Box<Response>> {
    use medulla_server_mutation::mutation::ClusterMutationRoute;
    match medulla_server_mutation::mutation::cluster_mutation_route(&req.method) {
        // `SelfRoutedAdmin` owns its OWN `MultiRaft`-presence check
        // (`medulla_handler_admin::raft_admin::try_handle` answers
        // `RAFT_NOT_CONFIGURED`/`CLUSTER_CONFIGURATION_INVALID` itself,
        // matching this exact pair of messages) — it must not be
        // preempted here, exactly like `ReadOnly`/`VolatileControl`.
        ClusterMutationRoute::ReadOnly
        | ClusterMutationRoute::VolatileControl
        | ClusterMutationRoute::SelfRoutedAdmin => {}
        ClusterMutationRoute::LocalOnly => {
            return Err(Box::new(Response::err(
                req.id,
                medulla_server_mutation::mutation::LOCAL_ONLY_CLUSTER_REFUSAL,
            )));
        }
        ClusterMutationRoute::ConsensusGraph
        | ClusterMutationRoute::ConsensusNative
        | ClusterMutationRoute::ConsensusFanout
            if placement.missing_error().is_some() =>
        {
            return Err(Box::new(Response::err(
                req.id,
                placement
                    .missing_error()
                    .expect("missing placement authority has a typed error"),
            )));
        }
        ClusterMutationRoute::ConsensusGraph
        | ClusterMutationRoute::ConsensusNative
        | ClusterMutationRoute::ConsensusFanout => {}
    }
    Ok(())
}

#[cfg(feature = "raft")]
pub async fn route_consensus_before_gateway<'a>(
    state: &Arc<RwLock<ServerState>>,
    judged: Judged<'a>,
    identity_bootstrap: bool,
) -> Result<Judged<'a>, Box<Response>> {
    let verified_context = judged.caller();
    let method = &judged.request().method;
    if !medulla_kernel::kernel::dispatch_support::is_replicated_apply()
        && matches!(
            timed_read(state).await.placement_authority(),
            medulla_server_api::state::PlacementAuthorityKind::MultiRaft
        )
        && matches!(
            medulla_server_mutation::mutation::cluster_mutation_route(method),
            medulla_server_mutation::mutation::ClusterMutationRoute::ConsensusNative
        )
    {
        let (req, _) = judged.into_parts();
        if matches!(req.method, Method::FinanceRecordPut { .. }) {
            precheck_finance_record_put_on_leader(state, &req, verified_context).await?;
        }
        let written = writes_its_graph(&medulla_capabilities::policy(&req.method));
        let graph = req.graph;
        let answer = propose_native_mutation(
            state,
            &graph,
            req.id,
            verified_context,
            identity_bootstrap,
            req.method,
        );
        // The proposal is asked for the rights of its caller (MEDULLA-IDENTITY-R760.29).
        let written = written.then_some(graph.as_str());
        let admission = in_scope::Admission::ToWrite;
        let response =
            in_scope::answered(state, req.id, verified_context, admission, written, answer).await;
        return Err(Box::new(response));
    }

    // The batch envelope coordinator (`ApplyChangeEnvelopes`) fans out by itself: it groups the
    // envelopes by graph and proposes each group through `dispatch_graph_op`, so it is not
    // answered here (MEDULLA-ORCH-VOCAB-R801.6: a draft batch compiles to it).
    if !medulla_kernel::kernel::dispatch_support::is_replicated_apply()
        && !matches!(method, Method::ApplyChangeEnvelopes { .. })
        && matches!(
            medulla_server_mutation::mutation::cluster_mutation_route(method),
            medulla_server_mutation::mutation::ClusterMutationRoute::ConsensusFanout
        )
    {
        let (request, _) = judged.into_parts();
        let Request {
            id,
            graph,
            agent_id,
            method,
            ..
        } = request;
        // The graphs of a multi-graph batch ride in its method.
        let several = matches!(method, Method::MultiGraphBatchUpdate { .. });
        let written = (!several).then_some(graph.as_str());
        let answer = async {
            match method {
                Method::MultiGraphBatchUpdate { batches_msgpack } => {
                    multi_graph_batch_update(
                        state,
                        id,
                        agent_id.as_deref(),
                        verified_context,
                        &batches_msgpack,
                    )
                    .await
                }
                #[cfg(feature = "sparql-http")]
                Method::ApplyMutation {
                    event_type,
                    query,
                    idempotency_key,
                } if event_type
                    == medulla_server_api::api::dispatch_support::SPARQL_HTTP_UPDATE_EVENT =>
                {
                    coordinated_sparql_http_update(
                        state,
                        id,
                        agent_id.as_deref(),
                        verified_context,
                        &graph,
                        query,
                        idempotency_key.as_deref(),
                    )
                    .await
                }
                #[cfg(feature = "sparql-http")]
                Method::ApplyMutation {
                    event_type,
                    query,
                    idempotency_key,
                } if event_type
                    == medulla_server_api::api::dispatch_support::RDF_GRAPH_WRITE_EVENT =>
                {
                    coordinated_rdf_graph_write(
                        state,
                        id,
                        agent_id.as_deref(),
                        verified_context,
                        &graph,
                        query,
                        idempotency_key.as_deref(),
                    )
                    .await
                }
                _ => Response::err(id, "consensus fanout routing error"),
            }
        };
        let admission = in_scope::Admission::ToWrite;
        let response =
            in_scope::answered(state, id, verified_context, admission, written, answer).await;
        return Err(Box::new(response));
    }

    Ok(judged)
}

/// MEDULLA-FINANCE-PRIMITIVES-R004.3.2.9: on the leader of the put's group, run
/// every admission check before the proposal, so a refused put proposes nothing.
/// A follower skips the checks: its proposal is redirected to the leader (the
/// stale-route reply names it), and the leader checks against its applied state.
#[cfg(feature = "raft")]
async fn precheck_finance_record_put_on_leader(
    state: &Arc<RwLock<ServerState>>,
    req: &Request,
    verified_context: &VerifiedRequestContext,
) -> Result<(), Box<Response>> {
    use medulla_raft::raft::RaftStateExt;
    let (core, multi) = {
        let current = timed_read(state).await;
        (
            current
                .registry
                .get(&req.graph)
                .map(|entry| entry.core.clone()),
            current.multi_raft(),
        )
    };
    // No placement authority or no local group: the proposal answers the typed
    // placement refusal itself.
    let Some(multi) = multi else {
        return Ok(());
    };
    let Some(routed) = multi.handle_for_graph(&req.graph).await else {
        return Ok(());
    };
    if routed.handle.current_leader().await != Some(routed.handle.node_id) {
        return Ok(());
    }
    let Some(core) = core else {
        return Ok(());
    };
    let authority =
        medulla_server_request_context::carrier::CarrierAuthority::from_verified(verified_context)
            .map_err(|error| Box::new(Response::err(req.id, error)))?;
    medulla_handler_graph_gateway::graph_ops::precheck_replicated_put(
        &core,
        authority.tenant_scope(),
        &req.method,
    )
    .map_err(|error| Box::new(Response::err(req.id, error)))
}
