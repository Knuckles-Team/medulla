//! `Method::Identity`: dispatch for the engine-owned identity store.
//!
//! Two steps, both on the request path:
//!
//! 1. [`stamp_identity`] runs at the request boundary, after the ledger's
//!    scope check and before consensus routing. It stamps the actor from the
//!    verified context (the body's stamp is overwritten), checks the op's
//!    EXACT `identity:*` authority before any expensive work, then derives
//!    every hash, verdict and sealed value and clears every plaintext secret.
//!    A replicated apply keeps the stamp its leader derived.
//! 2. [`dispatch_identity`] answers an op that has nothing to write from the
//!    state of the store it finds, without the write lock and without a copy
//!    (MEDULLA-IDENTITY-R781). Every other op it applies to the store and its
//!    RBAC projection in one durable write.

use std::sync::Arc;

use medulla_identity_core_types::identity::ops::IdpOp;
use medulla_identity_core_types::identity::provider_settings::{
    secret_field, secret_field_refusal,
};
use medulla_protocol_types_result_contract::result_contract::security::Identity as IdentityResult;
use tokio::sync::RwLock;
use {
    medulla_identity_core_types::identity::IdentityOp,
    medulla_identity_core_types::identity::IdentityRefusal,
    medulla_identity_core_types::identity::IdentityStamp,
};

use super::elevation::ElevationStampAuthority;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::identity_view::identity_actor;

pub mod exposure;
pub mod mfa_totp;
#[cfg(any(test, feature = "test-support"))]
pub mod pause;
pub mod resolution_context;
pub mod secrets;
pub mod stamp;

/// Refusal for an identity op that reached apply without its stamp.
pub const UNSTAMPED: &str =
    "IDENTITY_UNSTAMPED: an identity op must carry its boundary-derived stamp";
/// Refusal for a stamp whose actor is not the verified caller's.
pub const FORGED: &str = "IDENTITY_FORGED_STAMP: the stamp does not name the verified caller";

/// Stamp an external identity op; a replicated one keeps its stamp.
pub async fn stamp_identity(
    state: &Arc<RwLock<ServerState>>,
    method: &mut Method,
    context: &VerifiedRequestContext,
    authority: ElevationStampAuthority,
) -> Result<(), String> {
    if authority == ElevationStampAuthority::Replicated {
        return Ok(());
    }
    let Method::Identity { op, stamp } = method else {
        return Ok(());
    };
    let mut derived = IdentityStamp::for_actor(identity_actor(context));
    let server = state.read().await.context.clone();
    derived.session_tenant = resolution_context::record_tenant(&server, context);
    let (store, service_secret, engine) = {
        let guard =
            medulla_server_graph_request_boundary::dispatch::shared::timed_read(state).await;
        (
            guard.isolation.rbac().shared_identity_store(),
            guard.auth_secret.clone(),
            guard
                .isolation
                .identity_standing(&derived.actor.principal_id),
        )
    };
    let registry = medulla_capabilities::scopes::ScopeRegistry;
    if let Err(refusal) = store.authorize(op, &derived, &registry, engine) {
        let guard =
            medulla_server_graph_request_boundary::dispatch::shared::timed_read(state).await;
        record_refusal(&guard, op, &derived);
        return Err(refusal.to_string());
    }
    if let IdentityOp::Idp(IdpOp::Upsert { request }) = op {
        // The store refuses it too; only here the answer can name the field.
        if let Ok(Some(field)) = secret_field(&request.config_json) {
            return Err(secret_field_refusal(&field));
        }
    }
    let mut owned = op.clone();
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    #[cfg(any(test, feature = "test-support"))]
    let pause = pause::take(state);
    let derived = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        let env = stamp::StampEnv {
            store: &store,
            service_secret: &service_secret,
            now_ms,
            engine_loopback: exposure::listeners_loopback(),
        };
        let outcome = stamp::derive(&mut owned, &mut derived, &env).map(|()| (owned, derived));
        // The derivation read `store`, a snapshot taken before this point and
        // outside the engine's write lock. A test holds it here to change the
        // live store before the verdict is applied.
        #[cfg(any(test, feature = "test-support"))]
        pause::hold(pause);
        outcome
    })
    .await
    .map_err(|error| format!("IDENTITY_STAMP_FAILED: {error}"))?
    .map_err(|refusal| refusal.to_string())?;
    (*op, *stamp) = (derived.0, Some(derived.1));
    Ok(())
}

/// Offer a refusal for want of authority to the sample the audit trail keeps.
fn record_refusal(state: &ServerState, op: &IdentityOp, stamp: &IdentityStamp) {
    state.isolation.offer_denial(
        &stamp.actor.principal_id,
        op.name(),
        IdentityRefusal::NotAuthorized.as_str(),
    );
}

type Outcome = Result<
    medulla_identity_core_types::identity::IdentityReply<
        medulla_identity_core_types::acl::RequestContextClaims,
    >,
    String,
>;

/// Whether an external caller was refused for want of authority.
fn lacks_authority(outcome: &Outcome, authority: ElevationStampAuthority) -> bool {
    let refused = IdentityRefusal::NotAuthorized.as_str();
    authority == ElevationStampAuthority::External
        && outcome
            .as_ref()
            .is_err_and(|error| error.starts_with(refused))
}

/// Answer an op that has nothing to write; `None` when it has.
///
/// The read lock is held to take the state and the standing of the caller together, and is
/// given back before the answer is made. A withdrawal that was answered before this read
/// began is therefore in that state, and the answer comes from this one state alone.
async fn read_identity(
    state: &Arc<RwLock<ServerState>>,
    op: &IdentityOp,
    stamp: &IdentityStamp,
    context: &VerifiedRequestContext,
    authority: ElevationStampAuthority,
) -> Option<Outcome> {
    if !resolution_context::may_be_answered(op) {
        return None;
    }
    let (reading, server) = {
        let guard =
            medulla_server_graph_request_boundary::dispatch::shared::timed_read(state).await;
        (
            guard.isolation.identity_reading(&stamp.actor.principal_id),
            Arc::clone(&guard.context),
        )
    };
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let caller = resolution_context::ReadCaller {
        context,
        authority,
        server: &server,
    };
    let outcome =
        resolution_context::answer_and_compose(&reading, op, stamp, &caller, now_ms).transpose()?;
    if lacks_authority(&outcome, authority) {
        record_refusal(&*state.read().await, op, stamp);
    }
    Some(outcome)
}

/// Apply one stamped identity op.
pub async fn dispatch_identity(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    context: &VerifiedRequestContext,
    authority: ElevationStampAuthority,
    (op, stamp): (IdentityOp, Option<IdentityStamp>),
) -> Response {
    let Some(stamp) = stamp else {
        return Response::err(req_id, UNSTAMPED);
    };
    if authority == ElevationStampAuthority::External && stamp.actor != identity_actor(context) {
        return Response::err(req_id, FORGED);
    }
    if let Some(answer) = read_identity(state, &op, &stamp, context, authority).await {
        return respond(req_id, &op, &stamp, answer);
    }
    let mut guard = medulla_server_api::state::timed_write(state).await;
    // Credential expiry and session touches use time at apply, not before contention.
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let outcome =
        resolution_context::apply_and_compose(&mut guard, &op, &stamp, context, authority, now_ms);
    if lacks_authority(&outcome, authority) {
        record_refusal(&guard, &op, &stamp);
    }
    let outcome = mfa_totp::finish(&guard, &op, &stamp, now_ms, outcome);
    guard.publish_identity_view();
    drop(guard);
    respond(req_id, &op, &stamp, outcome)
}

pub fn respond(req_id: u64, op: &IdentityOp, stamp: &IdentityStamp, outcome: Outcome) -> Response {
    match outcome {
        Ok(reply) => {
            if op.is_mutation() {
                tracing::info!(
                    target: "medulla::identity::audit",
                    op = op.name(),
                    actor = %stamp.actor.principal_id,
                    "identity op committed"
                );
            }
            match ResultPayload::of::<IdentityResult>(reply) {
                Ok(payload) => Response::ok(req_id, payload),
                Err(error) => Response::err(req_id, error),
            }
        }
        Err(error) => {
            tracing::warn!(
                target: "medulla::identity::audit",
                op = op.name(),
                actor = %stamp.actor.principal_id,
                %error,
                "identity op refused"
            );
            Response::err(req_id, error.to_string())
        }
    }
}
