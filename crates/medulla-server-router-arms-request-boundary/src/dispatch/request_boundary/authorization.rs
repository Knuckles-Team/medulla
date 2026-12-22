use super::*;
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;

#[derive(Clone, Copy)]
pub struct DispatchAuthority {
    pub state_machine_authorized: bool,
    pub identity_bootstrap: bool,
}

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

fn required_resource_controller_scope(method: &Method) -> Option<&'static str> {
    match method {
        Method::ReserveWorkItemResources { .. }
        | Method::ReleaseWorkItemResources { .. }
        | Method::ReclaimWorkItemResources { .. } => Some("resource:reserve"),
        Method::UpdateResourceHost { .. } => Some("resource:host"),
        _ => None,
    }
}

/// MEDULLA-FINANCE-PRIMITIVES-R015.1.2: the tenant's `TradingPolicy` record is written only
/// with the admin scope `finance:admin` in addition to `finance:records`.
fn required_finance_admin_scope(method: &Method) -> Option<&'static str> {
    match method {
        Method::FinanceRecordPut { kind, .. } if kind.class_name() == "TradingPolicy" => {
            Some("finance:admin")
        }
        _ => None,
    }
}

fn required_capacity_controller_scope(method: &Method) -> Option<&'static str> {
    match method {
        Method::AcquireCapacity { .. }
        | Method::RenewCapacity { .. }
        | Method::ReleaseCapacity { .. }
        | Method::StartCapacity { .. }
        | Method::ReclaimExpiredCapacity { .. } => Some("capacity:lease"),
        // MEDULLA-PLACEMENT-R786.7: revoking another holder's lease is administrative.
        Method::UpdateCapacityCell { .. } | Method::RevokeCapacity { .. } => Some("capacity:admin"),
        // EH-406: the automatic controller's scope. It can only narrow a cell
        // or give back what it narrowed; widening past that is capacity:admin.
        Method::ThrottleCapacityCell { .. } => Some("capacity:throttle"),
        _ => None,
    }
}

/// One controller-scope gate. `authority` names the surface in the refusal text
/// so the caller's message is byte-identical to the inline checks this replaced.
fn enforce_controller_scope(
    req: &Request,
    verified_context: &VerifiedRequestContext,
    required_scope: Option<&str>,
    authority: &str,
) -> Result<(), Box<Response>> {
    let Some(required_scope) = required_scope else {
        return Ok(());
    };
    if verified_context.allows_action(required_scope) || verified_context.allows_action("kg:admin")
    {
        return Ok(());
    }
    medulla_kernel::metrics::process().access_denied();
    Err(Box::new(Response::err(
        req.id,
        format!(
            "ACCESS_DENIED: {authority} authority requires controller scope '{required_scope}'"
        ),
    )))
}

/// The scope a served agent bus method needs (MEDULLA-DURABLE-KERNEL-R095.1003).
fn required_bus_scope(method: &Method) -> Option<&'static str> {
    match method {
        Method::BusRegister { .. } | Method::BusHeartbeat { .. } => Some("bus:write"),
        Method::BusRoster { .. } => Some("bus:read"),
        _ => None,
    }
}

/// Stamp a bus write with the verified tenant and principal
/// (MEDULLA-DURABLE-KERNEL-R095.1002): `BusRegister` stores both on the
/// participant row and `BusHeartbeat` checks the session against them, so a
/// caller can never claim another tenant or principal through the body.
pub(super) fn stamp_bus_identity(method: &mut Method, verified_context: &VerifiedRequestContext) {
    match method {
        Method::BusRegister {
            participant,
            principal,
        } => {
            participant.tenant = verified_context.tenant().to_owned();
            *principal = verified_context.principal().to_owned();
        }
        Method::BusHeartbeat { principal, .. } => {
            *principal = verified_context.principal().to_owned();
        }
        _ => {}
    }
}

/// Refuse a bus method without its scope before any lookup; writes nothing.
fn enforce_bus_scope(
    req: &Request,
    verified_context: &VerifiedRequestContext,
) -> Result<(), Box<Response>> {
    let Some(required_scope) = required_bus_scope(&req.method) else {
        return Ok(());
    };
    if let Method::BusRoster { tenant, .. } = &req.method {
        if tenant != verified_context.tenant() {
            medulla_kernel::metrics::process().access_denied();
            return Err(Box::new(Response::err(
                req.id,
                "ACCESS_DENIED: BusRoster tenant must match verified request tenant",
            )));
        }
    }
    if verified_context.allows_action(required_scope) || verified_context.allows_action("kg:admin")
    {
        return Ok(());
    }
    medulla_kernel::metrics::process().access_denied();
    Err(Box::new(Response::err(
        req.id,
        format!(
            "{}: bus method requires scope '{required_scope}'",
            medulla_types_contract::contract::ServerErrorCode::BusScopeRequired.as_str()
        ),
    )))
}

/// The scope a served memory snapshot method needs (MEDULLA-DURABLE-KERNEL-R085.5).
fn required_memory_scope(method: &Method) -> Option<&'static str> {
    match method {
        Method::ReadMemorySnapshot { .. } | Method::ListMemorySnapshots { .. } => {
            Some("memory:read")
        }
        Method::SyncMemorySnapshot { .. } | Method::SyncMemorySnapshotStore { .. } => {
            Some("memory:write")
        }
        _ => None,
    }
}

/// Refuse a memory snapshot method without its scope before any lookup. The
/// refusal is `MEMSYNC_NOT_AVAILABLE`, the same bytes an absent document gets.
fn enforce_memory_scope(
    req: &Request,
    verified_context: &VerifiedRequestContext,
) -> Result<(), Box<Response>> {
    let Some(required_scope) = required_memory_scope(&req.method) else {
        return Ok(());
    };
    if verified_context.allows_action(required_scope) || verified_context.allows_action("kg:admin")
    {
        return Ok(());
    }
    medulla_kernel::metrics::process().access_denied();
    Err(Box::new(Response::err(
        req.id,
        medulla_types_contract::contract::ServerErrorCode::MemsyncNotAvailable.as_str(),
    )))
}

fn check_resource_and_capacity_controller_scope(
    req: &Request,
    verified_context: &VerifiedRequestContext,
) -> Result<(), Box<Response>> {
    enforce_bus_scope(req, verified_context)?;
    enforce_memory_scope(req, verified_context)?;
    // Resource authority is checked BEFORE capacity authority; a request that
    // violates both must keep reporting the resource refusal.
    enforce_controller_scope(
        req,
        verified_context,
        required_resource_controller_scope(&req.method),
        "resource",
    )?;
    enforce_controller_scope(
        req,
        verified_context,
        required_capacity_controller_scope(&req.method),
        "capacity",
    )?;
    enforce_controller_scope(
        req,
        verified_context,
        required_finance_admin_scope(&req.method),
        "finance",
    )
}

async fn check_resource_and_capacity_scope(
    req: &Request,
    verified_context: &VerifiedRequestContext,
    authority: DispatchAuthority,
) -> Result<(), Box<Response>> {
    if !authority.state_machine_authorized && !authority.identity_bootstrap {
        if matches!(
            &req.method,
            Method::MintWorkItemClaimCapability { .. }
                | Method::VerifyWorkItemClaimCapability { .. }
        ) {
            let capability_authorized = verified_context.allows_action("work:claim-capability")
                || verified_context.allows_action("kg:admin");
            if !capability_authorized {
                medulla_kernel::metrics::process().access_denied();
                return Err(Box::new(Response::err(
                    req.id,
                    "ACCESS_DENIED: WorkItem claim capability requires work:claim-capability",
                )));
            }
        }
        check_resource_and_capacity_controller_scope(req, verified_context)?;
    }
    Ok(())
}

/// The tenant a resource body names, if any. This is a correlation carried by
/// the request body, NOT an authority claim.
fn requested_resource_tenant_ref(method: &Method) -> Option<&str> {
    match method {
        Method::ReserveWorkItemResources { request }
        | Method::ReleaseWorkItemResources { request }
        | Method::ReclaimWorkItemResources { request } => Some(request.tenant_ref.as_str()),
        Method::QueryWorkItemReservation { request }
        | Method::ResourceReservationStatus { request } => Some(request.tenant_ref.as_str()),
        Method::UpdateResourceHost { request } => Some(request.tenant_ref.as_str()),
        _ => None,
    }
}

/// The tenant a capacity body names, if any. This remains a correlation carried
/// by the request body, NOT an authority claim.
fn requested_capacity_tenant_ref(method: &Method) -> Option<&str> {
    match method {
        Method::AcquireCapacity { request } => Some(request.tenant_ref.as_str()),
        Method::RenewCapacity { request }
        | Method::ReleaseCapacity { request }
        | Method::StartCapacity { request } => Some(request.tenant_ref.as_str()),
        Method::RevokeCapacity { request } => Some(request.tenant_ref.as_str()),
        Method::ReclaimExpiredCapacity { request } => Some(request.tenant_ref.as_str()),
        Method::ReconcileCapacity { request } | Method::CapacityStatus { request } => {
            Some(request.tenant_ref.as_str())
        }
        _ => None,
    }
}

/// The tenant a WorkItem body names, if any. This is a correlation carried by
/// the request body, NOT an authority claim.
fn requested_work_item_tenant_ref(method: &Method) -> Option<&str> {
    match method {
        Method::SubmitWorkItem { request } => Some(request.context.tenant_id.as_str()),
        Method::KgDelegate { request } => Some(request.context.tenant_id.as_str()),
        Method::SubmitWorkItems { request } => Some(request.context.tenant_id.as_str()),
        _ => None,
    }
}

/// The tenant a resource/capacity/work-item body names, if any. This is a
/// correlation carried by the request body, NOT an authority claim.
fn requested_tenant_ref(method: &Method) -> Option<&str> {
    requested_resource_tenant_ref(method)
        .or_else(|| requested_capacity_tenant_ref(method))
        .or_else(|| requested_work_item_tenant_ref(method))
}

/// Only `kg:admin`, or an explicitly privileged aggregate READER on the two
/// reconciliation surfaces, may name a tenant other than the verified one.
fn cross_tenant_access_allowed(method: &Method, verified_context: &VerifiedRequestContext) -> bool {
    verified_context.allows_action("kg:admin")
        || (matches!(
            method,
            Method::QueryWorkItemReservation { .. } | Method::ResourceReservationStatus { .. }
        ) && verified_context.allows_action("resource:read:aggregate"))
        || (matches!(
            method,
            Method::ReconcileCapacity { .. } | Method::CapacityStatus { .. }
        ) && verified_context.allows_action("capacity:read:aggregate"))
}

fn check_cross_tenant_scope(
    req: &Request,
    verified_context: &VerifiedRequestContext,
    authority: DispatchAuthority,
) -> Result<(), Box<Response>> {
    if authority.state_machine_authorized || authority.identity_bootstrap {
        return Ok(());
    }
    let names_other_tenant =
        requested_tenant_ref(&req.method).is_some_and(|tenant| tenant != verified_context.tenant());
    if !names_other_tenant || cross_tenant_access_allowed(&req.method, verified_context) {
        return Ok(());
    }
    medulla_kernel::metrics::process().access_denied();
    Err(Box::new(Response::err(
        req.id,
        "ACCESS_DENIED: resource tenant must match verified request tenant",
    )))
}

/// Whether the ledger admits `req`: its policy's action, or -- for an
/// identity op -- any exact scope of the op's authority (the broker reads the
/// IdP directory; the LDAP sync provisions). The identity store re-checks the
/// exact authority, and the provisioning binding, before anything is derived.
fn ledger_allows(
    req: &Request,
    verified_context: &VerifiedRequestContext,
    action: &str,
    mutates: bool,
) -> bool {
    if let Method::Identity { op, .. } = &req.method {
        return op
            .meta()
            .authority
            .scopes()
            .iter()
            .any(|scope| verified_context.allows_method(scope, mutates));
    }
    verified_context.allows_method(action, mutates)
}

/// A `Batch` is admitted only when the caller holds the scope of every inner operation, the
/// same scope that operation's own method requires (MEDULLA-DURABLE-KERNEL-R871). The refusal
/// names the first operation that is not allowed; nothing has run.
fn check_batch_inner_scopes(
    req: &Request,
    verified_context: &VerifiedRequestContext,
    authority: DispatchAuthority,
) -> Result<(), Box<Response>> {
    let Method::Batch { operations } = &req.method else {
        return Ok(());
    };
    if authority.state_machine_authorized || authority.identity_bootstrap {
        return Ok(());
    }
    for (index, operation) in operations.iter().enumerate() {
        let inner = Method::from(operation);
        let policy = medulla_capabilities::policy(&inner);
        if !verified_context.allows_method(policy.authz_action, policy.mutates) {
            medulla_kernel::metrics::process().access_denied();
            return Err(Box::new(Response::err(
                req.id,
                format!(
                    "ACCESS_DENIED: batch operation {index} requires scope '{}'",
                    policy.authz_action
                ),
            )));
        }
    }
    Ok(())
}

/// Whether a method is one of the share operations of `RbacAdmin`.
fn is_share_op(method: &Method) -> bool {
    #[cfg(feature = "security")]
    {
        use medulla_identity_core_types::acl::RbacAdminOp;
        matches!(
            method,
            Method::RbacAdmin {
                op: RbacAdminOp::ShareGrant(_) | RbacAdminOp::ShareRevoke(_)
            }
        )
    }
    #[cfg(not(feature = "security"))]
    {
        let _ = method;
        false
    }
}

pub async fn check_scope_and_admin_authority(
    state: &Arc<RwLock<ServerState>>,
    req: &Request,
    verified_context: &VerifiedRequestContext,
    authority: DispatchAuthority,
    action: &'static str,
    mutates: bool,
) -> Result<(), Box<Response>> {
    check_resource_and_capacity_scope(req, verified_context, authority).await?;
    // The tenant in a resource body is a correlation, not an authority claim.
    // Bind ordinary callers to the verified request tenant before the native
    // backend sees the request.  Only an explicitly privileged aggregate reader
    // (for reconciliation) or `kg:admin` may inspect another tenant's rows.
    check_cross_tenant_scope(req, verified_context, authority)?;
    // A share is authorized by its owner or a `kg:admin` holder inside the share
    // transition, so it is exempt from the admin scope that gates the rest of
    // `RbacAdmin` (MEDULLA-IDENTITY-R023.13.3).
    let share_op = is_share_op(&req.method);
    if !authority.state_machine_authorized
        && !authority.identity_bootstrap
        && !share_op
        && !ledger_allows(req, verified_context, action, mutates)
    {
        medulla_kernel::metrics::process().access_denied();
        #[cfg(feature = "security")]
        timed_read(state).await.isolation.offer_denial(
            verified_context.principal(),
            action,
            "SCOPE_DENIED",
        );
        return Err(Box::new(Response::err(
            req.id,
            format!("ACCESS_DENIED: verified request context lacks required scope '{action}'"),
        )));
    }
    check_batch_inner_scopes(req, verified_context, authority)?;
    if !authority.state_machine_authorized
        && is_admin_authz_action(action)
        && !authority.identity_bootstrap
        && !share_op
    {
        let s = timed_read(state).await;
        let result = require_admin_capability(&s.isolation, req.agent_id.as_deref(), action);
        drop(s);
        if let Err(msg) = result {
            return Err(Box::new(Response::err(req.id, msg)));
        }
    }
    Ok(())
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
            include_submitter: false,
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
