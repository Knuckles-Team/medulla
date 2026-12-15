//! The chokepoint's request-bound checks that stay in the dispatch crate.
//!
//! The one served-method admission chain — `check_scope_and_admin_authority`
//! with its ledger, controller-scope, cross-tenant, batch-inner-scope and
//! admin-capability steps — is defined once in
//! `medulla_server_auth::access::served_admission` (MEDULLA-IDENTITY-R764.3),
//! so every serving surface and this crate's preamble run the same code. What
//! remains here needs the crates the chain's home cannot depend on: the
//! agent-run delegation record is read through the served graph dispatch
//! (`medulla_server_graph`), and the submit context is bound against the
//! WorkItem delegation kernel (`medulla_h_jobs`). Both are request-shape
//! bindings for the protocol path, not admission decisions.

use super::*;
use medulla_server_auth::access::served_admission::DispatchAuthority;
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;

/// Bind the generated WorkItem command context to the already verified carrier.
/// The command carries a full GOC-15 `RequestContext` for durable provenance,
/// but it is not a second authority: tenant, graph, agent, audience, policy,
/// and every downstream scope must be derived from (or narrower than) the
/// authenticated envelope before the command can be proposed or committed.
fn validate_submit_context(
    graph: &str,
    context: &medulla_result_types::epistemic_operations::RequestContext,
    verified_context: &VerifiedRequestContext,
) -> Result<(), String> {
    if context.schema_version
        != medulla_result_types::epistemic_operations::RequestContextSchemaVersion::V2
    {
        return Err(
            "INVALID_ARGUMENT: SubmitWorkItem context schema_version is unsupported".to_string(),
        );
    }
    if context.graph != graph {
        return Err(
            "INVALID_ARGUMENT: SubmitWorkItem context graph does not match request graph"
                .to_string(),
        );
    }
    // The tenant/agent/audience/policy_version identity check is the one comparison
    // every request boundary shares -- both this native `SubmitWorkItem` command
    // binding and the `kg-delegate` context validation
    // (`medulla_h_jobs::delegation::validate_request_context`) run the exact same
    // four-field comparison over the same verified-authority carrier before going on
    // to check their own request's time window / scope bounds, which ARE
    // surface-specific and stay local to each caller. `context_matches_verified_authority`
    // is defined once, in `handlers::delegation` (its `pub(crate)` home), and called
    // from both boundaries.
    if !medulla_h_jobs::delegation::context_matches_verified_authority(context, verified_context) {
        return Err(
            "ACCESS_DENIED: SubmitWorkItem context does not match verified request authority"
                .to_string(),
        );
    }
    if !submit_context_within_carrier_bounds(context, verified_context) {
        return Err("SubmitWorkItem context violates the verified carrier bounds".to_string());
    }
    Ok(())
}

fn submit_context_within_carrier_bounds(
    context: &medulla_result_types::epistemic_operations::RequestContext,
    verified_context: &VerifiedRequestContext,
) -> bool {
    !context.request_id.trim().is_empty()
        && !context.subject_id.trim().is_empty()
        && !context.trace_id.trim().is_empty()
        && !context
            .scopes
            .iter()
            .any(|scope| scope.trim().is_empty() || !verified_context.allows_action(scope))
        && context.expires_at_ms >= context.issued_at_ms
}

/// Every carrier context a submit method asserts, in the order the inline
/// checks validated them: the envelope's own context first, then each child's.
/// That order is load-bearing — a batch invalid at both levels must keep
/// reporting the envelope's failure.
fn submit_work_item_contexts(
    method: &Method,
) -> Vec<&medulla_result_types::epistemic_operations::RequestContext> {
    match method {
        Method::SubmitWorkItem { request } => vec![&request.context],
        Method::KgDelegate { request } => vec![&request.context],
        Method::SubmitWorkItems { request } => std::iter::once(&request.context)
            .chain(request.requests.iter().map(|child| &child.context))
            .collect(),
        _ => Vec::new(),
    }
}

pub fn check_submit_work_item_context(
    req: &Request,
    verified_context: &VerifiedRequestContext,
    authority: DispatchAuthority,
) -> Result<(), Box<Response>> {
    if authority.state_machine_authorized || authority.identity_bootstrap {
        return Ok(());
    }
    for context in submit_work_item_contexts(&req.method) {
        if let Err(error) = validate_submit_context(&req.graph, context, verified_context) {
            return Err(Box::new(Response::err(req.id, error)));
        }
    }
    Ok(())
}

/// MEDULLA-IDENTITY-R742: a WorkItem that names an agent-run delegation in its `delegation_id`
/// metadata runs only while that delegation is active. A submit naming a revoked, expired or
/// no-longer-held delegation, and a reclaim (a `ClaimWorkItem` naming the item) of an item whose
/// delegation has since lapsed, refuse `DELEGATION_INVALID` before anything is written. The record
/// is read tenant-keyed: a record of another tenant and an id with no record both leave the item
/// ungated, so the refusal is no existence oracle. A `delegation_id` with no agent-run record is
/// another delegation family's identifier and is not this gate's concern.
pub async fn check_agent_run_delegation(
    state: &Arc<RwLock<ServerState>>,
    req: &Request,
    verified_context: &VerifiedRequestContext,
    authority: DispatchAuthority,
) -> Result<(), Box<Response>> {
    if authority.state_machine_authorized || authority.identity_bootstrap {
        return Ok(());
    }
    let mut named: Vec<(String, String)> = Vec::new();
    match &req.method {
        Method::SubmitWorkItem { request } => {
            named.extend(submitted_delegation(request));
        }
        Method::SubmitWorkItems { request } => {
            named.extend(request.requests.iter().filter_map(submitted_delegation));
        }
        Method::ClaimWorkItem { request } => {
            if let Some(work_item_id) = request.work_item_id.as_ref() {
                named.extend(
                    item_delegation(
                        state,
                        req,
                        verified_context,
                        &request.tenant_ref,
                        work_item_id,
                    )
                    .await,
                );
            }
        }
        _ => {}
    }
    for (tenant, delegation_id) in named {
        if agent_run_lapsed(state, &tenant, &delegation_id).await {
            return Err(Box::new(Response::err(
                req.id,
                "DELEGATION_INVALID: the agent-run delegation is not active",
            )));
        }
    }
    Ok(())
}

/// `(tenant, delegation_id)` a submitted item names in its metadata.
fn submitted_delegation(
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
) -> Option<(String, String)> {
    let delegation_id = request.metadata.get("delegation_id")?.as_str()?;
    Some((request.context.tenant_id.clone(), delegation_id.to_string()))
}

/// `(tenant, delegation_id)` of a stored item, read through the served `GetWorkItem` under the
/// caller's own identity. An item the caller cannot read names no delegation here; the claim
/// itself then applies its own rules.
async fn item_delegation(
    state: &Arc<RwLock<ServerState>>,
    req: &Request,
    verified_context: &VerifiedRequestContext,
    tenant: &str,
    work_item_id: &str,
) -> Option<(String, String)> {
    use medulla_protocol_types_result_contract::support_04::ResultPayload;
    let response = medulla_server_graph::dispatch::graph_pipeline::dispatch_graph_op(
        state,
        &req.graph,
        req.id,
        req.agent_id.as_deref(),
        verified_context,
        Method::GetWorkItem {
            tenant: tenant.to_string(),
            work_item_id: work_item_id.to_string(),
        },
    )
    .await;
    let Some(ResultPayload::Raw(bytes)) = response.result else {
        return None;
    };
    let view = rmp_serde::from_slice::<
        Option<medulla_work_types_orchestration::work_item_read::WorkItemView>,
    >(&bytes)
    .ok()
    .flatten()?;
    let delegation_id = view.metadata.get("delegation_id")?.as_str()?.to_string();
    Some((tenant.to_string(), delegation_id))
}

/// Whether `delegation_id` is an agent-run record of `tenant` that is no longer active: revoked,
/// expired on the engine clock, its principal inactive, or an operation the principal no longer
/// holds.
#[cfg(feature = "security")]
async fn agent_run_lapsed(
    state: &Arc<RwLock<ServerState>>,
    tenant: &str,
    delegation_id: &str,
) -> bool {
    use {
        medulla_identity_core_types::identity::DelegationKind,
        medulla_identity_core_types::identity::DelegationStanding,
    };
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let found = timed_read(state)
        .await
        .isolation
        .rbac()
        .identity_store()
        .delegation_state(
            delegation_id,
            tenant,
            now_ms,
            &medulla_capabilities::scopes::ScopeRegistry,
        );
    found.is_some_and(|delegation| {
        delegation.record.kind == DelegationKind::AgentRun
            && !(delegation.standing == DelegationStanding::Active
                && delegation.principal_active
                && delegation.holds_tool_scope)
    })
}

#[cfg(not(feature = "security"))]
async fn agent_run_lapsed(
    _state: &Arc<RwLock<ServerState>>,
    _tenant: &str,
    _delegation_id: &str,
) -> bool {
    false
}
