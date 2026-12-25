//! Sweep engine-owned component bodies no revision holds any more (PA3).
//!
//! An import copies new bodies into the engine-owned Blob CAS (each under the
//! set-like holder `pack:<tenant>:<sha256>`) BEFORE its one Agent Library
//! commit. If that commit then fails -- a head conflict, a crash, a stale plan
//! -- the copied bodies are held by nobody the catalog knows about. This
//! reconciler compares the tenant's engine pack-body holders against the body
//! holder rows of an Agent Library snapshot and releases every holder that no
//! component revision names, so the next `BlobGc` can reclaim the bytes.
//!
//! It holds the tenant's pack lock alone, and an import shares that lock from
//! before its body copy through its commit, so no in-flight import's bodies can
//! be mistaken for orphans. A held body always keeps its holder, so `BlobGc` at
//! any moment cannot remove a body a committed revision names.

#[cfg(all(feature = "blob", feature = "redb"))]
use medulla_server_blob::blob::BlobStateExt;
use std::sync::Arc;

use tokio::sync::RwLock;

#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_persistence_catalog_ledgers::connector_pack::admin::ConnectorPackAdminExt;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

/// How long one sweep's verdict stays useful: the reconciler runs on its own
/// at most this often per tenant stripe, and reports this horizon.
#[cfg(all(feature = "redb", feature = "blob"))]
pub(super) const RECONCILE_INTERVAL_MS: u64 = 60 * 60 * 1000;

/// Run the orphan-body reconciler now.
pub(crate) async fn serve(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: medulla_catalog_types::connector_pack::ConnectorPackReconcileRequest,
) -> Response {
    #[cfg(not(all(feature = "redb", feature = "blob")))]
    {
        let _ = (state, verified, request);
        Response::err(
            req_id,
            "ConnectorPack.reconcile_bodies requires redb and blob",
        )
    }
    #[cfg(all(feature = "redb", feature = "blob"))]
    {
        if request.context.tenant_id != verified.tenant() {
            return Response::err(
                req_id,
                "ACCESS_DENIED: connector pack tenant must match verified request tenant",
            );
        }
        let _tenant_pack_guard = match super::tenant_pack_lock(verified.tenant()).await {
            Ok(guard) => guard,
            Err(cancelled) => return Response::err(req_id, cancelled),
        };
        let method = medulla_protocol_types::protocol::Method::ConnectorPack {
            op: Box::new(
                medulla_catalog_types::connector_pack::ConnectorPackOp::ReconcileBodies { request },
            ),
        };
        match reconcile_locked(state, req_id, verified, &method).await {
            Ok(report) => Response::ok(
                req_id,
                medulla_protocol_types_result_contract::support_04::ResultPayload::of_ref::<
                    medulla_protocol_types::result_contract::storage::ConnectorPackReconcileBodies,
                >(&report),
            ),
            Err(error) => Response::err(req_id, error),
        }
    }
}

/// When each tenant stripe was swept last.
#[cfg(all(feature = "redb", feature = "blob"))]
static LAST_RUN_MS: [std::sync::atomic::AtomicU64; super::PACK_STRIPES] =
    [const { std::sync::atomic::AtomicU64::new(0) }; super::PACK_STRIPES];

/// Whether this tenant's stripe has not been swept within [`RECONCILE_INTERVAL_MS`].
#[cfg(all(feature = "redb", feature = "blob"))]
pub(super) fn is_due(tenant: &str) -> bool {
    let last = LAST_RUN_MS[super::tenant_stripe(tenant)].load(std::sync::atomic::Ordering::Acquire);
    medulla_kernel::kernel::dispatch_support::authoritative_now_ms().saturating_sub(last)
        >= RECONCILE_INTERVAL_MS
}

/// Run the reconciler before an import when it is due ([`is_due`]). The caller
/// holds the pack lock of the tenant alone. A failed sweep never fails the
/// import that triggered it -- the bodies it would have released stay held,
/// which costs disk, not correctness -- but it is logged with its cause and
/// retried by the next due import.
#[cfg(all(feature = "redb", feature = "blob"))]
pub(super) async fn reconcile_if_due(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    context: &medulla_agent_types::agent_library::AgentLibraryMutationContext,
) {
    // Another import may have swept while this one waited for the lock.
    if !is_due(verified.tenant()) {
        return;
    }
    let clock = &LAST_RUN_MS[super::tenant_stripe(verified.tenant())];
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let method = medulla_protocol_types::protocol::Method::ConnectorPack {
        op: Box::new(
            medulla_catalog_types::connector_pack::ConnectorPackOp::ReconcileBodies {
                request: medulla_catalog_types::connector_pack::ConnectorPackReconcileRequest {
                    context: context.clone(),
                },
            },
        ),
    };
    match reconcile_locked(state, req_id, verified, &method).await {
        Ok(_) => clock.store(now_ms, std::sync::atomic::Ordering::Release),
        Err(error) => tracing::warn!(
            code = "CONNECTOR_PACK_RECONCILE_FAILED",
            %error,
            "connector pack body reconcile before import failed"
        ),
    }
}

/// Reconcile one tenant's engine pack bodies. The caller holds the tenant's
/// pack lock; `method` is the request the blob batch is admitted under.
#[cfg(all(feature = "redb", feature = "blob"))]
pub(super) async fn reconcile_locked(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    method: &medulla_protocol_types::protocol::Method,
) -> Result<medulla_catalog_types::connector_pack::PackBodyReconcileReport, String> {
    let store = super::agent_library_store(state).await?;
    let blob = state
        .read()
        .await
        .blob_cursors()
        .cloned()
        .ok_or_else(|| "BODY_MISSING: Blob substrate disabled".to_string())?;
    let authority =
        medulla_server_api_knob_config::carrier::CarrierAuthority::from_verified(verified)?;
    let lane = medulla_server_api_knob_config::routed_write_coalescer::lock_native_writes(
        "blob-cas",
        authority.tenant_scope(),
    )
    .await;
    let (batch, now_ms) = medulla_server_ops::api::ingest::compile_blob_batch(
        blob.store.as_ref(),
        req_id,
        &authority,
        method,
    )?;
    let tenant_id = verified.tenant().to_string();
    medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        let _lane = lane;
        let held = store.connector_pack_held_bodies(&tenant_id)?;
        let request = live_holders(&tenant_id, &held)?;
        let stats = blob
            .store
            .reconcile_holders_batch(&request, &batch, now_ms)?;
        Ok(
            medulla_catalog_types::connector_pack::PackBodyReconcileReport {
                schema_version:
                    medulla_catalog_types::connector_pack::CONNECTOR_PACK_SCHEMA_VERSION,
                tenant_id,
                scanned: held.len() as u64,
                orphaned: stats.holders_released,
                released: stats.references_released,
                next_run_after_ms: now_ms.saturating_add(RECONCILE_INTERVAL_MS),
            },
        )
    })
    .await
    .map_err(|error| format!("connector pack reconcile task failed: {error}"))?
}

/// The reconcile request for one tenant: its whole `pack:<tenant>` holder
/// namespace, with every body a committed revision holds marked live.
#[cfg(all(feature = "redb", feature = "blob"))]
pub(super) fn live_holders(
    tenant_id: &str,
    held: &std::collections::BTreeSet<medulla_types_contract::contract::Digest256>,
) -> Result<medulla_server_blob::blob::store::HolderReconcile, String> {
    use medulla_server_blob::blob::engine_bodies::engine_body_holder;
    use medulla_server_blob::blob::engine_bodies::engine_body_holder_namespace;
    use medulla_server_blob::blob::store::HolderId;
    use medulla_server_blob::blob::store::HolderNamespace;
    use medulla_server_blob::blob::store::HolderReconcile;

    let namespace = HolderNamespace::new(&engine_body_holder_namespace(tenant_id))?;
    let live = held
        .iter()
        .map(|body| HolderId::new(&engine_body_holder(tenant_id, body)))
        .collect::<Result<Vec<_>, _>>()?;
    HolderReconcile::new(namespace, live)
}
