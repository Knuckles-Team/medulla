//! `Method::DecisionLog`: the statistical decision log.
//!
//! Served by [`super::stat_log`] in a build with the `decide` feature; a build
//! without it answers a typed refusal naming the feature.

use medulla_handler_decide_ladder::decide::SharedState;
use medulla_protocol_contracts::support_04::Response;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;

/// Commit, evaluate or read the decision log.
pub async fn handle_decision_log(
    state: &SharedState,
    req_id: u64,
    verified: &VerifiedRequestContext,
    op: medulla_decision_run_types::decision::statistical::log::DecisionLogOp,
) -> Response {
    #[cfg(feature = "decide")]
    {
        super::stat_log_serve::handle_log(state, req_id, verified, op).await
    }
    #[cfg(not(feature = "decide"))]
    {
        let _ = (state, verified, op);
        Response::err(req_id, "DecisionLog requires the `decide` feature")
    }
}
