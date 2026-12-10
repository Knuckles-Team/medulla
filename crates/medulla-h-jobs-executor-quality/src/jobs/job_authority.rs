//! The runner's re-check of a job's originator authority (MEDULLA-IDENTITY-R761.1).
//!
//! A job never runs with a scope its originator no longer holds. Before the runner executes
//! a claim it reads the originator's CURRENT grants and re-checks the job's authority record
//! ([`medulla_jobs::JobAuthority::recheck`], the pure half). The reads are the engine's own:
//!
//! - `IdentityStore::holds_now` is the one current-grants authority every identity path asks
//!   (its own doc: "the store says what it holds now, and both must agree"). For a principal
//!   the identity store owns, disabling, deprovisioning or demoting takes effect on jobs the
//!   originator already caused. holds_now is asked only for a principal the store owns: its
//!   answer for any other principal is the token's own claim, which a job does not carry.
//! - For a registered engine agent, the hold is read from its RBAC roles: a `System`
//!   identity holds standing authority, and any other agent holds the scopes its store-backed
//!   roles confer. An originator no plane can evaluate holds nothing
//!   (MEDULLA-IDENTITY-R761.1.4).
//! - The agent registry decides whether a CONCRETE engine identity (a `service:…`,
//!   `engine:…` or agent id) still exists.
//! - Any other originator is unresolvable and never runs (MEDULLA-IDENTITY-R761.1.1). That
//!   includes a principal persistence id (`principal:sha256:…`), which names no identity whose
//!   grants can be read now. The job ends `JOB_AUTHORITY_REVOKED` and never falls back to
//!   `System` or to the maintenance principal.
//!
//! A build without the `security` feature has no identity plane to read; the record is the
//! authority there, as it is everywhere a principal has no backing record.

use super::prelude_jobs::AnalyticsJob;
use super::prelude_std::{Arc, RwLock};
#[cfg(feature = "security")]
use medulla_identity_core_types::identity::IdentityActor;
#[cfg(feature = "security")]
use medulla_identity_core_types_store::store::IdentityStore;
use medulla_jobs::JobAuthority;
use medulla_jobs::JobAuthorityVerdict;
use medulla_server_api::state::ServerState;
use medulla_types_contract::contract::ServerErrorCode;

/// The gate's answer for one claimed job, before any execution. `pub` since the crate
/// split: the origin crate's runner tests re-point here (MEDULLA-CONTRACT-R076.3).
pub enum JobAuthorityGate {
    /// The record re-checked clean: execute the claim.
    Run,
    /// The job ends failed under this typed wire code. A verdict is a fact about identity,
    /// not a transient execution fault: it never enters backoff.
    Fail(&'static str),
}

/// Re-check the claimed job's authority record (MEDULLA-IDENTITY-R761.1). A job that
/// records no originator holds no authority to run under and ends failed — except a
/// housekeeping job (MEDULLA-PLACEMENT-R790.2), which carries the marker instead of an
/// originator and runs as the engine maintenance principal (MEDULLA-IDENTITY-R760.3): the
/// dispatch executor mints that context. `pub` since the crate split: the origin
/// crate's runner tests re-point here (MEDULLA-CONTRACT-R076.3).
pub async fn gate(state: &Arc<RwLock<ServerState>>, job: &AnalyticsJob) -> JobAuthorityGate {
    let Some(authority) = &job.policy.authority else {
        if job.policy.housekeeping {
            return JobAuthorityGate::Run;
        }
        return JobAuthorityGate::Fail(ServerErrorCode::JobAuthorityRevoked.as_str());
    };
    let s = state.read().await;
    match recheck(&s, authority) {
        JobAuthorityVerdict::Mint => JobAuthorityGate::Run,
        JobAuthorityVerdict::Revoked => {
            JobAuthorityGate::Fail(ServerErrorCode::JobAuthorityRevoked.as_str())
        }
        JobAuthorityVerdict::Narrowed => {
            JobAuthorityGate::Fail(ServerErrorCode::JobAuthorityNarrowed.as_str())
        }
    }
}

/// The originator's current standing, read against the engine's identity planes.
fn recheck(s: &ServerState, authority: &JobAuthority) -> JobAuthorityVerdict {
    #[cfg(feature = "security")]
    {
        let store = s.isolation.rbac().identity_store();
        let registered = registered(s, store, authority);
        authority.recheck(registered, &held_scopes(s, store, authority))
    }
    #[cfg(not(feature = "security"))]
    {
        // This build has no identity plane to read: the record is the authority.
        let _ = (s, authority);
        JobAuthorityVerdict::Mint
    }
}

/// Whether the originator resolves to a standing identity in the engine's identity plane
/// (MEDULLA-IDENTITY-R761.1.1). A principal the identity store owns is registered while its
/// record stands; its status (active, current roles) is enforced by the holds probe below.
/// A concrete engine identity resolves through the agent registry. Nothing else resolves.
#[cfg(feature = "security")]
fn registered(s: &ServerState, store: &IdentityStore, authority: &JobAuthority) -> bool {
    store.manages(&authority.originator) || s.isolation.is_registered(&authority.originator)
}

/// The recorded scopes the originator holds NOW, read from the plane that owns it
/// (MEDULLA-IDENTITY-R761.1.4). A principal the identity store owns answers through
/// `IdentityStore::holds_now`. A registered engine agent answers through its RBAC roles: a
/// `System` identity holds standing authority, and any other agent holds the scopes its
/// store-backed roles confer (`IdentityStore::scopes_of_rbac_roles`). Anything else holds
/// nothing. A record is never its own evidence of a hold.
#[cfg(feature = "security")]
fn held_scopes(s: &ServerState, store: &IdentityStore, authority: &JobAuthority) -> Vec<String> {
    let registry = medulla_capabilities::scopes::ScopeRegistry;
    if store.manages(&authority.originator) {
        return store_held_scopes(store, authority, &registry);
    }
    let Some(identity) = s.isolation.get_identity(&authority.originator) else {
        return Vec::new();
    };
    if identity.role == medulla_identity_core_types::acl::AgentRole::System {
        return authority.scopes.clone();
    }
    store
        .scopes_of_rbac_roles(&identity.roles, &registry)
        .into_iter()
        .collect()
}

/// The recorded scopes a store-owned principal's current identity still substantiates, read
/// through `IdentityStore::holds_now`, the engine's one current-grants authority. The actor
/// carries the recorded set plus the wildcard probe forms (`*` and each recorded scope's
/// `domain:*`), so holds_now's exact-scope gate admits the coverage probes; the store decides
/// every answer.
#[cfg(feature = "security")]
fn store_held_scopes(
    store: &IdentityStore,
    authority: &JobAuthority,
    registry: &medulla_capabilities::scopes::ScopeRegistry,
) -> Vec<String> {
    let mut probes: Vec<String> = authority.scopes.clone();
    for scope in &authority.scopes {
        if let Some((domain, _)) = scope.split_once(':') {
            let wildcard = format!("{domain}:*");
            if !probes.contains(&wildcard) {
                probes.push(wildcard);
            }
        }
    }
    if !probes.iter().any(|scope| scope == "*") {
        probes.push("*".to_string());
    }
    let actor = IdentityActor {
        principal_id: authority.originator.clone(),
        delegated: false,
        scopes: probes.iter().cloned().collect(),
    };
    probes
        .into_iter()
        .filter(|scope| store.holds_now(&actor, scope, registry))
        .collect()
}
