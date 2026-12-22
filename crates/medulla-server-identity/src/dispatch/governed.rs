//! Governed-change dispatch (EH-560).
//!
//! As with elevations, who acted is never read from the body:
//! [`stamp_governed_actor`] overwrites `Method::GovernedChange.actor` from the
//! verified context at the request boundary, before consensus routing; a
//! replicated apply uses its leader's stamp and nothing else.

#[cfg(feature = "security")]
use medulla_isolation::isolation::GovernedError;
use medulla_mutation_types_harness_metrics::governed_change::GovernedActor;
#[cfg(feature = "security")]
use medulla_mutation_types_harness_metrics::governed_change::GovernedChangeOp;
#[cfg(feature = "security")]
use medulla_protocol_types_result_contract::result_contract::security::GovernedApprove;
use medulla_protocol_types_result_contract::result_contract::security::GovernedGet;
use medulla_protocol_types_result_contract::result_contract::security::GovernedList;
use medulla_protocol_types_result_contract::result_contract::security::GovernedPropose;
use medulla_protocol_types_result_contract::result_contract::security::GovernedRevoke;

use super::elevation::ElevationStampAuthority;
use medulla_protocol_types::protocol::Method;
#[cfg(feature = "security")]
use medulla_protocol_types_result_contract::support_04::Response;
#[cfg(feature = "security")]
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

/// The actor of a verified request: its identities (hashed), whether it is
/// delegated, and its EXACT `governance:*` scopes.
pub fn governed_actor(context: &VerifiedRequestContext) -> GovernedActor {
    let claims = context.claims();
    let scopes = claims
        .scopes
        .iter()
        .filter(|scope| scope.starts_with("governance:") && !scope.ends_with(":*"))
        .cloned()
        .collect();
    let identities = std::iter::once(claims.principal.as_str())
        .chain(claims.delegation.iter().map(String::as_str));
    GovernedActor::from_identities(
        &claims.agent_id,
        context.tenant(),
        identities,
        !claims.delegation.is_empty(),
        scopes,
    )
}

/// Overwrite an external governed op's actor from its verified context.
pub fn stamp_governed_actor(
    method: &mut Method,
    context: &VerifiedRequestContext,
    authority: ElevationStampAuthority,
) {
    if authority == ElevationStampAuthority::Replicated {
        return;
    }
    if let Method::GovernedChange { actor, .. } = method {
        *actor = Some(governed_actor(context));
    }
}

/// Serve one governed op against the RBAC policy image.
#[cfg(feature = "security")]
pub async fn dispatch_governed_change(
    state: &std::sync::Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
    req_id: u64,
    context: &VerifiedRequestContext,
    authority: ElevationStampAuthority,
    (op, stamped): (GovernedChangeOp, Option<GovernedActor>),
) -> Response {
    let actor = match (authority, stamped) {
        (ElevationStampAuthority::External, _) => governed_actor(context),
        (ElevationStampAuthority::Replicated, Some(actor)) => actor,
        (ElevationStampAuthority::Replicated, None) => {
            return Response::err(
                req_id,
                "GOVERNED_ACTOR_UNSTAMPED: a replicated governed op must carry its actor",
            )
        }
    };
    let mut guard = medulla_server_api::state::timed_write(state).await;
    let isolation = &mut guard.isolation;
    let now_ms = isolation.governed_now_ms();
    let outcome = match &op {
        GovernedChangeOp::Propose { request } => isolation
            .try_propose_change(&actor, request, now_ms)
            .map(ResultPayload::of::<GovernedPropose>),
        GovernedChangeOp::Approve { request } => isolation
            .try_approve_change(&actor, request, now_ms)
            .map(ResultPayload::of::<GovernedApprove>),
        GovernedChangeOp::Revoke { change_id } => isolation
            .try_revoke_change(&actor, change_id, now_ms)
            .map(ResultPayload::of::<GovernedRevoke>),
        GovernedChangeOp::Get { change_id } => isolation
            .rbac()
            .governed()
            .view(change_id, &actor, now_ms)
            .map(ResultPayload::of::<GovernedGet>)
            .map_err(GovernedError::Refused),
        GovernedChangeOp::List => Ok(ResultPayload::of::<GovernedList>(
            isolation.rbac().governed().views(&actor, now_ms),
        )),
    };
    drop(guard);
    match outcome {
        Ok(Ok(payload)) => {
            if op.is_mutation() {
                tracing::info!(
                    target: "medulla::governance::audit",
                    op = op.name(),
                    actor = %actor.agent_id,
                    "governed change transition committed"
                );
            }
            Response::ok(req_id, payload)
        }
        Ok(Err(error)) => Response::err(req_id, error),
        Err(error) => Response::err(req_id, error.to_string()),
    }
}
