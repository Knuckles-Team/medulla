use super::*;
#[cfg(feature = "redb")]
use medulla_persistence::AsRedb;
use medulla_server_graph_request_boundary::dispatch::shared::redact_resource_status_result;

/// A native durable read must run on the CURRENT placement leader and behind a
/// read barrier, or a follower would answer from its own stale log. `stale_hint`
/// and `barrier_failure` name the surface in the two refusals so each caller's
/// message is unchanged.
#[cfg(feature = "raft")]
pub async fn enforce_native_read_leadership(
    req_id: u64,
    graph_name: &str,
    multi_raft: Option<&std::sync::Arc<medulla_raft::raft::multi::MultiRaft>>,
    routed_raft: Option<&medulla_raft::raft::multi::RoutedRaftHandle>,
    stale_hint: &str,
    barrier_failure: &str,
) -> Result<(), Box<Response>> {
    let Some(routed) = routed_raft else {
        return Ok(());
    };
    let leader = routed.handle.current_leader().await;
    if leader != Some(routed.handle.node_id) {
        return Err(Box::new(Response::stale_route(
            req_id,
            graph_name,
            routed.group_id,
            routed.epoch,
            leader,
            stale_hint,
        )));
    }
    let Some(multi) = multi_raft else {
        return Ok(());
    };
    match multi.read_barrier_group(routed.group_id).await {
        Ok(_) => Ok(()),
        Err(error) => {
            // A ReadIndex barrier fails when this node stopped leading between the
            // check above and the quorum round (a member rejoining with a higher
            // term deposes it). That is the same stale route as the check above,
            // so the caller gets the typed redirect to the current leader instead
            // of an unclassified refusal.
            let leader = routed.handle.current_leader().await;
            if leader != Some(routed.handle.node_id) {
                return Err(Box::new(Response::stale_route(
                    req_id,
                    graph_name,
                    routed.group_id,
                    routed.epoch,
                    leader,
                    stale_hint,
                )));
            }
            Err(Box::new(Response::err(
                req_id,
                format!("{barrier_failure}: {error:?}"),
            )))
        }
    }
}

pub async fn dispatch_op_resource_reservation_query(
    req_id: u64,
    graph_name: &str,
    verified_context: &VerifiedRequestContext,
    persistence: Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    #[cfg(feature = "raft")] multi_raft: Option<
        std::sync::Arc<medulla_raft::raft::multi::MultiRaft>,
    >,
    #[cfg(feature = "raft")] routed_raft: Option<medulla_raft::raft::multi::RoutedRaftHandle>,
    method: Method,
) -> Response {
    #[cfg(feature = "raft")]
    if let Err(response) = enforce_native_read_leadership(
        req_id,
        graph_name,
        multi_raft.as_ref(),
        routed_raft.as_ref(),
        "native reservation reads require the current placement leader",
        "native reservation read linearizability barrier failed",
    )
    .await
    {
        return *response;
    }
    let Some(backend) = persistence.as_ref() else {
        return Response::err(req_id, "native reservation persistence is unavailable");
    };
    let fname = medulla_kernel::persist::sanitize(graph_name);
    match &method {
        medulla_protocol_types::protocol::Method::QueryWorkItemReservation { request } => {
            match backend.read_resource_reservation(&fname, request).await {
                Ok(result) => Response::ok(
                    req_id,
                    ResultPayload::of::<
                        medulla_protocol_types_result_contract::result_contract::coordination::QueryWorkItemReservation,
                    >(result),
                ),
                Err(error) => {
                    Response::err(req_id, format!("native reservation read failed: {error}"))
                }
            }
        }
        medulla_protocol_types::protocol::Method::ResourceReservationStatus { request } => {
            let aggregate_reader = verified_context.allows_action("resource:read:aggregate")
                || verified_context.is_administrator();
            match backend
                .read_resource_reservation_status(&fname, request)
                .await
            {
                Ok(result) => Response::ok(
                    req_id,
                    redact_resource_status_result(result, request, aggregate_reader),
                ),
                Err(error) => Response::err(
                    req_id,
                    format!("native reservation status read failed: {error}"),
                ),
            }
        }
        _ => unreachable!("resource query classifier and dispatch method diverged"),
    }
}

/// The authenticated, placement-resolved routing context the native durable-op
/// dispatchers below share (capacity leases, WorkItem claim capability). These
/// values are resolved once per request in `dispatch_graph_op` and travel
/// together; bundling them keeps each dispatcher's parameter list at the
/// documented cap, the same shape as `crate::mutation::MutationCtx`.
pub struct NativeOpCtx<'a> {
    pub req_id: u64,
    pub graph_name: &'a str,
    pub verified_context: &'a VerifiedRequestContext,
    pub persistence: Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    /// The graph's serving core: a commit made through this dispatch publishes its version here.
    pub core: Arc<medulla_graph_core::graph::GraphCore>,
    #[cfg(feature = "raft")]
    pub multi_raft: Option<std::sync::Arc<medulla_raft::raft::multi::MultiRaft>>,
    #[cfg(feature = "raft")]
    pub routed_raft: Option<medulla_raft::raft::multi::RoutedRaftHandle>,
}

/// A capacity lease may only be taken, renewed or released by the principal
/// that owns it; every other capacity method is owner-agnostic.
fn capacity_owner_matches(method: &Method, verified_context: &VerifiedRequestContext) -> bool {
    let verified_owner = verified_context.principal_persistence_id();
    match method {
        Method::AcquireCapacity { request } => request.owner_digest == verified_owner,
        Method::RenewCapacity { request }
        | Method::ReleaseCapacity { request }
        | Method::StartCapacity { request } => request.owner_digest == verified_owner,
        _ => true,
    }
}

/// The declared result a capacity-ledger commit receipt is served as.
fn capacity_commit_result(method: &Method) -> fn(&[u8]) -> Result<ResultPayload, String> {
    match method {
        Method::AcquireCapacity { .. } => {
            ResultPayload::of_receipt::<
                medulla_protocol_types_result_contract::result_contract::coordination::AcquireCapacity,
            >
        }
        Method::RenewCapacity { .. } => {
            ResultPayload::of_receipt::<
                medulla_protocol_types_result_contract::result_contract::coordination::RenewCapacity,
            >
        }
        Method::ReleaseCapacity { .. } => {
            ResultPayload::of_receipt::<
                medulla_protocol_types_result_contract::result_contract::coordination::ReleaseCapacity,
            >
        }
        Method::StartCapacity { .. } => {
            ResultPayload::of_receipt::<
                medulla_protocol_types_result_contract::result_contract::coordination::StartCapacity,
            >
        }
        Method::RevokeCapacity { .. } => {
            ResultPayload::of_receipt::<
                medulla_protocol_types_result_contract::result_contract::coordination::RevokeCapacity,
            >
        }
        Method::ReclaimExpiredCapacity { .. } => {
            ResultPayload::of_receipt::<
                medulla_protocol_types_result_contract::result_contract::coordination::ReclaimExpiredCapacity,
            >
        }
        Method::UpdateCapacityCell { .. } => {
            ResultPayload::of_receipt::<
                medulla_protocol_types_result_contract::result_contract::coordination::UpdateCapacityCell,
            >
        }
        Method::ThrottleCapacityCell { .. } => {
            ResultPayload::of_receipt::<
                medulla_protocol_types_result_contract::result_contract::coordination::ThrottleCapacityCell,
            >
        }
        _ => |_| Err("capacity commit receipt for a non-capacity method".to_string()),
    }
}

pub async fn dispatch_op_capacity_ops(
    ctx: NativeOpCtx<'_>,
    state_machine_authorized: bool,
    method: Method,
) -> Response {
    let req_id = ctx.req_id;
    let graph_name = ctx.graph_name;
    let verified_context = ctx.verified_context;
    let persistence = ctx.persistence;
    let core = ctx.core;
    #[cfg(feature = "raft")]
    let multi_raft = ctx.multi_raft;
    #[cfg(feature = "raft")]
    let routed_raft = ctx.routed_raft;
    #[cfg(feature = "raft")]
    if let Err(response) = enforce_native_read_leadership(
        req_id,
        graph_name,
        multi_raft.as_ref(),
        routed_raft.as_ref(),
        "native capacity operations require the current placement leader",
        "native capacity linearizability barrier failed",
    )
    .await
    {
        return *response;
    }
    let Some(backend) = persistence.as_ref() else {
        return Response::err(req_id, "native capacity persistence is unavailable");
    };
    if !backend.supports_native_capacity_leases() {
        return Response::err(req_id, "native capacity persistence is unavailable");
    }
    if !state_machine_authorized && !capacity_owner_matches(&method, verified_context) {
        return Response::err(req_id, "ACCESS_DENIED: capacity owner digest mismatch");
    }
    let fname = medulla_kernel::persist::sanitize(graph_name);
    let _mutation_guard =
        medulla_server_api_knob_config::routed_write_coalescer::lock_graph(graph_name).await;
    match method {
        Method::CapacityStatus { ref request } | Method::ReconcileCapacity { ref request } => {
            capacity_status_response(
                backend,
                &fname,
                request,
                capacity_status_result(&method),
                req_id,
            )
            .await
        }
        // Keep each served write visible here: this is the response-producing
        // dispatch boundary, and the contract reachability gate audits its arms.
        mut method @ (Method::AcquireCapacity { .. }
        | Method::RenewCapacity { .. }
        | Method::ReleaseCapacity { .. }
        | Method::StartCapacity { .. }
        | Method::RevokeCapacity { .. }
        | Method::ReclaimExpiredCapacity { .. }
        | Method::UpdateCapacityCell { .. }
        | Method::ThrottleCapacityCell { .. }) => {
            apply_capacity_knob_defaults(&mut method);
            capacity_commit_response(backend, &fname, &core, method, req_id).await
        }
        _ => unreachable!("capacity classifier and dispatch diverged"),
    }
}

/// Fill what a capacity request left open from the registry knobs (MEDULLA-PLACEMENT-R786.4):
/// the queue deadline of an acquire and the TTL of a renewal. A value the caller named wins.
fn apply_capacity_knob_defaults(method: &mut Method) {
    let knobs = medulla_server_api_knob_config::knob_config::knobs();
    match method {
        Method::AcquireCapacity { request } => {
            request
                .queue_ttl_ms
                .get_or_insert(knobs.capacity_build_slot_queue_ttl_ms);
        }
        Method::RenewCapacity { request } => {
            request
                .ttl_ms
                .get_or_insert(knobs.capacity_build_slot_ttl_ms);
        }
        _ => {}
    }
}

/// The declared result a capacity status read answers `method` with.
fn capacity_status_result(
    method: &Method,
) -> fn(
    medulla_work_types_orchestration::native_control::CapacityStatusResult,
) -> Result<ResultPayload, String> {
    match method {
        Method::ReconcileCapacity { .. } => {
            ResultPayload::of::<
                medulla_protocol_types_result_contract::result_contract::coordination::ReconcileCapacity,
            >
        }
        _ => {
            ResultPayload::of::<medulla_protocol_types_result_contract::result_contract::coordination::CapacityStatus>
        }
    }
}

async fn capacity_status_response(
    backend: &Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>,
    fname: &str,
    request: &medulla_work_types_orchestration::native_control::CapacityStatusRequest,
    declared: fn(
        medulla_work_types_orchestration::native_control::CapacityStatusResult,
    ) -> Result<ResultPayload, String>,
    req_id: u64,
) -> Response {
    backend
        .read_capacity_status(fname, request)
        .await
        .map(|result| Response::ok(req_id, declared(result)))
        .unwrap_or_else(|error| {
            Response::err(
                req_id,
                format!("native capacity status read failed: {error}"),
            )
        })
}

async fn capacity_commit_response(
    backend: &Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>,
    fname: &str,
    core: &medulla_graph_core::graph::GraphCore,
    method: Method,
    req_id: u64,
) -> Response {
    let declared = capacity_commit_result(&method);
    match backend.commit_capacity_lease(fname, method).await {
        Ok(receipt) => {
            // The caller holds the graph lane: publish at the version the commit made
            // authoritative (a refused or replayed lease leaves it where it was).
            medulla_server_api::batch_compile::publish_committed_version(backend, fname, core)
                .await;
            Response::ok(req_id, declared(&receipt))
        }
        Err(error) => Response::err(req_id, format!("native capacity commit failed: {error}")),
    }
}

pub async fn dispatch_op_workitem_claim_capability(
    ctx: NativeOpCtx<'_>,
    #[cfg(feature = "redb")] graph_incarnation_id: String,
    method: Method,
) -> Response {
    let req_id = ctx.req_id;
    let graph_name = ctx.graph_name;
    let verified_context = ctx.verified_context;
    let persistence = ctx.persistence;
    #[cfg(feature = "raft")]
    let multi_raft = ctx.multi_raft;
    #[cfg(feature = "raft")]
    let routed_raft = ctx.routed_raft;
    #[cfg(feature = "raft")]
    if medulla_kernel::kernel::dispatch_support::is_replicated_apply() {
        // A replicated apply has only the bounded Raft routing context;
        // capability authority requires the original cryptographically
        // verified principal and session envelope.
        return Response::err(
            req_id,
            medulla_work_store::redb_store::work_item_capability::AUTHORITY_UNAVAILABLE,
        );
    }
    #[cfg(feature = "raft")]
    if let Some(routed) = routed_raft.as_ref() {
        let leader = routed.handle.current_leader().await;
        if leader != Some(routed.handle.node_id) {
            return Response::stale_route(
                req_id,
                graph_name,
                routed.group_id,
                routed.epoch,
                leader,
                "WorkItem claim capabilities require the current placement leader",
            );
        }
        if let Some(multi) = multi_raft.as_ref() {
            if let Err(error) = multi.read_barrier_group(routed.group_id).await {
                return Response::err(
                    req_id,
                    format!("WorkItem claim capability linearizability barrier failed: {error:?}"),
                );
            }
        }
    }
    let Some(backend) = persistence.as_ref() else {
        return Response::err(
            req_id,
            "native WorkItem claim capability persistence is unavailable",
        );
    };
    #[cfg(feature = "redb")]
    {
        let Some(redb) = backend.as_redb() else {
            return Response::err(
                req_id,
                "native WorkItem claim capability persistence is unavailable",
            );
        };
        let authority =
            medulla_work_store::redb_store::work_item_capability::AuthenticatedAuthority {
                tenant: verified_context.tenant().to_string(),
                audience: verified_context.claims().audience.clone(),
                principal: verified_context.principal_persistence_id(),
                agent_id: verified_context.agent_id().to_string(),
                session: verified_context.idempotency_key().to_string(),
                authority_epoch: work_item_capability_authority_epoch(&graph_incarnation_id),
                incarnation_id: graph_incarnation_id.clone(),
                now_ms: medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
            };
        let fname = medulla_kernel::persist::sanitize(graph_name);
        let _mutation_guard =
            medulla_server_api_knob_config::routed_write_coalescer::lock_graph(graph_name).await;
        match method {
            Method::MintWorkItemClaimCapability { request } => redb
                .mint_work_item_claim_capability(&fname, request, authority)
                .await
                .map(|result| {
                    Response::ok(
                        req_id,
                        ResultPayload::of::<
                            medulla_protocol_types_result_contract::result_contract::coordination::MintWorkItemClaimCapability,
                        >(result),
                    )
                })
                .unwrap_or_else(|error| {
                    Response::err(
                        req_id,
                        format!("WorkItem claim capability mint failed: {error}"),
                    )
                }),
            Method::VerifyWorkItemClaimCapability { request } => redb
                .verify_work_item_claim_capability(&fname, request, authority)
                .await
                .map(|result| {
                    // spec: MEDULLA-DURABLE-KERNEL-R750.752 -- every verify failure is served
                    // as ACCESS_DENIED; the privacy-safe decision stays in the audit record.
                    if !result.valid {
                        return Response::err(
                            req_id,
                            "ACCESS_DENIED: WorkItem claim capability not verified".to_string(),
                        );
                    }
                    Response::ok(
                        req_id,
                        ResultPayload::of::<
                            medulla_protocol_types_result_contract::result_contract::coordination::VerifyWorkItemClaimCapability,
                        >(result),
                    )
                })
                .unwrap_or_else(|error| {
                    Response::err(
                        req_id,
                        format!("WorkItem claim capability verify failed: {error}"),
                    )
                }),
            _ => unreachable!("capability classifier and dispatch diverged"),
        }
    }
    #[cfg(not(feature = "redb"))]
    {
        // `graph_name`/`verified_context`/`method` are consumed only by the `redb`
        // (and, for `graph_name`, `raft`) arms above, so a build with neither leaves
        // them bound but unread. Discharged the same way `backend` already was --
        // the author's own idiom three lines up -- rather than with
        // `#[allow(unused_variables)]`, which would also hide a genuinely dead binding.
        let _ = (backend, graph_name, verified_context, method);
        Response::err(
            req_id,
            "native WorkItem claim capability requires redb persistence",
        )
    }
}

/// Submission and resource-reservation methods, under the same already-authorized
/// graph and placement context the WorkItem lifecycle handler receives.
fn require_enrichment_budget_service_scope(
    has_budget_debit: bool,
    verified_context: &medulla_server_api_knob_config::authority_context::VerifiedRequestContext,
) -> Result<(), &'static str> {
    if has_budget_debit && !verified_context.allows_action("repository:enrichment:submit") {
        return Err("ACCESS_DENIED: repository enrichment budget admission requires service scope");
    }
    Ok(())
}

pub async fn dispatch_op_workitem_submission_or_resources(
    ctx: medulla_h_jobs::work_item::HandleContext<'_>,
    method: Method,
) -> Response {
    let medulla_h_jobs::work_item::HandleContext {
        req_id,
        graph_name,
        caller,
        verified_context,
        core,
        persistence,
        #[cfg(feature = "raft")]
        routed_raft,
        ..
    } = ctx;
    let has_budget_debit = matches!(
        &method,
        Method::SubmitWorkItems { request } if request.enrichment_budget.is_some()
    );
    if let Err(error) = require_enrichment_budget_service_scope(has_budget_debit, verified_context)
    {
        return Response::err(req_id, error.to_string());
    }
    #[cfg(feature = "raft")]
    let (placement_epoch, placement_fence) = if let Some(routed) = routed_raft.as_ref() {
        let leader = routed.handle.current_leader().await;
        if leader != Some(routed.handle.node_id) {
            return Response::stale_route(
                req_id,
                graph_name,
                routed.group_id,
                routed.epoch,
                leader,
                "WorkItem transitions require the current placement leader",
            );
        }
        (routed.epoch, Some(routed.group_id))
    } else {
        (0, None)
    };
    #[cfg(not(feature = "raft"))]
    let (placement_epoch, placement_fence) = (0, None);

    // Run ownership belongs to the verified principal, even when a different
    // effective agent carries the request. Preserve legacy mutation attribution.
    let principal = match &method {
        Method::SubmitWorkItem { request } if request.run_id.is_some() => {
            Some(verified_context.principal())
        }
        _ => caller,
    };
    return match medulla_server_mutation::mutation_batch::commit_work_item(
        medulla_server_mutation::mutation_batch::WorkItemCommitRequest::new(
            persistence.as_ref(),
            core,
            medulla_server_mutation::mutation_batch::CommitOrigin {
                request_id: req_id,
                principal,
            },
            Some(verified_context.idempotency_key()),
            graph_name,
            placement_epoch,
            method,
        )
        .with_attempt_nonce(verified_context.attempt_nonce())
        .with_placement_fencing_token(placement_fence),
    )
    .await
    {
        Ok(result) => Response::ok(req_id, result),
        Err(error) => Response::err(req_id, error),
    };
}

#[cfg(test)]
mod enrichment_budget_scope_tests {
    use super::*;

    #[test]
    fn ordinary_work_submitter_cannot_debit_repository_enrichment_budget() {
        let ordinary =
            medulla_server_api_knob_config::authority_context::VerifiedRequestContext::verified_for_test_with_scopes(
                "worker",
                "tenant",
                &["work:submit"],
            );
        assert!(require_enrichment_budget_service_scope(false, &ordinary).is_ok());
        assert!(require_enrichment_budget_service_scope(true, &ordinary)
            .unwrap_err()
            .starts_with("ACCESS_DENIED:"));
        let service =
            medulla_server_api_knob_config::authority_context::VerifiedRequestContext::verified_for_test_with_scopes(
                "enrichment-service",
                "tenant",
                &["work:submit", "repository:enrichment:submit"],
            );
        assert!(require_enrichment_budget_service_scope(true, &service).is_ok());
    }
}
