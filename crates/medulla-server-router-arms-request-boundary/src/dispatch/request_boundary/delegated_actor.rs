//! Delegated acting identity at the dispatch chokepoint (MEDULLA-IDENTITY-R744).
//!
//! A signed envelope that carries a `delegation_id` claim asks to run under an agent-run
//! delegation of its tenant. The engine verifies the claim here, once, before the request
//! reaches the method gate, and replaces the context with one that runs as the delegation's
//! principal and holds only the delegation's operations. Every later check
//! (`check_scope_and_admin_authority`, graph access, carriers) therefore sees the principal and
//! the bounded scopes, and nothing outside the delegation passes.
//!
//! * A session that names the delegation of its own principal needs no scope for it. It keeps who
//!   it is and holds only what both the session and the delegation grant.
//! * For the delegation of somebody else the signing host must hold the service-only scope
//!   `identity:delegate`; without it the claim is refused like an unknown one.
//! * The delegation is read tenant-keyed on the engine clock. An unknown id, another tenant's
//!   record, another delegation kind, a revoked or expired record, an inactive principal and a
//!   scope the principal no longer holds all refuse the same `DELEGATION_INVALID`, so the claim
//!   is no existence oracle.
//! * The host is recorded: the context keeps it as its acting host. When it acts for somebody
//!   else, one operation audit event names the host beside the principal it acted for, queued on the request graph's audit chain.
//!   A session that acts for itself leaves the event for each request that writes, and none for
//!   a read. The event names the run and its agent. A queue that cannot take it refuses `AUDIT_UNAVAILABLE` before the request runs.

use super::*;

/// The refusal for every delegation that cannot be used, whatever the reason.
pub(super) const DELEGATION_UNUSABLE: &str =
    "DELEGATION_INVALID: the agent-run delegation is not active";

/// The scope a host holds to act under a delegation of its tenant.
pub const DELEGATE_SCOPE: &str = "identity:delegate";

/// Replace `context` with the context its delegation claim runs under, or return it unchanged
/// when it claims none.
pub async fn resolve_delegated_actor(
    state: &Arc<RwLock<ServerState>>,
    req: &Request,
    context: VerifiedRequestContext,
) -> Result<VerifiedRequestContext, Box<Response>> {
    let Some(delegation_id) = context.delegation_claim().map(str::to_owned) else {
        return Ok(context);
    };
    let actor = lookup(state, context.tenant(), &delegation_id).await;
    // The run whose delegation got a later end is over when its WorkItem is.
    let run_item = actor.as_ref().and_then(|actor| actor.run_item.clone());
    if let Some(own) = actor
        .as_ref()
        .filter(|actor| actor.principal == context.principal())
    {
        let Some(acting) =
            context.narrowed_to_delegation(&own.operations, own.run_id.clone(), own.agent.clone())
        else {
            return Err(Box::new(Response::err(req.id, DELEGATION_UNUSABLE)));
        };
        run_goes_on(state, req, &acting, &delegation_id, run_item.as_ref()).await?;
        // Nobody acts for another person here, so a read leaves no event. What a run writes does.
        if medulla_capabilities::policy(&req.method).mutates {
            audited(state, req, &acting, &delegation_id).await?;
        }
        return Ok(acting);
    }
    // Without the scope a delegation of somebody else answers like one that does not exist.
    if !context.allows_method(DELEGATE_SCOPE, true) {
        medulla_kernel::metrics::process().access_denied();
        return Err(Box::new(Response::err(req.id, DELEGATION_UNUSABLE)));
    }
    let Some(actor) = actor else {
        return Err(Box::new(Response::err(req.id, DELEGATION_UNUSABLE)));
    };
    let Some(acting) = context.acting_under_delegation(
        &actor.principal,
        actor.roles,
        actor.operations,
        actor.run_id,
        actor.agent,
    ) else {
        return Err(Box::new(Response::err(req.id, DELEGATION_UNUSABLE)));
    };
    run_goes_on(state, req, &acting, &delegation_id, run_item.as_ref()).await?;
    audited(state, req, &acting, &delegation_id).await?;
    Ok(acting)
}

/// Refuse a request of a run that ended, when its delegation got a later end
/// (MEDULLA-IDENTITY-R742.5).
#[cfg(all(feature = "redb", feature = "security"))]
async fn run_goes_on(
    state: &Arc<RwLock<ServerState>>,
    req: &Request,
    acting: &VerifiedRequestContext,
    delegation_id: &str,
    item: Option<&medulla_identity_core_types::identity::DelegationRunItem>,
) -> Result<(), Box<Response>> {
    let Some(item) = item else {
        return Ok(());
    };
    if delegation_end::run_goes_on(state, req.id, acting, delegation_id, item).await {
        return Ok(());
    }
    Err(Box::new(Response::err(req.id, DELEGATION_UNUSABLE)))
}

/// A build without the durable store has no approval, so no delegation gets a later end.
#[cfg(not(all(feature = "redb", feature = "security")))]
async fn run_goes_on(
    _state: &Arc<RwLock<ServerState>>,
    _req: &Request,
    _acting: &VerifiedRequestContext,
    _delegation_id: &str,
    _item: Option<&medulla_identity_core_types::identity::DelegationRunItem>,
) -> Result<(), Box<Response>> {
    Ok(())
}

/// [`audit_acting`], with its refusal as the answer of the request.
async fn audited(
    state: &Arc<RwLock<ServerState>>,
    req: &Request,
    acting: &VerifiedRequestContext,
    delegation_id: &str,
) -> Result<(), Box<Response>> {
    audit_acting(state, req, acting, delegation_id)
        .await
        .map_err(|code| {
            Box::new(Response::err(
                req.id,
                format!("{}: the delegated request cannot be audited", code.as_str()),
            ))
        })
}

/// The actor `delegation_id` names for `tenant` right now, on the engine clock.
#[cfg(feature = "security")]
async fn lookup(
    state: &Arc<RwLock<ServerState>>,
    tenant: &str,
    delegation_id: &str,
) -> Option<medulla_identity_core_types_store::store::delegation::DelegatedActor> {
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    timed_read(state).await.isolation.delegated_actor(
        delegation_id,
        tenant,
        now_ms,
        &medulla_capabilities::scopes::ScopeRegistry,
    )
}

/// A build without the identity store holds no delegation record, so no claim resolves.
#[cfg(not(feature = "security"))]
async fn lookup(
    _state: &Arc<RwLock<ServerState>>,
    _tenant: &str,
    _delegation_id: &str,
) -> Option<DelegatedActorStub> {
    None
}

#[cfg(not(feature = "security"))]
struct DelegatedActorStub {
    principal: String,
    roles: Vec<String>,
    operations: Vec<String>,
    run_id: Option<String>,
    agent: Option<String>,
    run_item: Option<medulla_identity_core_types::identity::DelegationRunItem>,
}

/// The operation audit event of one delegated request: the principal it acted for, the host
/// that signed it and the delegation, never a raw id (the delegation is its digest).
#[cfg(all(feature = "redb", feature = "security"))]
fn acting_event(
    req: &Request,
    acting: &VerifiedRequestContext,
    delegation_id: &str,
) -> Option<medulla_store::redb_store::OperationAuditEvent> {
    use sha2::{Digest, Sha256};
    let host = acting.acting_host()?;
    let method: &'static str = (&req.method).into();
    let host_scope =
        medulla_server_api_knob_config::mutation_batch::identity_metadata::principal_persistence_id(
            &host.principal,
        );
    let delegation = format!("{:x}", Sha256::digest(delegation_id.as_bytes()));
    let mut evidence = std::collections::BTreeMap::new();
    evidence.insert("acting_host".to_string(), host_scope);
    evidence.insert("delegation_sha256".to_string(), delegation.clone());
    evidence.insert("method".to_string(), method.to_string());
    if let Some(run) = &host.run {
        evidence.insert("run".to_string(), run.run_id.clone());
        if let Some(agent) = &run.agent {
            evidence.insert("agent".to_string(), agent.clone());
        }
    }
    let attempt = format!(
        "{:x}",
        Sha256::digest(format!("{}\0{}", req.id, acting.idempotency_key()).as_bytes())
    );
    Some(medulla_store::redb_store::OperationAuditEvent {
        tenant: acting.tenant().to_string(),
        principal: acting.principal_persistence_id(),
        op: "delegated_acting".to_string(),
        surface: "dispatch".to_string(),
        params_sha256: format!(
            "{:x}",
            Sha256::digest(format!("{delegation}\0{method}").as_bytes())
        ),
        status: medulla_store::redb_store::audit_machine::AUDIT_MACHINE.initial,
        request_id: format!("delegated-{attempt}"),
        audit_class: "event".to_string(),
        subject_iri: None,
        policy_iri: None,
        evidence,
    })
}

/// Queue the audit event of a delegated request. A request the queue cannot take refuses
/// `AUDIT_UNAVAILABLE`, so no delegated request runs unaudited.
#[cfg(all(feature = "redb", feature = "security"))]
async fn audit_acting(
    state: &Arc<RwLock<ServerState>>,
    req: &Request,
    acting: &VerifiedRequestContext,
    delegation_id: &str,
) -> Result<(), medulla_types_contract::contract::ServerErrorCode> {
    use medulla_types_contract::contract::ServerErrorCode;
    let unavailable = ServerErrorCode::AuditUnavailable;
    let event = acting_event(req, acting, delegation_id).ok_or(unavailable)?;
    event.named().validate().map_err(|_| unavailable)?;
    // A deployment without durable persistence holds no audit chain; the read audit, which
    // this queue is, passes it through the same way.
    let Some(persistence) = timed_read(state).await.persistence.clone() else {
        return Ok(());
    };
    if medulla_persistence::AsRedb::as_redb(&*persistence).is_none() {
        return Err(unavailable);
    }
    let chain = medulla_store::redb_store::read_audit_chain_scope(
        &event.tenant,
        &medulla_kernel::persist::sanitize(&req.graph),
    );
    let outcome = medulla_store::redb_store::audit_machine::AuditEvent::Succeed;
    medulla_persistence::redb_backend::queue_audit(&persistence, chain, &event, outcome)
}

/// Without the durable audit writer - or without the security feature that resolves the
/// delegation in the first place - no delegated request can be audited, so none runs.
#[cfg(not(all(feature = "redb", feature = "security")))]
async fn audit_acting(
    _state: &Arc<RwLock<ServerState>>,
    _req: &Request,
    _acting: &VerifiedRequestContext,
    _delegation_id: &str,
) -> Result<(), medulla_types_contract::contract::ServerErrorCode> {
    Err(medulla_types_contract::contract::ServerErrorCode::AuditUnavailable)
}
