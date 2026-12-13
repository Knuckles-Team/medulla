//! The one served-method admission chain (MEDULLA-IDENTITY-R764.3).
//!
//! Every served method passes through the one dispatch chokepoint. This
//! module is where the chokepoint's generic authorization chain is defined
//! — once — and both of its entry points run it: the protocol path
//! (`dispatch_inner` through `dispatch_preamble_checks`) calls
//! [`check_scope_and_admin_authority`] per request, and every serving
//! surface whose path does not reach dispatch — the Bolt and SQL-carrier
//! wire surfaces, the GraphQL subscription surface, the HTTP ingest seam
//! and the two jobs seams — admits through [`admit_served_method`], which
//! runs the same method-gate decision, the same refusal recording and the
//! same admin-capability step, and mints the unbypassable
//! [`ServedMethodAdmission`] token the surface's method executor takes.
//!
//! The chain moved here from the request-boundary crate so that every
//! surface and the chokepoint call one code: the surface crates cannot
//! depend on the chokepoint crate (the request-boundary crate depends on
//! `medulla-h-jobs`), and a second admission path is exactly what this row
//! refuses. No surface decides the method gate itself.

use medulla_isolation::isolation::IsolationLayer;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types::protocol::Request;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api_knob_config::authority_context::MethodGateRefusal;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

use super::is_admin_authz_action;
use super::require_admin_capability;

/// The dispatch authority a chain entry runs with: a replicated apply or an
/// identity bootstrap carries a verified native authority and is admitted
/// through a narrower route, so the external-scope steps stand down for it.
#[derive(Clone, Copy)]
pub struct DispatchAuthority {
    pub state_machine_authorized: bool,
    pub identity_bootstrap: bool,
}

impl DispatchAuthority {
    pub const fn state_machine_authorized(self) -> bool {
        self.state_machine_authorized
    }

    pub const fn identity_bootstrap(self) -> bool {
        self.identity_bootstrap
    }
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
pub fn stamp_bus_identity(method: &mut Method, verified_context: &VerifiedRequestContext) {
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

fn check_resource_and_capacity_scope(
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

/// The protocol path's chain entry: the chokepoint's preamble runs the one
/// generic authorization chain over the request. `isolation` is the layer the
/// refusal recording and the admin-capability step read; the chokepoint takes
/// it from the shared state under its timed read.
pub fn check_scope_and_admin_authority(
    isolation: &IsolationLayer,
    req: &Request,
    verified_context: &VerifiedRequestContext,
    authority: DispatchAuthority,
    action: &'static str,
    mutates: bool,
) -> Result<(), Box<Response>> {
    check_resource_and_capacity_scope(req, verified_context, authority)?;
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
        isolation.offer_denial(verified_context.principal(), action, "SCOPE_DENIED");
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
        if let Err(msg) = require_admin_capability(isolation, req.agent_id.as_deref(), action) {
            return Err(Box::new(Response::err(req.id, msg)));
        }
    }
    Ok(())
}

/// The unbypassable admission token (MEDULLA-IDENTITY-R764.3): proof that one
/// served method passed the one admission chain. The fields are private and
/// only [`admit_served_method`] mints the token, so a surface's method
/// executor holds an admission it cannot forge: no code path reaches an
/// effect without the chain having decided the method first.
#[derive(Debug)]
pub struct ServedMethodAdmission {
    action: &'static str,
    mutates: bool,
}

impl ServedMethodAdmission {
    /// The ledger action the chain admitted.
    pub fn action(&self) -> &'static str {
        self.action
    }

    /// Whether the admitted method mutates.
    pub fn mutates(&self) -> bool {
        self.mutates
    }
}

/// The chain's refusal, in the one typed form: the method gate's typed deny
/// reason, or the admin-capability step's message. Surfaces encode it in
/// their wire format; they never re-decide.
#[derive(Debug)]
pub enum ServedAdmissionRefusal {
    /// The method gate refused the method: the policy model's typed deny reason.
    Scope(MethodGateRefusal),
    /// The admin-capability step refused the caller.
    AdminCapability(String),
}

impl ServedAdmissionRefusal {
    /// The refusal text the protocol path answers with for this refusal: the
    /// ledger step's `ACCESS_DENIED` line for a scope refusal, the
    /// admin-capability step's message verbatim.
    pub fn message(&self, action: &str) -> String {
        match self {
            Self::Scope(_) => {
                format!("ACCESS_DENIED: verified request context lacks required scope '{action}'")
            }
            Self::AdminCapability(message) => message.clone(),
        }
    }
}

/// The serving surfaces' chain entry (MEDULLA-IDENTITY-R764.3): the one
/// served-method admission for every surface whose path does not reach
/// dispatch. It runs the chain's method-gate decision — the typed gate, whose
/// verdict is exactly `allows_method` — records the refusal exactly as the
/// protocol path records it (the `access_denied` metric and the layer's
/// denial sampler), runs the admin-capability step for an admin-tier action,
/// and on admission mints the [`ServedMethodAdmission`] token the surface's
/// method executor takes. The protocol path's request-shape steps
/// (controller-scope, cross-tenant, batch-inner-scope) key on the request's
/// method variants and name none of these actions; a surface's method is
/// judged by the same decision core, and a second admission path does not
/// exist.
pub fn admit_served_method(
    isolation: &IsolationLayer,
    verified: &VerifiedRequestContext,
    action: &'static str,
    mutates: bool,
) -> Result<ServedMethodAdmission, ServedAdmissionRefusal> {
    if let Err(refusal) = verified.gate_served_method(action, mutates) {
        medulla_kernel::metrics::process().access_denied();
        #[cfg(feature = "security")]
        isolation.offer_denial(verified.principal(), action, "SCOPE_DENIED");
        return Err(ServedAdmissionRefusal::Scope(refusal));
    }
    if is_admin_authz_action(action) {
        if let Err(message) = require_admin_capability(isolation, Some(verified.agent_id()), action)
        {
            return Err(ServedAdmissionRefusal::AdminCapability(message));
        }
    }
    Ok(ServedMethodAdmission { action, mutates })
}

#[cfg(test)]
mod served_admission_tests {
    // spec: MEDULLA-IDENTITY-R764.3
    use super::*;

    /// The chain's scope refusal carries the protocol path's typed reason:
    /// the ledger step's `ACCESS_DENIED` line, verbatim, for the read and the
    /// write verdict alike. A request lacking authority is refused by the
    /// one chain exactly as the protocol path refuses it.
    #[test]
    fn the_scope_refusal_is_the_protocol_paths_typed_reason() {
        let isolation = IsolationLayer::new();
        let bare = VerifiedRequestContext::verified_for_test_with_scopes(
            "agent:chain-test",
            "tenant-chain",
            &[],
        );
        let refusal = admit_served_method(&isolation, &bare, "query:cypher", false)
            .expect_err("a caller holding neither scope is refused");
        assert!(
            matches!(
                refusal,
                ServedAdmissionRefusal::Scope(MethodGateRefusal::ReadNotHeld)
            ),
            "the read verdict carries the read reason: {refusal:?}"
        );
        assert_eq!(
            refusal.message("query:cypher"),
            "ACCESS_DENIED: verified request context lacks required scope 'query:cypher'"
        );
        let refusal = admit_served_method(&isolation, &bare, "query:cypher", true)
            .expect_err("a write without the write scope is refused");
        assert!(
            matches!(
                refusal,
                ServedAdmissionRefusal::Scope(MethodGateRefusal::WriteNotHeld)
            ),
            "the write verdict carries the write reason: {refusal:?}"
        );
        assert_eq!(
            refusal.message("query:cypher"),
            "ACCESS_DENIED: verified request context lacks required scope 'query:cypher'"
        );
    }

    /// The chain's admin-capability step — the protocol path's other shared
    /// preamble step a surface request can reach — refuses an admin-tier
    /// action for a caller without the provisioned capability, with the
    /// step's own message: the chain runs the same steps on every entry.
    #[test]
    fn the_admin_capability_step_refuses_an_admin_tier_action() {
        let isolation = IsolationLayer::new();
        let admin_caller = VerifiedRequestContext::verified_for_test_with_scopes(
            "agent:chain-admin",
            "tenant-chain",
            &["security:admin"],
        );
        // An empty layer holds no rules: the protocol path's first admin
        // refusal, which the chain runs verbatim for every entry point.
        let refusal = admit_served_method(&isolation, &admin_caller, "security:admin", false)
            .expect_err("an admin-tier action needs the provisioned capability");
        assert!(
            matches!(refusal, ServedAdmissionRefusal::AdminCapability(_)),
            "the admin step carries its own refusal: {refusal:?}"
        );
        assert!(refusal
            .message("security:admin")
            .starts_with("ACCESS_DENIED:"));
    }

    /// The chain admits a caller holding the scope and mints its token: the
    /// surface's executor holds an admission the chain alone minted.
    #[test]
    fn the_chain_mints_the_token_for_a_caller_holding_the_scope() {
        let isolation = IsolationLayer::new();
        let holder = VerifiedRequestContext::verified_for_test_with_scopes(
            "agent:chain-holder",
            "tenant-chain",
            &["query:cypher"],
        );
        let admission = admit_served_method(&isolation, &holder, "query:cypher", false)
            .expect("the scope holder is admitted");
        assert_eq!(admission.action(), "query:cypher");
        assert!(!admission.mutates());
    }
}
