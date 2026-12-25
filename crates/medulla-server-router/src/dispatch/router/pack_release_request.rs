//! The stewardship operation where it reaches a held pack release (MEDULLA-TYPED-PACKS-R107.7).
//!
//! A breaking release waits for one stored change request: the first that a caller with the right
//! to import packs opens for it. Its graph, its id, its opener and its reviewers are written on
//! the hold. Only a decision read from that request ends the hold, and the decision is compared
//! with what the hold says, whatever the operation answered.

use super::*;
use medulla_catalog_source_types::stewardship::{StewardshipOp, PACK_TARGET_PREFIX};
use medulla_catalog_types::connector_pack::contract_version::{HoldDecision, HoldRequest};
use medulla_h_admin::admin;
use medulla_server_graph::dispatch::graph_client::GraphTarget;
use medulla_server_graph_served_methods::dispatch::stewardship::{self, dispatch_stewardship};
use medulla_types::change_request_machine::ChangeRequestState;

/// One stewardship request on its way.
#[derive(Clone, Copy)]
struct Served<'a> {
    state: &'a Arc<RwLock<ServerState>>,
    req: &'a DispatchHeader,
    verified: &'a VerifiedRequestContext,
}

impl<'a> Served<'a> {
    fn target(&self, graph: &'a str) -> GraphTarget<'a> {
        GraphTarget {
            graph,
            req_id: self.req.id,
            caller: self.req.agent_id.as_deref(),
            verified: self.verified,
        }
    }
}

/// Serve one stewardship operation, and give its decision to the pack release that waits for it.
pub(super) async fn serve(
    state: &Arc<RwLock<ServerState>>,
    req: &DispatchHeader,
    verified: &VerifiedRequestContext,
    op: StewardshipOp,
) -> Response {
    let served = Served {
        state,
        req,
        verified,
    };
    let decided = match &op {
        StewardshipOp::OpenChangeRequest { target, .. }
            if target.starts_with(PACK_TARGET_PREFIX) =>
        {
            return match open(served, op).await {
                Ok(response) => response,
                Err(refusal) => Response::err(req.id, refusal),
            };
        }
        StewardshipOp::Apply { request_id } => {
            Some((request_id.clone(), ChangeRequestState::Applied))
        }
        StewardshipOp::Review {
            request_id,
            approve: false,
            ..
        } => Some((request_id.clone(), ChangeRequestState::Rejected)),
        _ => None,
    };
    let answered = dispatch_stewardship(state, served.target(&req.graph), op).await;
    let Some((request_id, decided)) = decided else {
        return answered;
    };
    let refused = answered.refusal_text().is_some();
    match settle(served, &request_id, decided).await {
        // A repeat after a crash is refused by the machine of the request, and still gives the
        // decision its effect. Whatever keeps it from that is not what the caller asked.
        Err(refusal) if !refused => Response::err(req.id, refusal),
        _ => answered,
    }
}

/// Open the change request of a pack release and let the held release wait for it.
async fn open(served: Served<'_>, op: StewardshipOp) -> Result<Response, String> {
    let Served {
        state,
        req,
        verified,
    } = served;
    let StewardshipOp::OpenChangeRequest {
        target: pack,
        proposed_digest,
        scopes,
    } = &op
    else {
        return Ok(dispatch_stewardship(state, served.target(&req.graph), op).await);
    };
    admin::require_release_requester(state, verified).await?;
    let request_id = stewardship::change_request_id(verified.tenant(), pack, proposed_digest);
    let scopes = scopes.clone();
    // The request of another graph is only replaced when it is gone.
    let awaited = admin::awaited_request(state, verified, pack, proposed_digest).await?;
    let elsewhere = awaited.filter(|awaited| {
        (awaited.graph.as_str(), awaited.request_id.as_str()) != (&req.graph, &request_id)
    });
    let gone = match elsewhere {
        Some(awaited) => {
            let other = served.target(&awaited.graph);
            if !stewardship::request_is_gone(state, &other, &awaited.request_id).await {
                return Err(awaited.conflict());
            }
            Some(awaited)
        }
        None => None,
    };
    let target = served.target(&req.graph);
    let answered = dispatch_stewardship(state, served.target(&req.graph), op).await;
    if answered.refusal_text().is_some() {
        return Ok(answered);
    }
    let stored = stewardship::change_request(state, &target, &request_id).await?;
    let request = HoldRequest {
        graph: req.graph.clone(),
        request_id,
        opened_by: stored.opened_by,
        reviewers: stored.request.reviewers.clone(),
    };
    let bound = admin::awaited_request(
        state,
        verified,
        &stored.request.target,
        &stored.request.proposed_digest,
    )
    .await?;
    if bound.as_ref() == Some(&request) {
        return Ok(answered);
    }
    // The request may have been stored before. Then its caller vouches only for its own, that
    // nobody judged yet and that names the reviewers of today.
    let reviewers = stewardship::current_reviewers(state, &target, &scopes).await?;
    if request.opened_by != verified.agent_id()
        || stored.request.state != ChangeRequestState::Open
        || request.reviewers != reviewers
    {
        return Err(format!(
            "CONFLICT: the change request '{}' was opened by somebody else, is decided or names \
             other reviewers; open one in another graph for the held release",
            request.request_id
        ));
    }
    admin::bind_held_release(state, req.id, verified, &stored.request, request, gone).await?;
    Ok(answered)
}

/// Give the decision on change request `request_id` to the pack release that waits for it, when the
/// request is in the state `decided`.
async fn settle(
    served: Served<'_>,
    request_id: &str,
    decided: ChangeRequestState,
) -> Result<(), String> {
    let Served {
        state,
        req,
        verified,
    } = served;
    let target = served.target(&req.graph);
    let stored = stewardship::change_request(state, &target, request_id).await?;
    let request = stored.request;
    if request.state != decided || !request.target.starts_with(PACK_TARGET_PREFIX) {
        return Ok(());
    }
    let decision = HoldDecision {
        request: HoldRequest {
            graph: req.graph.clone(),
            request_id: request_id.to_string(),
            opened_by: stored.opened_by,
            reviewers: request.reviewers.clone(),
        },
        approved: decided == ChangeRequestState::Applied,
        decided_by: stored.decided_by.unwrap_or_default(),
        principal: verified.agent_id().to_string(),
    };
    if !decision.approved {
        let reason = stored.reason.as_deref();
        return admin::reject_held_release(state, req.id, verified, &request, decision, reason)
            .await;
    }
    match admin::activate_held_release(state, req.id, verified, &request, decision).await {
        // MEDULLA-MEDIA-VOCAB-R001.102.2: a released pack that declares `Bookmark` authors the
        // tenant's `bookmark` semantic binding.
        #[cfg(all(feature = "ann-redb", feature = "query"))]
        Ok(Some(_)) => {
            let connector = request.target.strip_prefix(PACK_TARGET_PREFIX);
            super::bookmark_binding::author_on_pack_activation(
                state,
                &req.graph,
                verified,
                connector.unwrap_or(&request.target),
            )
            .await
        }
        Ok(_) => Ok(()),
        Err(refusal) if refusal.starts_with("PACK_RELEASE_NOT_HELD") => Ok(()),
        Err(refusal) => Err(refusal),
    }
}
