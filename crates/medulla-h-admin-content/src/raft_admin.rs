//! Raft cluster-membership ADMIN RPC (CONCEPT:MEDULLA-KG.storage.kg-kg-2 —
//! `cluster_deployment.md` §5 item 2).
//!
//! `MultiRaft::add_group_learner` / `change_group_voters` (src/raft/multi.rs) already
//! implement the openraft add-learner / change-membership lifecycle — they simply had
//! NO external caller, so a fresh node could never actually be attached to a LIVE
//! cluster outside the in-process test harness. This module is that caller:
//! `Method::RaftAddLearner` / `Method::RaftChangeMembership`. Always declared (like
//! `placement`); the real answer is `raft`-gated (the only build where `MultiRaft`
//! exists), and a non-raft build answers a clean typed error.

#[cfg(feature = "raft")]
use medulla_raft::raft::RaftStateExt;
use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
#[cfg(feature = "raft")]
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::state::ServerState;

#[cfg(feature = "raft")]
enum RaftAdminOp {
    AddLearner { node_id: u64, addr: String },
    ChangeMembership { voters: Vec<u64> },
}

/// Serve one Raft membership operation against the multi-raft handle (leader-only).
#[cfg(feature = "raft")]
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-h-compute's router modules).
#[allow(clippy::result_large_err)]
pub async fn try_handle(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    method: Method,
) -> Result<Response, Method> {
    let (group, op) = match method {
        Method::RaftAddLearner {
            group,
            node_id,
            addr,
        } => (
            group.unwrap_or(medulla_direct_state::direct_state::DEFAULT_GROUP),
            RaftAdminOp::AddLearner { node_id, addr },
        ),
        Method::RaftChangeMembership { group, voters } => (
            group.unwrap_or(medulla_direct_state::direct_state::DEFAULT_GROUP),
            RaftAdminOp::ChangeMembership { voters },
        ),
        other => return Err(other),
    };

    let (multi, standalone_raft) = {
        let current = state.read().await;
        (current.multi_raft(), current.raft.is_some())
    };
    let Some(multi) = multi else {
        return Ok(Response::err(
            req_id,
            if standalone_raft {
                "CLUSTER_CONFIGURATION_INVALID: MultiRaft membership authority is required"
            } else {
                "RAFT_NOT_CONFIGURED: this node is not running a Raft cluster"
            },
        ));
    };

    if multi.group(group).await.is_none() {
        return Ok(Response::stale_route(
            req_id,
            "__raft_membership__",
            group,
            0,
            None,
            "raft group is not running on this node",
        ));
    }
    // EH-534: any member accepts the change; `MultiRaft` follows the group's
    // current leader (forwarding over the peer channel) instead of redirecting.

    let declared = raft_admin_result(&op);
    let result = match op {
        RaftAdminOp::AddLearner { node_id, addr } => {
            multi.add_group_learner(group, node_id, addr).await
        }
        RaftAdminOp::ChangeMembership { voters } => {
            let voters: std::collections::BTreeSet<u64> = voters.into_iter().collect();
            multi.change_group_voters(group, voters).await
        }
    };
    match result {
        Ok(()) => Ok(Response::ok(req_id, declared(true))),
        Err(e) => Ok(Response::err(req_id, e)),
    }
}

/// The declared result a successful membership change answers with.
#[cfg(feature = "raft")]
fn raft_admin_result(op: &RaftAdminOp) -> fn(bool) -> ResultPayload {
    match op {
        RaftAdminOp::AddLearner { .. } => {
            ResultPayload::scalar::<
                medulla_protocol_types_result_contract::result_contract::cluster::RaftAddLearner,
            >
        }
        RaftAdminOp::ChangeMembership { .. } => ResultPayload::scalar::<
            medulla_protocol_types_result_contract::result_contract::cluster::RaftChangeMembership,
        >,
    }
}

/// Refuse every Raft membership operation: this build has no `raft` feature.
#[cfg(not(feature = "raft"))]
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-h-compute's router modules).
#[allow(clippy::result_large_err)]
pub async fn try_handle(
    _state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    method: Method,
) -> Result<Response, Method> {
    match method {
        Method::RaftAddLearner { .. } | Method::RaftChangeMembership { .. } => Ok(Response::err(
            req_id,
            "ENGINE_UNAVAILABLE: raft cluster membership admin requires the raft feature",
        )),
        other => Err(other),
    }
}
