//! Public resolution authority is composed at the live store boundary, never
//! from a broker's arbitrary principal lookup. No delegation authority is
//! implemented here: a chain or broker scope cannot establish a subject login.

use medulla_identity_core_types::acl::RequestContextClaims;
use {
    medulla_identity_core_types::identity::IdentityOp,
    medulla_identity_core_types::identity::IdentityRefusal,
    medulla_identity_core_types::identity::IdentityReply,
    medulla_identity_core_types::identity::IdentityStamp,
    medulla_identity_core_types::identity::PrincipalResolution,
    medulla_identity_core_types::identity::SessionOp,
    medulla_identity_core_types::identity::TokenOp, medulla_identity_core_types::identity::UserOp,
    medulla_identity_core_types_store::store::IdentityStore,
};

use super::ElevationStampAuthority;
use medulla_isolation::isolation::IdentityReading;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::RequestContextPolicy;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::identity_view::identity_actor;
use medulla_server_api_knob_config::server_context::ServerContext;

// Use the existing closed error vocabulary: Response::err must preserve these
// as classified refusals, not collapse a new undeclared prefix to INTERNAL.
pub const NO_PROVENANCE: IdentityRefusal = IdentityRefusal::NotAuthorized;
pub const NO_AUTHORITY: IdentityRefusal = IdentityRefusal::NotAuthorized;

/// Called with the server write lock held. A successful credential operation
/// supplies its own subject and already-narrowed scopes; callers cannot supply
/// a successful reply or a transferable `credential_verified` flag.
pub fn apply_and_compose(
    state: &mut ServerState,
    op: &IdentityOp,
    stamp: &IdentityStamp,
    context: &VerifiedRequestContext,
    authority: ElevationStampAuthority,
    now_ms: u64,
) -> Result<IdentityReply<RequestContextClaims>, String> {
    let server = std::sync::Arc::clone(&state.context);
    let caller = ReadCaller {
        context,
        authority,
        server: &server,
    };
    let policy = admit(state.isolation.rbac().identity_store(), op, stamp, &caller)?;
    let reply = state
        .isolation
        .try_apply_identity(
            op,
            stamp,
            now_ms,
            &medulla_capabilities::scopes::ScopeRegistry,
        )
        .map_err(|error| error.to_string())?;
    // The lock remains held throughout composition.
    compose(
        state.isolation.rbac().identity_store(),
        op,
        stamp,
        policy,
        now_ms,
        reply,
    )
}

/// Who asks an identity op, and the server it is asked of.
pub struct ReadCaller<'a> {
    /// The verified request.
    pub context: &'a VerifiedRequestContext,
    /// Whether the op came from outside or from the replicated log.
    pub authority: ElevationStampAuthority,
    /// The server's settings.
    pub server: &'a ServerContext,
}

/// Whether `op` can have nothing to write: every read, and the two resolutions whose only
/// write is the stamp of the last use.
pub fn may_be_answered(op: &IdentityOp) -> bool {
    !op.is_mutation() || is_credential_resolution(op)
}

/// [`apply_and_compose`] for an op that has nothing to write, from one held state of the
/// store; `None` when it has something to write.
pub fn answer_and_compose(
    reading: &IdentityReading,
    op: &IdentityOp,
    stamp: &IdentityStamp,
    caller: &ReadCaller<'_>,
    now_ms: u64,
) -> Result<Option<IdentityReply<RequestContextClaims>>, String> {
    let policy = admit(reading.store(), op, stamp, caller)?;
    let reply = reading
        .answer(
            op,
            stamp,
            now_ms,
            &medulla_capabilities::scopes::ScopeRegistry,
        )
        .map_err(|error| error.to_string())?;
    reply
        .map(|reply| compose(reading.store(), op, stamp, policy, now_ms, reply))
        .transpose()
}

/// Admit `op` before the store is asked: a principal is never resolved without a credential,
/// and a credential only for a caller that may. Answers the policy a resolution is bound to.
fn admit<'a>(
    store: &IdentityStore,
    op: &IdentityOp,
    stamp: &IdentityStamp,
    caller: &ReadCaller<'a>,
) -> Result<Option<&'a RequestContextPolicy>, String> {
    if matches!(op, IdentityOp::User(UserOp::Resolve { .. })) {
        return Err(NO_PROVENANCE.to_string());
    }
    if !is_credential_resolution(op) {
        return Ok(None);
    }
    let policy = caller
        .server
        .request_policy()
        .map_err(|_| IdentityRefusal::PreconditionFailed.to_string())?;
    authorize_resolution(store, op, stamp, caller.context, caller.authority, policy)?;
    Ok(Some(policy))
}

/// Bind the request context to a resolution; `store` is the state the reply came from.
fn compose(
    store: &IdentityStore,
    op: &IdentityOp,
    stamp: &IdentityStamp,
    policy: Option<&RequestContextPolicy>,
    now_ms: u64,
    reply: IdentityReply,
) -> Result<IdentityReply<RequestContextClaims>, String> {
    reply.try_with_request_context(|resolution| {
        // Only a SUCCESSFUL Session::Resolve / Token::VerifyApiKey can reach this producer.
        let policy = policy.ok_or_else(|| NO_PROVENANCE.to_string())?;
        if matches!(op, IdentityOp::Session(SessionOp::Resolve { .. })) {
            let hash = stamp.token_hash(0).map_err(|error| error.to_string())?;
            if store.session_principal(hash, now_ms) != Some(resolution.principal_id.as_str()) {
                return Err(NO_PROVENANCE.to_string());
            }
        }
        // resolve_session may already have durably touched a pending session.
        // Refusing issuance does not revoke it or consume its MFA ceremony.
        compose_resolution(resolution, policy)
    })
}

// Metadata provenance only: failure omits the record binding and does not
// change the credential operation's existing validation or result.
pub fn record_tenant(server: &ServerContext, context: &VerifiedRequestContext) -> Option<String> {
    let policy = server.request_policy().ok()?;
    validate_policy(context.claims(), policy).ok()?;
    Some(policy.expected_tenant.clone())
}

pub fn is_credential_resolution(op: &IdentityOp) -> bool {
    matches!(
        op,
        IdentityOp::Session(SessionOp::Resolve { .. })
            | IdentityOp::Token(TokenOp::VerifyApiKey { .. })
    )
}

pub fn authorize_resolution(
    store: &IdentityStore,
    op: &IdentityOp,
    stamp: &IdentityStamp,
    context: &VerifiedRequestContext,
    authority: ElevationStampAuthority,
    policy: &RequestContextPolicy,
) -> Result<(), String> {
    let claims = context.claims();
    // Replicated contexts retain fingerprints, not live credential provenance.
    // Unmanaged broker tokens have no independent current authority in this
    // store. Keep them unavailable rather than treating token claims as a grant.
    if !is_credential_resolution(op)
        || authority != ElevationStampAuthority::External
        || stamp.actor != identity_actor(context)
        || stamp.actor.delegated
        || claims.principal != claims.agent_id
        || !claims.delegation.is_empty()
        || !store.manages(&stamp.actor.principal_id)
    {
        return Err(NO_AUTHORITY.to_string());
    }
    validate_policy(claims, policy)?;
    store
        .authorize(
            op,
            stamp,
            &medulla_capabilities::scopes::ScopeRegistry,
            None,
        )
        .map_err(|error| error.to_string())
}

pub fn validate_policy(
    claims: &RequestContextClaims,
    policy: &RequestContextPolicy,
) -> Result<(), String> {
    for (actual, expected) in [
        (&claims.tenant, &policy.expected_tenant),
        (&claims.audience, &policy.expected_audience),
        (&claims.policy_version, &policy.expected_policy_version),
    ] {
        if expected.trim().is_empty() || actual != expected {
            return Err(IdentityRefusal::PreconditionFailed.to_string());
        }
    }
    Ok(())
}

pub fn compose_resolution(
    resolution: PrincipalResolution,
    policy: &RequestContextPolicy,
) -> Result<PrincipalResolution<RequestContextClaims>, String> {
    if !resolution.status.is_active()
        || resolution.session_mfa_pending
        || (resolution.mfa_required && !resolution.mfa_enrolled)
        || resolution.principal_id.trim().is_empty()
        || resolution
            .roles
            .iter()
            .chain(resolution.scopes.iter())
            .any(|v| v.trim().is_empty())
    {
        return Err(IdentityRefusal::NotAuthorized.to_string());
    }
    let claims = RequestContextClaims {
        principal: resolution.principal_id.clone(),
        tenant: policy.expected_tenant.clone(),
        audience: policy.expected_audience.clone(),
        agent_id: resolution.principal_id.clone(),
        roles: resolution.roles.iter().cloned().collect(),
        // Preserve the successful operation's scope intersection/class filter.
        scopes: resolution.scopes.iter().cloned().collect(),
        policy_version: policy.expected_policy_version.clone(),
        delegation: Vec::new(),
        node: None,
        priority: None,
        delegation_id: None,
    };
    validate_policy(&claims, policy)?;
    Ok(resolution.with_request_context(claims))
}
