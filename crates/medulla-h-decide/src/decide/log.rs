//! `Method::DecisionLog`: the statistical decision log.
//!
//! Served by [`super::stat_log`] in a build with the `decide` feature; a build
//! without it answers a typed refusal naming the feature.

use medulla_h_decide_base::decide::SharedState;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

/// Commit, evaluate or read the decision log.
pub async fn handle_decision_log(
    state: &SharedState,
    req_id: u64,
    verified: &VerifiedRequestContext,
    op: medulla_decision_types_decision_fixtures::decision::statistical::log::DecisionLogOp,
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
