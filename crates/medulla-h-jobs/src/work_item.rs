//! Explicit server owner for native WorkItem lifecycle transitions.
//!
//! The six transition methods are selected here rather than by dispatch's
//! `is_work_item_mutation_method` classifier. Their authoritative effect is
//! unchanged: `mutation_batch::commit_work_item` atomically persists the
//! transition/result/outbox before refreshing the in-memory graph projection.

#[cfg(feature = "redb")]
use medulla_persistence::AsRedb;
use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

#[cfg(feature = "redb")]
mod effect_evidence;
#[cfg(feature = "redb")]
mod lease_kind_policy;
#[cfg(feature = "redb")]
mod publication;

/// Already-authorized graph and placement context for one WorkItem transition.
pub struct HandleContext<'a> {
    pub req_id: u64,
    pub graph_name: &'a str,
    pub caller: Option<&'a str>,
    pub verified_context: &'a VerifiedRequestContext,
    pub core: &'a Arc<GraphCore>,
    pub persistence: &'a Option<Arc<dyn PersistenceBackend>>,
    /// The stored rights, for a publication that a process writes for the submitter of a run.
    #[cfg(feature = "security")]
    pub policy: Option<Arc<dyn medulla_isolation::rbac_persist::RbacPolicyStore>>,
    #[cfg(feature = "raft")]
    pub routed_raft: &'a Option<medulla_raft::raft::multi::RoutedRaftHandle>,
}

/// Handle exactly the six result-producing WorkItem lifecycle transitions, the
/// two native control-lease writes (graph-os MEDULLA-2) and the four work-market
/// writes (EH-348), which share the same durable WorkItem MutationBatch kernel. Dispatch has already bound a lease
/// write's tenant to the verified carrier (`route_control_lease_writes`).
///
/// Submission and resource-reservation methods intentionally return `Err` and
/// remain with their distinct admission/authority routes.
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-h-compute's router modules).
#[allow(clippy::result_large_err)]
pub async fn try_handle(ctx: HandleContext<'_>, method: Method) -> Result<Response, Method> {
    let method = match method {
        // Enumerated, not `medulla_store::work_item_kernel_writes!()`: this is the dispatch
        // arm `check_contract_method_reachability.py` reads by name.
        method @ (Method::ClaimWorkItem { .. }
        | Method::RenewWorkItemLease { .. }
        | Method::CommitWorkItemResult { .. }
        | Method::CancelWorkItem { .. }
        | Method::RecoverWorkItemLease { .. }
        | Method::DeleteRunCheckpoints { .. }
        | Method::DeferWorkItem { .. }
        | Method::CasWorkItemMetadata { .. }
        | Method::PublishCurrentPlan { .. }
        | Method::IssueHostStartGrant { .. }
        | Method::ApproveSourceQuery { .. }
        | Method::PublishRunCheckpoint { .. }
        | Method::MarkWorkItemEffectStarted { .. }
        | Method::RecordEffectReceipt { .. }
        | Method::SubmitAdmittedRequest { .. }
        | Method::IssueControlLease { .. }
        | Method::TransitionControlLease { .. }
        | Method::PolicyEvolutionStore { .. }
        | Method::GapUpsert { .. }
        | Method::GapTransition { .. }
        | Method::GapSettle { .. }
        | Method::WorkOfferPut { .. }
        | Method::RetireSealedRecord { .. }) => method,
        other => return Err(other),
    };
    let method = match stamp_retired_by(method, ctx.caller) {
        Ok(method) => method,
        Err(error) => return Ok(Response::err(ctx.req_id, error)),
    };
    let method = match stamp_decided_by(method, ctx.caller) {
        Ok(method) => method,
        Err(error) => return Ok(Response::err(ctx.req_id, error)),
    };

    #[cfg(feature = "raft")]
    let (placement_epoch, placement_fence) = if let Some(routed) = ctx.routed_raft.as_ref() {
        let leader = routed.handle.current_leader().await;
        if leader != Some(routed.handle.node_id) {
            return Ok(Response::stale_route(
                ctx.req_id,
                ctx.graph_name,
                routed.group_id,
                routed.epoch,
                leader,
                "WorkItem transitions require the current placement leader",
            ));
        }
        (routed.epoch, Some(routed.group_id))
    } else {
        (0, None)
    };
    #[cfg(not(feature = "raft"))]
    let (placement_epoch, placement_fence) = (0, None);

    #[cfg(feature = "redb")]
    if let Some(refused) = lease_kind_policy::refuse_unpermitted_lease_kind(&ctx, &method).await {
        return Ok(refused);
    }

    #[cfg(feature = "redb")]
    let audited_op = effect_evidence::audited_effect_op(&method);
    let committed = commit_verified_work_item(&ctx, placement_epoch, placement_fence, method).await;
    #[cfg(feature = "redb")]
    let committed = record_effect_evidence(&ctx, audited_op, committed).await;
    Ok(match committed {
        Ok(result) => Response::ok(ctx.req_id, result),
        Err(error) => Response::err(ctx.req_id, error),
    })
}

/// Add the audit row and metrics of a committed start mark or receipt to its
/// result; every other result passes through.
#[cfg(feature = "redb")]
async fn record_effect_evidence(
    ctx: &HandleContext<'_>,
    audited_op: Option<&'static str>,
    committed: Result<medulla_protocol_types_result_contract::support_04::ResultPayload, String>,
) -> Result<medulla_protocol_types_result_contract::support_04::ResultPayload, String> {
    if let (Some(op), Ok(result)) = (audited_op, committed.as_ref()) {
        effect_evidence::record(ctx, op, result).await?;
    }
    committed
}

/// Commit one native WorkItem method through the durable MutationBatch path under
/// the request's verified idempotency key, attempt nonce and placement fence.
/// Shared by the lifecycle transitions here and by kg-delegate admission.
pub(crate) async fn commit_verified_work_item(
    ctx: &HandleContext<'_>,
    placement_epoch: u64,
    placement_fence: Option<u64>,
    method: Method,
) -> Result<medulla_protocol_types_result_contract::support_04::ResultPayload, String> {
    #[cfg(feature = "redb")]
    let (method, publication) = publication::prepare(ctx, method).await?;
    #[cfg(not(feature = "redb"))]
    let method = refuse_private_publication(method)?;
    let commit = medulla_server_mutation::mutation_batch::commit_work_item(
        medulla_server_mutation::mutation_batch::WorkItemCommitRequest::new(
            ctx.persistence.as_ref(),
            ctx.core,
            medulla_server_mutation::mutation_batch::CommitOrigin {
                request_id: ctx.req_id,
                principal: ctx.caller,
            },
            Some(ctx.verified_context.idempotency_key()),
            ctx.graph_name,
            placement_epoch,
            method,
        )
        .with_attempt_nonce(ctx.verified_context.attempt_nonce())
        .with_placement_fencing_token(placement_fence),
    );
    #[cfg(feature = "redb")]
    if let Some(publication) = publication {
        return publication.commit(ctx, commit).await;
    }
    commit.await
}

/// EH-558: the engine, not the client, names who retired a sealed record -- the
/// verified caller's principal fingerprint replaces any client-supplied value. The
/// fingerprint is stable per caller, so a retry keeps the same retry identity.
fn stamp_retired_by(method: Method, caller: Option<&str>) -> Result<Method, String> {
    let Method::RetireSealedRecord { mut request } = method else {
        return Ok(method);
    };
    let caller =
        caller.ok_or("ACCESS_DENIED: retiring a sealed record requires a verified caller")?;
    request.retired_by = medulla_server_api::batch_compile::principal_fingerprint(caller)?;
    Ok(Method::RetireSealedRecord { request })
}

/// A control-lease transition records its verified decider: whatever `decided_by` the client
/// sent is replaced by the fingerprint of the verified caller, or cleared when the request
/// carries none (the store then refuses to consume an `action.approval` lease).
fn stamp_decided_by(method: Method, caller: Option<&str>) -> Result<Method, String> {
    let Method::TransitionControlLease { mut request } = method else {
        return Ok(method);
    };
    request.decided_by = match caller {
        Some(caller) => medulla_server_api::batch_compile::principal_fingerprint(caller)?,
        None => String::new(),
    };
    Ok(Method::TransitionControlLease { request })
}

/// The plan and the checkpoints of a run are kept by native persistence only.
#[cfg(not(feature = "redb"))]
fn refuse_private_publication(method: Method) -> Result<Method, String> {
    let kind = match method {
        Method::PublishCurrentPlan { .. } => "current-plan",
        Method::PublishRunCheckpoint { .. } => "checkpoint",
        other => return Ok(other),
    };
    Err(format!("{kind} publication requires native persistence"))
}

#[cfg(all(test, feature = "redb"))]
mod host_start_tests;

#[cfg(all(test, feature = "redb", feature = "federation-sql"))]
mod source_query_tests;
