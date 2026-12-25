//! Activation of a held connector-pack release when its change request is applied
//! (MEDULLA-TYPED-PACKS-R107.6).
//!
//! `Stewardship.Apply` on a change request whose target is `pack:<connector>` lands here. The
//! release was staged with its whole pack when it was held, so activation reads the staged
//! import back and runs it through the one import path with the release approved: the release
//! machine's `ContractHistory::approve` is the activation, and the import commit installs the
//! full pack (members, ontology, shapes) as the connector's head and clears the held slot.

#[cfg(all(feature = "redb", feature = "shacl", feature = "blob"))]
use medulla_server_blob::blob::BlobStateExt;
use std::sync::Arc;

use tokio::sync::RwLock;

#[cfg(all(feature = "redb", feature = "shacl", feature = "blob"))]
use medulla_persistence_catalog_ledgers::connector_pack::release::ConnectorPackReleaseExt;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

use medulla_catalog_source_types::stewardship::{ChangeRequest, PACK_TARGET_PREFIX};
use medulla_catalog_types::connector_pack::contract_version::{HoldDecision, HoldRequest};

/// Refuse `ACCESS_DENIED` unless the caller may open the change request of a held release: it may
/// import packs, or it administers the engine. Whoever opens the request chooses the graph whose
/// stewards decide, so this right is the one of the release itself (MEDULLA-TYPED-PACKS-R107.7).
#[cfg(all(feature = "redb", feature = "shacl", feature = "blob"))]
pub async fn require_release_requester(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
) -> Result<(), String> {
    if !verified.allows_action("agent:pack-control") {
        return Err(
            "ACCESS_DENIED: the change request of a connector pack needs \
                    agent:pack-control"
                .to_string(),
        );
    }
    let administers = {
        let state = state.read().await;
        state.isolation.has_admin_capability(verified.agent_id())
    };
    if administers {
        return Ok(());
    }
    super::require_pack_admin(state, verified).await
}

/// The stored change request that the held release of `target` with `proposed_digest` waits for.
#[cfg(all(feature = "redb", feature = "shacl", feature = "blob"))]
pub async fn awaited_request(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    target: &str,
    proposed_digest: &str,
) -> Result<Option<HoldRequest>, String> {
    let Some(connector) = target.strip_prefix(PACK_TARGET_PREFIX) else {
        return Ok(None);
    };
    let connector = medulla_types_contract::contract::ResourceId::new(connector)
        .map_err(|error| error.to_string())?;
    let store = super::agent_library_store(state).await?;
    let held = store.connector_pack_pending_release(verified.tenant(), &connector)?;
    Ok(held
        .filter(|held| held.change_request.proposed_digest == proposed_digest)
        .and_then(|held| held.waits_for))
}

/// Let the held release behind `opened` wait for the stored request `request`, in place of `gone`
/// when that one is no longer stored. A request that holds nothing changes nothing.
#[cfg(all(feature = "redb", feature = "shacl", feature = "blob"))]
pub async fn bind_held_release(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    opened: &ChangeRequest,
    request: HoldRequest,
    gone: Option<HoldRequest>,
) -> Result<(), String> {
    let Some(connector) = opened.target.strip_prefix(PACK_TARGET_PREFIX) else {
        return Ok(());
    };
    let connector = medulla_types_contract::contract::ResourceId::new(connector)
        .map_err(|error| error.to_string())?;
    let _turn = super::tenant_pack_lock(verified.tenant()).await?;
    let store = super::agent_library_store(state).await?;
    let digest = opened.proposed_digest.clone();
    let held = store
        .connector_pack_pending_release(verified.tenant(), &connector)?
        .filter(|held| held.change_request.proposed_digest == digest);
    if held.is_none_or(|held| held.waits_for.as_ref() == Some(&request)) {
        return Ok(());
    }
    let context = release_context(&store, req_id, verified, "connector-pack:release-hold")?;
    medulla_server_api::api::dispatch_support::blocking_task(
        "connector pack release request",
        move || {
            store.bind_connector_pack_release(context, &connector, &digest, &request, gone.as_ref())
        },
    )
    .await
}

/// Activate the release held behind the change request `request`, which `decision` approved.
/// `Ok(None)` when its target is not a pack. Refuses `PACK_RELEASE_NOT_HELD` when no release is
/// held behind that request, `ACCESS_DENIED` when the release waits for another one, and
/// `PACK_PLAN_STALE` when another release took the place of the one it held: what the reviewers
/// approved can no longer be installed.
#[cfg(all(feature = "redb", feature = "shacl", feature = "blob"))]
pub async fn activate_held_release(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: &ChangeRequest,
    decision: HoldDecision,
) -> Result<Option<String>, String> {
    use medulla_types_contract::contract::ResourceId;

    let Some(connector) = request.target.strip_prefix(PACK_TARGET_PREFIX) else {
        return Ok(None);
    };
    let connector = ResourceId::new(connector).map_err(|error| error.to_string())?;
    let tenant_pack_guard = super::tenant_pack_lock(verified.tenant()).await?;
    let store = super::agent_library_store(state).await?;
    let blob = state
        .read()
        .await
        .blob_cursors()
        .cloned()
        .ok_or_else(|| "BODY_MISSING: Blob substrate disabled".to_string())?;
    let context = release_context(&store, req_id, verified, "connector-pack:import")?;
    let tenant = verified.tenant().to_string();
    // The approving agent commits the staged head, so its record names that agent
    // (MEDULLA-TYPED-PACKS-R074.2).
    let importer = verified.agent_id().to_string();
    let proposed_digest = request.proposed_digest.clone();
    let cancel = medulla_server_api::request_scope::current();
    let usage = medulla_h_admin_schema::admin::connector_pack::import::release::GraphClassUsage {
        state: Arc::clone(state),
        // The change request lives in the graph, whose right the approval was asked for.
        class_of_graph: None,
    };
    medulla_server_api::api::dispatch_support::blocking_task(
        "connector pack release activation",
        move || {
            let _held = tenant_pack_guard;
            let ended = store.connector_pack_ended_releases(&tenant, &connector)?;
            let held = store
                .connector_pack_pending_release(&tenant, &connector)?
                .filter(|held| held.change_request.proposed_digest == proposed_digest)
                .ok_or_else(|| {
                    let ended = ended
                        .iter()
                        .find(|ended| ended.change_request.proposed_digest == proposed_digest);
                    match ended {
                        Some(ended) => format!(
                            "PACK_PLAN_STALE: the held release {} was superseded by {}",
                            ended.version,
                            ended.superseded_by.as_deref().unwrap_or("another one"),
                        ),
                        None => {
                            "PACK_RELEASE_NOT_HELD: no release is held behind this change request"
                                .to_string()
                        }
                    }
                })?;
            held.admit_decision(&decision)?;
            let version = held.release.version.version.clone();
            medulla_h_admin_schema::admin::connector_pack::import::commit_staged(
                &store,
                &*blob.store,
                context,
                &held,
                &importer,
                &cancel,
                &usage,
            )?;
            Ok(Some(version))
        },
    )
    .await
}

/// End the hold of the release behind a change request that `decision` rejected for `reason`. A
/// target that is no pack, and a request that holds nothing, change nothing.
#[cfg(all(feature = "redb", feature = "shacl", feature = "blob"))]
pub async fn reject_held_release(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: &ChangeRequest,
    decision: HoldDecision,
    reason: Option<&str>,
) -> Result<(), String> {
    let Some(connector) = request.target.strip_prefix(PACK_TARGET_PREFIX) else {
        return Ok(());
    };
    let connector = medulla_types_contract::contract::ResourceId::new(connector)
        .map_err(|error| error.to_string())?;
    let _turn = super::tenant_pack_lock(verified.tenant()).await?;
    let store = super::agent_library_store(state).await?;
    let held = store.connector_pack_pending_release(verified.tenant(), &connector)?;
    let digest = request.proposed_digest.clone();
    if held.is_none_or(|held| held.change_request.proposed_digest != digest) {
        return Ok(());
    }
    let context = release_context(&store, req_id, verified, "connector-pack:release-hold")?;
    let reason = reason.map_or_else(
        || format!("rejected by {}", decision.decided_by),
        str::to_string,
    );
    medulla_server_api::api::dispatch_support::blocking_task(
        "connector pack release rejection",
        move || {
            store.reject_connector_pack_release(context, &connector, &digest, &decision, &reason)
        },
    )
    .await
}

/// The mutation context of a verified caller for one write on held releases.
#[cfg(all(feature = "redb", feature = "shacl", feature = "blob"))]
fn release_context(
    store: &medulla_persistence_records::agent_library::AgentLibraryStore,
    req_id: u64,
    verified: &VerifiedRequestContext,
    purpose: &str,
) -> Result<medulla_agent_types::agent_library::AgentLibraryMutationContext, String> {
    let shell = medulla_agent_types::agent_library::AgentLibraryMutationContext {
        request_id: 0,
        principal: String::new(),
        caller_principal: String::new(),
        attempt_nonce: medulla_types_contract::contract::Nonce::minted(),
        tenant_id: verified.tenant().to_string(),
        actor_scope: String::new(),
        purpose_id: String::new(),
        policy_revision: String::new(),
        policy_digest: String::new(),
        policy_decision_id: String::new(),
        idempotency_key: String::new(),
        expected_revision: None,
        trace_id: None,
        created_at_ms: 0,
    };
    medulla_persistence_records::agent_library::context::bind_agent_library_context(
        store, req_id, verified, shell, purpose, true,
    )
}

/// Without the redb store, the release machine or the blob store no release is held, so none
/// ends.
#[cfg(not(all(feature = "redb", feature = "shacl", feature = "blob")))]
pub async fn reject_held_release(
    _state: &Arc<RwLock<ServerState>>,
    _req_id: u64,
    _verified: &VerifiedRequestContext,
    _request: &ChangeRequest,
    _decision: HoldDecision,
    _reason: Option<&str>,
) -> Result<(), String> {
    Ok(())
}

/// Without the redb store, the release machine or the blob store no release is held, so none
/// activates.
#[cfg(not(all(feature = "redb", feature = "shacl", feature = "blob")))]
pub async fn activate_held_release(
    _state: &Arc<RwLock<ServerState>>,
    _req_id: u64,
    _verified: &VerifiedRequestContext,
    _request: &ChangeRequest,
    _decision: HoldDecision,
) -> Result<Option<String>, String> {
    Ok(None)
}

/// Without the redb store, the release machine or the blob store no release is held, so its change
/// request is one like any other.
#[cfg(not(all(feature = "redb", feature = "shacl", feature = "blob")))]
pub async fn require_release_requester(
    _state: &Arc<RwLock<ServerState>>,
    _verified: &VerifiedRequestContext,
) -> Result<(), String> {
    Ok(())
}

/// Without the redb store, the release machine or the blob store no release waits.
#[cfg(not(all(feature = "redb", feature = "shacl", feature = "blob")))]
pub async fn awaited_request(
    _state: &Arc<RwLock<ServerState>>,
    _verified: &VerifiedRequestContext,
    _target: &str,
    _proposed_digest: &str,
) -> Result<Option<HoldRequest>, String> {
    Ok(None)
}

/// Without the redb store, the release machine or the blob store no release waits.
#[cfg(not(all(feature = "redb", feature = "shacl", feature = "blob")))]
pub async fn bind_held_release(
    _state: &Arc<RwLock<ServerState>>,
    _req_id: u64,
    _verified: &VerifiedRequestContext,
    _opened: &ChangeRequest,
    _request: HoldRequest,
    _gone: Option<HoldRequest>,
) -> Result<(), String> {
    Ok(())
}
