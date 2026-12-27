use super::*;
use medulla_server_graph::dispatch::graph_pipeline::GraphOpContext;
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;
use medulla_types_contract::plan_step::{PlanStepStart, StepAgent, PLAN_NOT_BOUND, PLAN_STEP_KEY};
use medulla_work_types_orchestration::orchestration::workflows::{
    WorkflowLifecycle, WorkflowRegistryOp,
};
use std::collections::BTreeSet;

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
        return Err(
            "ACCESS_DENIED: SubmitWorkItem context violates the verified carrier bounds"
                .to_string(),
        );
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
            .any(|scope| scope.trim().is_empty() || !verified_context.passes_on(scope))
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
    if verified_context.allows_action(required_scope) || verified_context.is_administrator() {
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
    if verified_context.allows_action(required_scope) || verified_context.is_administrator() {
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
    if verified_context.allows_action(required_scope) || verified_context.is_administrator() {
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
                || verified_context.is_administrator();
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
    verified_context.is_administrator()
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
            verified_context.scope_refusal(action),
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

/// What a work item says about its own start: the delegation it runs under and the step of a plan
/// it is.
struct StartClaims {
    tenant: String,
    delegation: Option<NamedDelegation>,
    plan_step: Option<serde_json::Value>,
}

/// The delegation a work item names.
struct NamedDelegation {
    id: String,
    /// Whether `KgDelegate` made the item, whose id needs no record.
    of_kg_delegate: bool,
}

impl StartClaims {
    fn of<'a>(tenant: &str, stated: impl Fn(&str) -> Option<&'a serde_json::Value>) -> Self {
        Self {
            tenant: tenant.to_string(),
            delegation: stated("delegation_id").map(|id| NamedDelegation {
                // Another value than a text is no id of a record.
                id: id.as_str().unwrap_or_default().to_string(),
                of_kg_delegate: false,
            }),
            plan_step: stated(PLAN_STEP_KEY).cloned(),
        }
    }

    fn submitted(
        request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
    ) -> Self {
        Self::of(&request.context.tenant_id, |key| request.metadata.get(key))
    }

    /// The claims of a stored item. The engine reads it with its content whoever submitted it, so
    /// a caller that sees less of the item still meets these checks. An item the caller cannot
    /// reach claims nothing here; the claim itself then applies its own rules.
    async fn stored(
        state: &Arc<RwLock<ServerState>>,
        ctx: GraphOpContext<'_>,
        tenant: &str,
        work_item_id: &str,
    ) -> Option<Self> {
        let view = medulla_server_graph::dispatch::graph_pipeline::work_item_for_engine(
            state,
            ctx,
            tenant,
            work_item_id,
        )
        .await?;
        let mut claims = Self::of(tenant, |key| view.metadata.get(key));
        if let Some(named) = &mut claims.delegation {
            named.of_kg_delegate = view.metadata.contains_key("target_kind");
        }
        Some(claims)
    }

    /// The claims of an item whose run writes the state it goes on from: only its delegation. The
    /// agent of a started step is not looked at again.
    async fn continued(
        state: &Arc<RwLock<ServerState>>,
        ctx: GraphOpContext<'_>,
        tenant: &str,
        work_item_id: Option<String>,
    ) -> Option<Self> {
        let claims = Self::stored(state, ctx, tenant, &work_item_id?).await?;
        Some(Self {
            plan_step: None,
            ..claims
        })
    }
}

/// The item of a run; `None` for an id the publication itself refuses.
#[cfg(feature = "redb")]
fn run_item(graph: &str, tenant: &str, run_id: &str) -> Option<String> {
    let graph = medulla_kernel::persist::sanitize(graph);
    medulla_persistence::redb_backend::run_work_item_id(&graph, tenant, run_id).ok()
}

#[cfg(not(feature = "redb"))]
fn run_item(_graph: &str, _tenant: &str, _run_id: &str) -> Option<String> {
    None
}

/// Refuse the start of a work item before anything of it is written.
///
/// MEDULLA-IDENTITY-R742: a WorkItem that names a delegation in its `delegation_id` metadata runs
/// only while that delegation is active. A submit naming a revoked, expired, no-longer-held or
/// unknown delegation, and a reclaim (a `ClaimWorkItem` naming the item) of an item whose
/// delegation has since lapsed, refuse `DELEGATION_INVALID`. The record is read tenant-keyed, and
/// one of another tenant refuses like an id with no record, so the refusal is no existence
/// oracle. `KgDelegate` admits an agent under an id of its own, for which no record is kept. No
/// submit can name an id without a record, so a stored item that does and names its target came
/// from there.
///
/// MEDULLA-IDENTITY-R760.41: the plan and the checkpoints of a run are what it goes on from, so
/// they are written only while the delegation of its item is active.
///
/// MEDULLA-DECISION-ENGINE-R134.111.28: a WorkItem that names a step of a plan in its `plan_step`
/// metadata starts only while the run holds this plan, the plan has the step with the same agent,
/// and that agent still has the definition the step pins. A claim that names the item, and the
/// binding of a plan, look at the agents again. The agents and the work items are in two stores,
/// so this check runs right before the write and not inside it: what was started is always the
/// pinned definition, which the item records. A registered workflow names its agents, so they are
/// looked at when it is registered too.
pub async fn check_work_item_start(
    state: &Arc<RwLock<ServerState>>,
    req: &Request,
    verified_context: &VerifiedRequestContext,
    authority: DispatchAuthority,
) -> Result<(), Box<Response>> {
    if authority.state_machine_authorized || authority.identity_bootstrap {
        return Ok(());
    }
    let refused = |error: String| Box::new(Response::err(req.id, error));
    let reading = || GraphOpContext {
        graph_name: &req.graph,
        req_id: req.id,
        caller: req.agent_id.as_deref(),
        verified_context,
    };
    let mut agents: BTreeSet<StepAgent> = BTreeSet::new();
    let (claims, submits) = match &req.method {
        Method::SubmitWorkItem { request } => (vec![StartClaims::submitted(request)], true),
        Method::SubmitWorkItems { request } => (
            request
                .requests
                .iter()
                .map(StartClaims::submitted)
                .collect(),
            true,
        ),
        Method::ClaimWorkItem { request } => {
            let stored = match request.work_item_id.as_ref() {
                Some(id) => StartClaims::stored(state, reading(), &request.tenant_ref, id).await,
                None => None,
            };
            (stored.into_iter().collect(), false)
        }
        Method::PublishCurrentPlan { request } => {
            let bound = request.snapshot.task_plan.iter();
            agents.extend(bound.flat_map(|plan| plan.tasks.iter().filter_map(|t| t.agent.clone())));
            let item = run_item(&req.graph, &request.tenant, &request.snapshot.run_id);
            let claims = StartClaims::continued(state, reading(), &request.tenant, item).await;
            (claims.into_iter().collect(), false)
        }
        Method::PublishRunCheckpoint { request } => {
            let item = Some(request.work_item_id.clone());
            let claims = StartClaims::continued(state, reading(), &request.tenant, item).await;
            (claims.into_iter().collect(), false)
        }
        // A withdrawal stays possible when an agent has gone.
        Method::WorkflowRegistry { op } => {
            if let WorkflowRegistryOp::Register { registration } = op.as_ref() {
                if registration.lifecycle == WorkflowLifecycle::Active {
                    let steps = registration.steps.iter();
                    // One that is not named in full is refused with its step by the registry.
                    let named = steps.filter_map(|step| step.agent.clone());
                    agents.extend(named.filter(|agent| agent.is_complete()));
                }
            }
            (Vec::new(), false)
        }
        // An id of a record that lapsed is not free for a delegation of another kind.
        Method::KgDelegate { request } => (
            vec![StartClaims {
                tenant: request.context.tenant_id.clone(),
                delegation: Some(NamedDelegation {
                    id: request.delegation_id.clone(),
                    of_kg_delegate: true,
                }),
                plan_step: None,
            }],
            false,
        ),
        _ => return Ok(()),
    };
    // The children of one round name the same plan: it is read once.
    let mut plans = std::collections::BTreeMap::new();
    for claim in claims {
        if let Some(delegation) = &claim.delegation {
            if !delegation_stands(state, reading(), &claim.tenant, delegation).await {
                return Err(refused(
                    "DELEGATION_INVALID: the agent-run delegation is not active".to_string(),
                ));
            }
        }
        let Some(stated) = claim.plan_step else {
            continue;
        };
        let start: PlanStepStart = serde_json::from_value(stated).map_err(|error| {
            refused(format!(
                "INVALID_ARGUMENT: metadata {PLAN_STEP_KEY}: {error}"
            ))
        })?;
        if submits {
            if !plans.contains_key(&start.run_id) {
                let held = medulla_server_graph::dispatch::graph_pipeline::current_plan_for_engine(
                    state,
                    reading(),
                    &claim.tenant,
                    &start.run_id,
                )
                .await
                .and_then(|snapshot| snapshot.task_plan);
                plans.insert(start.run_id.clone(), held);
            }
            let plan = plans[&start.run_id].as_ref().ok_or_else(|| {
                refused(format!(
                    "{PLAN_NOT_BOUND}: run {} holds no live plan of this caller",
                    start.run_id
                ))
            })?;
            let steps = plan
                .tasks
                .iter()
                .map(|task| (task.task_id.as_str(), task.agent.as_ref()));
            start.check(&plan.plan_digest, steps).map_err(refused)?;
        }
        agents.extend(start.agent);
    }
    medulla_persistence_records::agent_library::check_step_agents(
        state,
        (verified_context.agent_id(), verified_context.tenant()),
        agents,
    )
    .await
    .map_err(refused)
}

/// Whether work may start under `delegation`: its record is not revoked, not expired on the
/// engine clock, its principal is active and still holds every operation it names.
#[cfg(feature = "security")]
async fn delegation_stands(
    state: &Arc<RwLock<ServerState>>,
    ctx: GraphOpContext<'_>,
    tenant: &str,
    delegation: &NamedDelegation,
) -> bool {
    use medulla_identity_core_types::identity::DelegationStanding;
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let found = timed_read(state).await.isolation.delegation_state(
        &delegation.id,
        tenant,
        now_ms,
        &medulla_capabilities::scopes::ScopeRegistry,
    );
    match found {
        Ok(Some(found)) => {
            let usable = found.standing == DelegationStanding::Active
                && found.principal_active
                && found.holds_tool_scope;
            usable && run_goes_on(state, ctx, &delegation.id, found.record.run_item.as_ref()).await
        }
        Ok(None) => delegation.of_kg_delegate,
        // A record that can not be read is not known to be active.
        Err(_) => false,
    }
}

/// Whether the run goes on whose delegation got a later end; true for every other delegation.
#[cfg(feature = "security")]
async fn run_goes_on(
    state: &Arc<RwLock<ServerState>>,
    ctx: GraphOpContext<'_>,
    delegation_id: &str,
    item: Option<&medulla_identity_core_types::identity::DelegationRunItem>,
) -> bool {
    match item {
        Some(item) => {
            let (id, context) = (ctx.req_id, ctx.verified_context);
            super::delegation_end::run_goes_on(state, id, context, delegation_id, item).await
        }
        None => true,
    }
}

#[cfg(not(feature = "security"))]
async fn delegation_stands(
    _state: &Arc<RwLock<ServerState>>,
    _ctx: GraphOpContext<'_>,
    _tenant: &str,
    _delegation: &NamedDelegation,
) -> bool {
    true
}
