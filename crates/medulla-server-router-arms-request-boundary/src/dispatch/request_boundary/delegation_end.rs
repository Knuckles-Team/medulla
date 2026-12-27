//! What a run needs to move the end of its own delegation, and the end that comes with the run
//! (MEDULLA-IDENTITY-R742.5).
//!
//! The rights are rows of the identity store; approvals and work items are rows of a graph. The
//! facts of the graph are read here, once, after the request was admitted. The store compares
//! them with its own record and moves the end in one commit.

use medulla_identity_core_types::identity::{
    DelegationExtend, DelegationExtensionFacts, DelegationRunItem, MAX_EXTENSION_APPROVALS,
};
use medulla_server_graph::dispatch::graph_pipeline::{
    control_lease_for_engine, work_item_for_engine, GraphOpContext,
};
use medulla_work_types_orchestration::control_lease::{ControlLeaseStatus, ControlLeaseView};

use super::*;

const APPROVAL_NOT_OPEN: &str = "APPROVAL_NOT_OPEN: no open approval of this run has this id";
/// The kind of a control lease that asks a person about one act of a run.
const APPROVAL_KIND: &str = "action.approval";

/// The item of the run, while it is not at its end and names the delegation.
async fn open_item(
    state: &Arc<RwLock<ServerState>>,
    ctx: GraphOpContext<'_>,
    delegation_id: &str,
    work_item_id: &str,
) -> bool {
    let tenant = ctx.verified_context.tenant();
    let item = work_item_for_engine(state, ctx, tenant, work_item_id).await;
    item.is_some_and(|item| {
        let named = item.metadata.get("delegation_id");
        !item.status.is_terminal() && named.and_then(|id| id.as_str()) == Some(delegation_id)
    })
}

/// Whether the run whose WorkItem is `item` goes on. An item that is gone or can not be read is
/// not known to.
pub async fn run_goes_on(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    context: &VerifiedRequestContext,
    delegation_id: &str,
    item: &DelegationRunItem,
) -> bool {
    let ctx = GraphOpContext {
        graph_name: &item.graph,
        req_id,
        caller: Some(context.agent_id()),
        verified_context: context,
    };
    open_item(state, ctx, delegation_id, &item.work_item_id).await
}

/// When `lease` ends, if it is an open approval of the run `run_id`.
fn open_approval(lease: &ControlLeaseView, run_id: &str, now_ms: u64) -> Option<u64> {
    let of_run = lease.grant.get("run_id").and_then(|run| run.as_str()) == Some(run_id);
    let open = lease.kind == APPROVAL_KIND && lease.status == ControlLeaseStatus::Active;
    (open && of_run && lease.hard_expires_at_ms > now_ms).then_some(lease.hard_expires_at_ms)
}

/// Read what [`DelegationExtensionFacts`] says for `request`, or the refusal.
pub async fn facts(
    state: &Arc<RwLock<ServerState>>,
    req: &Request,
    context: &VerifiedRequestContext,
    request: &DelegationExtend,
) -> Result<DelegationExtensionFacts, String> {
    let unusable = || delegated_actor::DELEGATION_UNUSABLE.to_string();
    let claim = context.delegation_claim();
    let run = context.acting_host().and_then(|host| host.run.as_ref());
    let (Some(claim), Some(run)) = (claim, run) else {
        return Err(unusable());
    };
    if claim != request.delegation_id || context.tenant() != request.tenant {
        return Err(unusable());
    }
    if request.approval_ids.len() > MAX_EXTENSION_APPROVALS {
        return Err(format!(
            "INVALID_ARGUMENT: a request names at most {MAX_EXTENSION_APPROVALS} approvals"
        ));
    }
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let first_lifetime_ms = {
        let state = timed_read(state).await;
        let scopes = medulla_capabilities::scopes::ScopeRegistry;
        let found = state
            .isolation
            .delegation_state(claim, context.tenant(), now_ms, &scopes);
        let found = found.ok().flatten().ok_or_else(unusable)?;
        found.record.first_lifetime_ms()
    };
    if request.remaining_work_ms > first_lifetime_ms {
        return Err(format!(
            "INVALID_ARGUMENT: remaining_work_ms is at most {first_lifetime_ms}, the lifetime the \
             delegation was recorded with"
        ));
    }
    let reading = || GraphOpContext {
        graph_name: &req.graph,
        req_id: req.id,
        caller: req.agent_id.as_deref(),
        verified_context: context,
    };
    if !open_item(state, reading(), claim, &request.work_item_id).await {
        return Err(unusable());
    }
    let mut approvals_end_ms = None;
    for id in &request.approval_ids {
        let lease = control_lease_for_engine(state, reading(), context.tenant(), id).await;
        let end = lease.and_then(|lease| open_approval(&lease, &run.run_id, now_ms));
        approvals_end_ms = approvals_end_ms.max(Some(end.ok_or(APPROVAL_NOT_OPEN)?));
    }
    let knobs = medulla_server_api_knob_config::knob_config::knobs();
    Ok(DelegationExtensionFacts {
        acting_under: claim.to_string(),
        run_item: DelegationRunItem {
            graph: req.graph.clone(),
            work_item_id: request.work_item_id.clone(),
        },
        approvals_end_ms,
        longest_ms: knobs.control_lease_question_max_secs.saturating_mul(1_000),
    })
}
