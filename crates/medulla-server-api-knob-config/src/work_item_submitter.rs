//! Who submits or cancels a WorkItem (MEDULLA-IDENTITY-R763.2, MEDULLA-IDENTITY-R763.5).
//!
//! The engine writes it onto the request before consensus, from the verified request context.
//! A replica applies the logged value and never computes one from its own caller.

use medulla_protocol_types::protocol::Method;
use medulla_result_types::epistemic_operations::{WorkItemActor, WorkItemSubmitter};
use medulla_work_types_orchestration::native_control::SubmitWorkItemRequest;

use crate::authority_context::VerifiedRequestContext;

fn submissions(method: &Method) -> &[SubmitWorkItemRequest] {
    match method {
        Method::SubmitWorkItem { request } => std::slice::from_ref(request.as_ref()),
        Method::SubmitWorkItems { request } => &request.requests,
        _ => &[],
    }
}

/// Refuse a submit or cancel that names its own actor.
pub fn refuse_client_actor(method: &Method) -> Result<(), String> {
    if submissions(method)
        .iter()
        .any(|request| request.submitter.is_some())
    {
        return Err("INVALID_ARGUMENT: submitter is written by the engine".to_string());
    }
    if let Method::CancelWorkItem {
        canceller: Some(_), ..
    } = method
    {
        return Err("INVALID_ARGUMENT: canceller is written by the engine".to_string());
    }
    if let Method::RecoverWorkItemLease {
        recoverer: Some(_), ..
    } = method
    {
        return Err("INVALID_ARGUMENT: recoverer is written by the engine".to_string());
    }
    if let Method::DeleteRunCheckpoints {
        remover: Some(_), ..
    } = method
    {
        return Err("INVALID_ARGUMENT: remover is written by the engine".to_string());
    }
    Ok(())
}

/// Refuse to commit a submit or cancel no verified context has stamped.
pub fn require_actor(method: &Method) -> Result<(), String> {
    if submissions(method)
        .iter()
        .any(|request| request.submitter.is_none())
    {
        return Err("ACCESS_DENIED: a WorkItem submit has no verified submitter".to_string());
    }
    if let Method::CancelWorkItem {
        canceller: None, ..
    } = method
    {
        return Err("ACCESS_DENIED: a WorkItem cancel has no verified caller".to_string());
    }
    if let Method::RecoverWorkItemLease {
        recoverer: None, ..
    } = method
    {
        return Err("ACCESS_DENIED: a lease recovery has no verified caller".to_string());
    }
    if let Method::DeleteRunCheckpoints { remover: None, .. } = method {
        return Err("ACCESS_DENIED: a checkpoint deletion has no verified caller".to_string());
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

/// The right on all items of the tenant that `method` would use, `None` when it uses none: a
/// cancel, a lease recovery and a checkpoint deletion need Admin, a dependency on an item needs the right to read it.
pub fn wanted_right(method: &Method) -> Option<medulla_identity_core_types::acl::RbacAction> {
    use medulla_identity_core_types::acl::RbacAction;
    if matches!(
        method,
        Method::CancelWorkItem { .. }
            | Method::RecoverWorkItemLease { .. }
            | Method::DeleteRunCheckpoints { .. }
    ) {
        return Some(RbacAction::Admin);
    }
    submissions(method)
        .iter()
        .any(|request| !request.depends_on.is_empty())
        .then_some(RbacAction::Read)
}

/// Write the verified caller onto every item `method` submits, and onto a cancel. `any_item`
/// says whether the caller holds the [`wanted_right`].
pub fn stamp_actor(method: &mut Method, context: &VerifiedRequestContext, any_item: bool) {
    let WorkItemSubmitter { principal, tenant } = submitter_of(context);
    let actor = Some(Box::new(WorkItemActor {
        principal,
        tenant,
        any_item,
    }));
    let requests = match method {
        Method::SubmitWorkItem { request } => std::slice::from_mut(request.as_mut()),
        Method::SubmitWorkItems { request } => request.requests.as_mut_slice(),
        Method::CancelWorkItem { canceller, .. } => {
            *canceller = actor;
            return;
        }
        Method::RecoverWorkItemLease { recoverer, .. } => {
            *recoverer = actor;
            return;
        }
        Method::DeleteRunCheckpoints { remover, .. } => {
            *remover = actor;
            return;
        }
        _ => return,
    };
    for request in requests {
        request.submitter.clone_from(&actor);
    }
}
