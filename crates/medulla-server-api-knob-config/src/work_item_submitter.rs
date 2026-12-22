//! The verified submitter of a WorkItem (MEDULLA-IDENTITY-R763.2).
//!
//! The engine writes it onto a submit before consensus, from the verified request context.
//! A replica applies the logged value and never computes one from its own caller.

use medulla_protocol_types::protocol::Method;
use medulla_result_types::epistemic_operations::WorkItemSubmitter;
use medulla_work_types_orchestration::native_control::SubmitWorkItemRequest;

use crate::authority_context::VerifiedRequestContext;

fn submissions(method: &Method) -> &[SubmitWorkItemRequest] {
    match method {
        Method::SubmitWorkItem { request } => std::slice::from_ref(request.as_ref()),
        Method::SubmitWorkItems { request } => &request.requests,
        _ => &[],
    }
}

/// Refuse a submit that names its own submitter.
pub fn refuse_client_submitter(method: &Method) -> Result<(), String> {
    if submissions(method)
        .iter()
        .any(|request| request.submitter.is_some())
    {
        return Err("INVALID_ARGUMENT: submitter is written by the engine".to_string());
    }
    Ok(())
}

/// Refuse to commit a submit no verified context has stamped.
pub fn require_submitter(method: &Method) -> Result<(), String> {
    if submissions(method)
        .iter()
        .any(|request| request.submitter.is_none())
    {
        return Err("ACCESS_DENIED: a WorkItem submit has no verified submitter".to_string());
    }
    Ok(())
}

/// The submitter `context` stands for: its principal, which under a delegation is the
/// delegation's, and its tenant.
pub fn submitter_of(context: &VerifiedRequestContext) -> WorkItemSubmitter {
    WorkItemSubmitter {
        principal: context.principal().to_string(),
        tenant: context.tenant().to_string(),
    }
}

/// Write the verified submitter onto every item `method` submits.
pub fn stamp_submitter(method: &mut Method, context: &VerifiedRequestContext) {
    let requests = match method {
        Method::SubmitWorkItem { request } => std::slice::from_mut(request.as_mut()),
        Method::SubmitWorkItems { request } => request.requests.as_mut_slice(),
        _ => return,
    };
    for request in requests {
        request.submitter = Some(Box::new(submitter_of(context)));
    }
}
