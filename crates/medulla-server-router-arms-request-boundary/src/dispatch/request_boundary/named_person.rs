//! Who approves, reviews or releases is the verified caller (MEDULLA-IDENTITY-R760.39).
//!
//! Some requests name the person who decides, and the engine stores that name or decides by it.
//! The name is checked here, before anything reads the request: it is the caller, and the caller
//! is a person in a session of their own. A run on behalf of a person is not that person.

use medulla_decision_run_types::decision::statistical::log::DecisionLogOp;
use medulla_decision_run_types::decision::statistical::retrieval::LearningWrite;
use medulla_protocol_types::protocol::Method;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

/// The code a foreign name is refused with, and the name.
fn decider(method: &Method) -> Option<(&'static str, &str)> {
    const DENIED: &str = "ACCESS_DENIED";
    match method {
        Method::PolicySourceBind { request } => {
            // The bind refuses one that names nobody with its own code.
            Some((DENIED, request.approver.as_str())).filter(|(_, name)| !name.trim().is_empty())
        }
        Method::FinanceOrderPromote { request } => {
            let code = "ORDER_PROMOTION_VETOED";
            request.approver.as_deref().map(|name| (code, name))
        }
        Method::DecisionLog { op } => match op.as_ref() {
            DecisionLogOp::Learn {
                write: LearningWrite::RecordPolicyReview { review, .. },
                ..
            } => Some((DENIED, review.reviewer.as_str())),
            _ => None,
        },
        _ => None,
    }
}

/// Whether `method` approves something in the name of its caller. Every kind of approval the
/// engine records is named here or in `approves` of its operations; a new one is added with it.
/// Carrying out what a stored approval allows is no approval.
fn approves(method: &Method) -> bool {
    use medulla_source_types::lifecycle::ProposalDecision;
    match method {
        Method::DecisionLog { op } => op.approves(),
        Method::RbacElevation { op, .. } => op.approves(),
        Method::GovernedChange { op, .. } => op.approves(),
        Method::Stewardship { op } => op.approves(),
        Method::FrictionReport { op } => op.approves(),
        Method::HarnessEdit { op } => op.approves(),
        Method::ProposalDecide { request } => request.decision == ProposalDecision::Approve,
        Method::AccessRequestDecide { approve, .. } => *approve,
        Method::ApproveEntityLink { .. } => true,
        _ => false,
    }
}

/// Refuse a request that names somebody else as the one who decides, and one a service, an
/// agent or a run sends in the place of a person.
pub(super) fn check(method: &Method, caller: &VerifiedRequestContext) -> Result<(), String> {
    if approves(method) && caller.acts_for_another() {
        return Err(
            "ACCESS_DENIED: a run approves nothing in the name of its person; the person \
                    approves in a session of their own"
                .to_string(),
        );
    }
    let Some((code, name)) = decider(method) else {
        return Ok(());
    };
    if !caller.is_person_in_session() {
        return Err(format!(
            "{code}: a person decides this, not a service, an agent or a run"
        ));
    }
    if name != caller.principal() {
        return Err(format!(
            "{code}: the one who decides is the verified caller, not somebody the request names"
        ));
    }
    Ok(())
}
