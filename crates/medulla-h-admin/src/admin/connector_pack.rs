//! `Method::ConnectorPack`: atomic connector MCP pack import and its admin
//! surface (RF-ADR-009).
//!
//! The op match below is the whole routing decision and it is EXHAUSTIVE, with
//! no catch-all: a new operation must be given an owner here rather than
//! inheriting one. Each arm's target is owned by a different package after S1,
//! which is why they are separate functions rather than one body.

#[cfg(all(feature = "blob", feature = "redb"))]
use medulla_server_blob::blob::BlobStateExt;
use std::sync::Arc;
#[cfg(feature = "redb")]
use std::sync::OnceLock;

use tokio::sync::RwLock;

#[cfg(feature = "redb")]
use medulla_catalog_types::connector_pack::previous_release::StatusForm335;
use medulla_protocol_types_result_contract::support_04::Response;
#[cfg(feature = "redb")]
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_server_api_knob_config::carrier::CarrierAuthority;

use medulla_h_admin_content::admin::catalog_authority;
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_h_admin_schema::admin::connector_pack::import;
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_persistence_catalog_ledgers::connector_pack::catalog_authority::McpCatalogAuthorityExt;
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_persistence_catalog_ledgers::connector_pack::undecodable::ConnectorPackUndecodableExt;
use medulla_persistence_catalog_ledgers::connector_pack::ConnectorPackCatalogExt;

pub(crate) mod admin;
mod approval;
mod conformance;
mod describe;
#[cfg(feature = "redb")]
pub mod importer_setting;
mod overview;
#[cfg(all(feature = "redb", feature = "blob"))]
mod places;
pub(crate) mod reconcile;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod release_approval;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod reproject;
mod self_served_catalog;

/// Route one connector-pack operation to the handler that owns it. `class_of_graph` is the class
/// an imported pack declares only with the right to its graph.
pub async fn handle_connector_pack(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    op: medulla_catalog_types::connector_pack::ConnectorPackOp,
    class_of_graph: Option<medulla_catalog_types::connector_pack::ClassOfGraph>,
) -> Response {
    use medulla_catalog_types::connector_pack::ConnectorPackOp;

    match op {
        ConnectorPackOp::Status { request } => serve_status(state, req_id, verified, request).await,
        ConnectorPackOp::Import { request } => {
            serve_import(state, req_id, verified, request, class_of_graph).await
        }
        ConnectorPackOp::ApproveSource { request } => {
            approval::serve(state, req_id, verified, request).await
        }
        ConnectorPackOp::Bind { request } => {
            admin::serve_bind(state, req_id, verified, request).await
        }
        ConnectorPackOp::Unbind { request } => {
            admin::serve_unbind(state, req_id, verified, request).await
        }
        ConnectorPackOp::Retire { request } => {
            admin::serve_retire(state, req_id, verified, request).await
        }
        ConnectorPackOp::Reproject { request } => {
            reproject::serve(state, req_id, verified, request).await
        }
        ConnectorPackOp::ReconcileBodies { request } => {
            reconcile::serve(state, req_id, verified, request).await
        }
        ConnectorPackOp::ReconcileCatalog { request } => {
            serve_mounted_reconcile(state, req_id, verified, *request).await
        }
        ConnectorPackOp::AttestSelfServedCatalog { request } => {
            self_served_catalog::serve(state, req_id, verified, *request).await
        }
        ConnectorPackOp::CatalogAuthorityStatus { request } => {
            catalog_authority::serve_status(state, req_id, verified, request).await
        }
        ConnectorPackOp::CatalogOwnerPrincipal { request } => {
            catalog_authority::serve_owner_principal(state, req_id, verified, request).await
        }
        ConnectorPackOp::CatalogBindingStatus { request } => {
            catalog_authority::serve_binding_status(state, req_id, verified, request).await
        }
        ConnectorPackOp::CatalogRequestOwnerPrincipal { request } => {
            catalog_authority::serve_request_owner_principal(state, req_id, verified, request).await
        }
        ConnectorPackOp::CatalogReconciliationReceipt { request } => {
            catalog_authority::serve_reconciliation_receipt(state, req_id, verified, request).await
        }
        ConnectorPackOp::ConformanceEvidence { request } => {
            conformance::serve_read(state, req_id, verified, request).await
        }
        ConnectorPackOp::RevokeConformanceEvidence { request } => {
            conformance::serve_revoke(state, req_id, verified, request).await
        }
        ConnectorPackOp::Overview { request } => {
            overview::serve(state, req_id, verified, request).await
        }
        ConnectorPackOp::Describe { request } => {
            describe::serve(state, req_id, verified, *request).await
        }
    }
}

/// Pin the catalog of a mounted server under the locks of an import of its connector, so no import
/// reads a binding that is replaced before it commits (MEDULLA-TYPED-PACKS-R041.8).
async fn serve_mounted_reconcile(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: medulla_catalog_types::connector_pack::McpCatalogReconcileRequest,
) -> Response {
    #[cfg(feature = "redb")]
    let _pack_guard = {
        let tenant = request.context.tenant_id.as_str();
        // The role first: who may not attest holds no lock of a connector.
        if let Err(denied) = catalog_authority::require_catalog_attester(verified, tenant, true) {
            return Response::err(req_id, denied);
        }
        let connector =
            medulla_persistence_records::connector_pack_rows::pack_connector(&request.component_id);
        let server = request.server_name.as_str();
        match import_lock(verified.tenant(), [connector.unwrap_or(server), server]).await {
            Ok(guard) => guard,
            Err(cancelled) => return Response::err(req_id, cancelled),
        }
    };
    catalog_authority::serve(state, req_id, verified, request).await
}

#[cfg(feature = "redb")]
async fn agent_library_store(
    state: &Arc<RwLock<ServerState>>,
) -> Result<Arc<medulla_persistence_records::agent_library::AgentLibraryStore>, String> {
    medulla_persistence_records::agent_library::shared_agent_library(state).await
}

/// Read one connector's head, member counts, last receipt and warnings.
async fn serve_status(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: medulla_catalog_types::connector_pack::ConnectorPackStatusRequest,
) -> Response {
    #[cfg(not(feature = "redb"))]
    {
        let _ = (state, verified, request);
        Response::err(req_id, "ConnectorPack requires the redb feature")
    }
    #[cfg(feature = "redb")]
    {
        if request.tenant_id
            != medulla_persistence_catalog_ledgers::connector_pack::pack_tenant_key(verified)
        {
            return Response::err(
                req_id,
                "ACCESS_DENIED: connector pack tenant must match verified request tenant",
            );
        }
        let store = match agent_library_store(state).await {
            Ok(store) => store,
            Err(error) => return Response::err(req_id, error),
        };
        // The store read is synchronous redb work: off the async runtime (BUG-009).
        let (tenant_id, connector) = (request.tenant_id.clone(), request.connector.clone());
        let full = request.full;
        let status = medulla_server_api::api::dispatch_support::blocking_task(
            "connector pack status",
            move || store.connector_pack_status(&tenant_id, &connector),
        )
        .await;
        match status {
            Ok(mut status) => {
                if !verified.allows_action("agent:pack-control") {
                    status.importer = None;
                }
                if !full {
                    // MEDULLA-CONTRACT-R081.5: the client did not ask for the fields of this
                    // release.
                    log_left_out_proofs(&status);
                    return Response::ok(req_id, ResultPayload::raw(&StatusForm335::from(&status)));
                }
                Response::ok(
                    req_id,
                    ResultPayload::of_ref::<
                        medulla_protocol_types::result_contract::storage::ConnectorPackStatus,
                    >(&status),
                )
            }
            Err(error) => Response::err(req_id, error),
        }
    }
}

/// The form of release 3.3.5 has no warning about a proof, so the log names what it leaves out.
#[cfg(feature = "redb")]
fn log_left_out_proofs(status: &medulla_catalog_types::connector_pack::ConnectorPackStatus) {
    use medulla_catalog_types::connector_pack::PackWarningCode;
    let unproven = status.warnings.as_slice().iter().filter(|row| {
        matches!(
            row.code,
            PackWarningCode::ProofDigestMismatch | PackWarningCode::ProofNotProven
        )
    });
    let count = unproven.count();
    if count > 0 {
        tracing::warn!(
            connector = status.connector.as_str(),
            count,
            "a pack status in the form of 3.3.5 leaves out warnings about unproven payloads"
        );
    }
}

/// Validate the already-published archive and every concurrency/authority
/// precondition without publishing a partial catalog. The final atomic
/// component/body-holder writer is deliberately a hard prerequisite.
///
/// What reads only the pack runs before the tenant's lock, so imports that arrive together
/// check side by side; everything that reads stored state runs under the lock, also when it
/// ran before (MEDULLA-TYPED-PACKS-R041.5).
async fn serve_import(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: Box<medulla_catalog_types::connector_pack::ConnectorPackImportRequest>,
    class_of_graph: Option<medulla_catalog_types::connector_pack::ClassOfGraph>,
) -> Response {
    #[cfg(not(all(feature = "redb", feature = "blob")))]
    {
        let _ = (state, verified, request, class_of_graph);
        Response::err(req_id, "ConnectorPack.import requires redb and blob")
    }
    #[cfg(all(feature = "redb", feature = "blob"))]
    {
        let tenant = medulla_persistence_catalog_ledgers::connector_pack::pack_tenant_key(verified);
        // Who may not import takes no place, whatever length the request claims.
        if let Err(denied) = require_pack_admin(state, verified).await {
            return Response::err(req_id, denied);
        }
        // Held to the end: it bounds the archives a tenant keeps in memory.
        let _place = match import_place(tenant, request.index.archive.length).await {
            Ok(place) => place,
            Err(cancelled) => return Response::err(req_id, cancelled),
        };
        let (request, checked) = match check_before_lock(state, req_id, verified, request).await {
            Ok(checked) => checked,
            Err(error) => return Response::err(req_id, error),
        };
        if let Err(error) = reconcile_before_import(state, req_id, verified, &request).await {
            return Response::err(req_id, error);
        }
        let names = [
            request.index.connector.as_str(),
            request.index.server.name.as_str(),
        ];
        let pack_guard = match import_lock(tenant, names).await {
            Ok(guard) => guard,
            Err(cancelled) => return Response::err(req_id, cancelled),
        };
        // Bound again: the record carries the time of the commit, not of the check.
        let request = match bind_import_context(state, req_id, verified, request).await {
            Ok(request) => request,
            Err(error) => return Response::err(req_id, error),
        };
        let pack_digest = request.index.pack_digest;
        let outcome = match preflight_import(state, verified, &request, checked).await {
            Ok(Preflight::Unchanged(result)) => Ok(result),
            Ok(Preflight::Ready {
                store,
                blob,
                archive,
            }) => {
                import::validate_and_commit(
                    store,
                    blob,
                    verified,
                    *request,
                    archive,
                    pack_guard,
                    std::sync::Arc::new(import::release::GraphClassUsage {
                        state: std::sync::Arc::clone(state),
                        class_of_graph,
                    }),
                )
                .await
            }
            Err(error) => Err(error),
        };
        // The archive and everything read from it are gone.
        drop(medulla_server_api::api::dispatch_support::give_back_freed_memory());
        match outcome.or_else(|error| rejection_for(pack_digest, error)) {
            Ok(result) => Response::ok(
                req_id,
                ResultPayload::of_ref::<
                    medulla_protocol_types::result_contract::storage::ConnectorPackImport,
                >(&result),
            ),
            Err(error) => Response::err(req_id, error),
        }
    }
}

/// A refusal a validation rule names is a `Rejected` RESULT carrying that
/// violation, wherever the rule happened to be checked (preflight, archive
/// read, planning): a caller branches on violations, never on where they were
/// found. Every other error -- a head conflict, an idempotency clash, a missing
/// body -- stays an error response, because it says retry or look elsewhere.
#[cfg(all(feature = "redb", feature = "blob"))]
fn rejection_for(
    pack_digest: medulla_types_contract::contract::Digest256,
    error: String,
) -> Result<medulla_catalog_types::connector_pack::PackImportResult, String> {
    let (code, detail) = error.split_once(':').unwrap_or((error.as_str(), ""));
    let Ok(code) = serde_json::from_value::<medulla_catalog_types::connector_pack::PackViolationCode>(
        serde_json::Value::String(code.trim().to_string()),
    ) else {
        return Err(error);
    };
    let violation = medulla_catalog_types::connector_pack::PackViolation {
        code,
        uri: None,
        detail: detail.trim().chars().take(1024).collect(),
    };
    Ok(
        medulla_catalog_types::connector_pack::PackImportResult::Rejected {
            pack_digest: Some(pack_digest),
            violations: medulla_types_contract::contract::BoundedVec::new(vec![violation])?,
            budget_exhausted: false,
            held: None,
        },
    )
}

/// The lock of one tenant's packs, from a bounded striped table that keeps no
/// attacker-controlled tenant strings.
///
/// A pack write that can touch any pack of the tenant -- retire,
/// approval, the attestation of a source and the body reconciler -- holds it
/// alone, so none of them interleaves between what another write read and the
/// commit that relies on it. An import, the attestation of the catalog a
/// connector serves itself, and the change of the importer of one connector
/// hold it together with those of other connectors
/// ([`import_lock`]).
///
/// A waiter whose request is cancelled (EH-536: client gone, deadline expired)
/// stops queueing and gets the `CANCELLED` error instead of the lock. A running import is never
/// ended for a waiting write, and new imports wait behind that write. So the refusal names the
/// imports it waited for, and so does the log once the wait is long.
#[cfg(feature = "redb")]
async fn tenant_pack_lock(
    tenant_id: &str,
) -> Result<tokio::sync::OwnedRwLockWriteGuard<()>, String> {
    let stripe = Arc::clone(&tenant_locks()[tenant_stripe(tenant_id)]);
    let mut lock = Box::pin(unless_cancelled(stripe.write_owned()));
    let taken = match tokio::time::timeout(LONG_WAIT, &mut lock).await {
        Ok(taken) => taken,
        Err(_) => {
            tracing::warn!(
                code = "CONNECTOR_PACK_WRITE_WAITS",
                imports = %running::imports_of(tenant_id),
                "a write to the packs of a tenant waits for running imports; new imports wait behind it"
            );
            lock.await
        }
    };
    taken.map_err(|error| format!("{error}; it waited for {}", running::imports_of(tenant_id)))
}

/// A write that waits longer for the packs of a tenant tells it in the log.
#[cfg(feature = "redb")]
const LONG_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The writes that share the packs of a tenant now, so that one that waits for them can name them.
#[cfg(feature = "redb")]
mod running {
    use std::sync::{Mutex, MutexGuard};
    use std::time::Instant;

    use medulla_kernel::lock_recovery::LockRecovery as _;

    struct Import {
        tenant: String,
        connector: String,
        since: Instant,
    }

    static IMPORTS: Mutex<Vec<Import>> = Mutex::new(Vec::new());

    fn imports() -> MutexGuard<'static, Vec<Import>> {
        IMPORTS.lock_recovering("the running pack imports")
    }

    /// One entry, until it is dropped.
    pub(super) struct Entry(Instant, String);

    impl Entry {
        pub(super) fn new(tenant: &str, connector: &str) -> Self {
            let since = Instant::now();
            imports().push(Import {
                tenant: tenant.to_string(),
                connector: connector.to_string(),
                since,
            });
            Self(since, connector.to_string())
        }
    }

    impl Drop for Entry {
        fn drop(&mut self) {
            let mut imports = imports();
            let own = |one: &Import| one.since == self.0 && one.connector == self.1;
            if let Some(at) = imports.iter().position(own) {
                imports.swap_remove(at);
            }
        }
    }

    /// The oldest writes of this tenant that share it, each with its age.
    pub(super) fn imports_of(tenant: &str) -> String {
        const NAMED: usize = 5;
        let imports = imports();
        let mut own: Vec<_> = imports.iter().filter(|one| one.tenant == tenant).collect();
        own.sort_by_key(|one| one.since);
        let named = own.iter().take(NAMED).map(|one| {
            let seconds = one.since.elapsed().as_secs();
            format!("connector '{}' for {seconds} s", one.connector)
        });
        let named: Vec<String> = named.collect();
        match own.len() {
            0 => "another write to the packs of the tenant".to_string(),
            count if count > NAMED => format!("{} and {} more", named.join(", "), count - NAMED),
            _ => named.join(", "),
        }
    }
}

#[cfg(feature = "redb")]
fn tenant_locks() -> &'static [Arc<RwLock<()>>] {
    static LOCKS: OnceLock<Vec<Arc<RwLock<()>>>> = OnceLock::new();
    LOCKS.get_or_init(|| {
        (0..PACK_STRIPES)
            .map(|_| Arc::new(RwLock::new(())))
            .collect()
    })
}

/// The answer of `wait`, or `CANCELLED` when the running request is given up first.
#[cfg(feature = "redb")]
async fn unless_cancelled<T>(wait: impl std::future::Future<Output = T>) -> Result<T, String> {
    let cancel = medulla_server_api::request_scope::current();
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(medulla_server_api::request_scope::CANCELLED.to_string()),
        value = wait => Ok(value),
    }
}

/// The lock of one connector and of the MCP server its pack names, against another import of it
/// and against a new binding for the catalog of that server. It is the only way to the shared
/// lock of the tenant, so every write that shares the tenant takes the two in the same order.
///
/// The order of the locks of a pack write is connector and server, tenant, then the write
/// transaction of the library. A write that holds the tenant alone takes no connector.
#[cfg(feature = "redb")]
struct ConnectorLock {
    _guards: Vec<tokio::sync::OwnedMutexGuard<()>>,
}

/// The locks one import holds from its first read of stored state until its commit is durable.
#[cfg(feature = "redb")]
struct ImportLock {
    /// Shared with the imports of other connectors, against every other pack write.
    _tenant: tokio::sync::OwnedRwLockReadGuard<()>,
    _connector: ConnectorLock,
    _shown: running::Entry,
}

#[cfg(feature = "redb")]
impl ConnectorLock {
    fn stripe(at: usize) -> Arc<tokio::sync::Mutex<()>> {
        static LOCKS: OnceLock<Vec<Arc<tokio::sync::Mutex<()>>>> = OnceLock::new();
        let locks = LOCKS.get_or_init(|| {
            (0..CONNECTOR_STRIPES)
                .map(|_| Arc::new(tokio::sync::Mutex::new(())))
                .collect()
        });
        Arc::clone(&locks[at])
    }

    /// Names that differ in letter case only share a stripe (MEDULLA-TYPED-PACKS-R106.27).
    fn stripe_of(tenant_id: &str, name: &str) -> usize {
        stripe_of(&(tenant_id, name.to_ascii_lowercase()), CONNECTOR_STRIPES)
    }

    /// Lock the stripes of `names`, each once and in the order of the table, so that two writes
    /// that share a stripe never wait for each other.
    async fn take(tenant_id: &str, names: [&str; 2]) -> Result<Self, String> {
        let stripes =
            std::collections::BTreeSet::from(names.map(|n| Self::stripe_of(tenant_id, n)));
        let mut guards = Vec::with_capacity(stripes.len());
        for at in stripes {
            guards.push(unless_cancelled(Self::stripe(at).lock_owned()).await?);
        }
        Ok(Self { _guards: guards })
    }

    /// Share the tenant with other imports. The lock is fair: a write that waits for the tenant
    /// alone goes before every import that asks after it, so no stream of imports holds it up.
    async fn share_tenant(self, tenant_id: &str, connector: &str) -> Result<ImportLock, String> {
        let tenant = Arc::clone(&tenant_locks()[tenant_stripe(tenant_id)]);
        Ok(ImportLock {
            _tenant: unless_cancelled(tenant.read_owned()).await?,
            _connector: self,
            _shown: running::Entry::new(tenant_id, connector),
        })
    }
}

/// Lock one connector of one tenant, and the MCP server its pack names, for an import, for a change
/// of who may import it, or for the attestation that import relies on (MEDULLA-TYPED-PACKS-R041.6, R041.8). `names` holds the
/// connector and the server.
///
/// Imports of different connectors run side by side: what an import reads and writes in the
/// library is keyed by its connector (head, members, import records, components, release), the
/// bodies are addressed by their content, and each pack is projected into a graph of its own.
/// The one row of another key it reads is the catalog binding of its server.
#[cfg(feature = "redb")]
async fn import_lock(tenant_id: &str, names: [&str; 2]) -> Result<ImportLock, String> {
    let connector = ConnectorLock::take(tenant_id, names).await?;
    connector.share_tenant(tenant_id, names[0]).await
}

/// Run the body reconciler when it is due. It needs the tenant alone, so it runs and gives the
/// lock back before the import takes its own.
#[cfg(all(feature = "redb", feature = "blob"))]
async fn reconcile_before_import(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: &medulla_catalog_types::connector_pack::ConnectorPackImportRequest,
) -> Result<(), String> {
    if reconcile::is_due(verified.tenant()) {
        let _alone = tenant_pack_lock(verified.tenant()).await?;
        reconcile::reconcile_if_due(state, req_id, verified, &request.context).await;
    }
    Ok(())
}

/// The place of one import that is checked, waits for its locks or commits. It bounds the
/// threads and the archives that imports hold, so that other requests keep theirs.
#[cfg(all(feature = "redb", feature = "blob"))]
struct ImportPlace {
    _tenant_archive: tokio::sync::SemaphorePermit<'static>,
    _place: places::Place,
    _archive: tokio::sync::SemaphorePermit<'static>,
}

/// The places of the imports of this process: one for every two cores. The share of a tenant is a
/// quarter of the cores.
#[cfg(all(feature = "redb", feature = "blob"))]
fn import_places() -> &'static Arc<places::Places> {
    static PLACES: OnceLock<Arc<places::Places>> = OnceLock::new();
    PLACES.get_or_init(|| {
        let cores = medulla_server_api::api::dispatch_support::reserved_cpus();
        places::Places::new(cores / 2, (cores / 4).max(2))
    })
}

#[cfg(all(feature = "redb", feature = "blob"))]
async fn import_place(tenant_id: &str, archive_bytes: u64) -> Result<ImportPlace, String> {
    use tokio::sync::Semaphore;

    static TENANTS: [Semaphore; PACK_STRIPES] =
        [const { Semaphore::const_new(TENANT_ARCHIVES_MIB as usize) }; PACK_STRIPES];
    static ARCHIVES: Semaphore = Semaphore::const_new(ARCHIVE_BUDGET_MIB as usize);
    let closed = |error: tokio::sync::AcquireError| error.to_string();
    // The length is what the request says; a larger archive than that is refused when it is read.
    let archive = u32::try_from(archive_bytes.div_ceil(1 << 20))
        .unwrap_or(TENANT_ARCHIVES_MIB)
        .clamp(1, TENANT_ARCHIVES_MIB);
    let tenant = &TENANTS[tenant_stripe(tenant_id)];
    // The archives of the tenant come first: who waits for them holds no place.
    Ok(ImportPlace {
        _tenant_archive: unless_cancelled(tenant.acquire_many(archive))
            .await?
            .map_err(closed)?,
        _place: unless_cancelled(import_places().take(tenant_id)).await??,
        _archive: unless_cancelled(ARCHIVES.acquire_many(archive))
            .await?
            .map_err(closed)?,
    })
}

/// How many MiB of archives the running imports of the process hold at most.
#[cfg(all(feature = "redb", feature = "blob"))]
const ARCHIVE_BUDGET_MIB: u32 = 64;

/// How many of these one tenant stripe holds at most, so that an import that waits for the locks
/// of its tenant leaves room for the imports of others. Unlike a place this is never lent. A larger archive counts as this much.
#[cfg(all(feature = "redb", feature = "blob"))]
const TENANT_ARCHIVES_MIB: u32 = ARCHIVE_BUDGET_MIB / 2;

/// How many stripes the locks of the connectors are spread over.
#[cfg(feature = "redb")]
const CONNECTOR_STRIPES: usize = 1024;

/// Check the pack against itself before the tenant's lock. Only a pack that would be imported
/// as the store stands now is checked; any other answer, a refusal too, is given under the lock,
/// where the store can not change any more.
#[cfg(all(feature = "redb", feature = "blob"))]
async fn check_before_lock(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: Box<medulla_catalog_types::connector_pack::ConnectorPackImportRequest>,
) -> Result<
    (
        Box<medulla_catalog_types::connector_pack::ConnectorPackImportRequest>,
        Option<import::CheckedArchive>,
    ),
    String,
> {
    let request = bind_import_context(state, req_id, verified, request).await?;
    match preflight_import(state, verified, &request, None).await {
        Ok(Preflight::Ready { archive, .. }) => {
            let (request, checked) = import::check_before_lock(request, archive.archive).await?;
            Ok((request, Some(checked)))
        }
        Ok(Preflight::Unchanged(_)) | Err(_) => Ok((request, None)),
    }
}

/// How many stripes the per-tenant pack state is spread over.
#[cfg(feature = "redb")]
const PACK_STRIPES: usize = 64;

/// The stripe one tenant's pack lock and reconcile clock live in.
#[cfg(feature = "redb")]
fn tenant_stripe(tenant_id: &str) -> usize {
    stripe_of(&tenant_id, PACK_STRIPES)
}

#[cfg(feature = "redb")]
fn stripe_of(key: &impl std::hash::Hash, stripes: usize) -> usize {
    use std::hash::Hasher;

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    (hasher.finish() as usize) % stripes
}

/// Replace the caller's mutation context with the verified one: principal,
/// actor scope, attempt nonce, policy and time are the engine's to stamp, never
/// the request body's.
#[cfg(all(feature = "redb", feature = "blob"))]
async fn bind_import_context(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    mut request: Box<medulla_catalog_types::connector_pack::ConnectorPackImportRequest>,
) -> Result<Box<medulla_catalog_types::connector_pack::ConnectorPackImportRequest>, String> {
    let store = agent_library_store(state).await?;
    request.context =
        medulla_persistence_records::agent_library::context::bind_agent_library_context(
            &store,
            req_id,
            verified,
            request.context.clone(),
            "connector-pack:import",
            true,
        )?;
    Ok(request)
}

#[cfg(all(feature = "redb", feature = "blob"))]
enum Preflight {
    Unchanged(medulla_catalog_types::connector_pack::PackImportResult),
    Ready {
        store: Arc<medulla_persistence_records::agent_library::AgentLibraryStore>,
        blob: Arc<medulla_server_blob::blob::BlobCursors>,
        archive: import::CheckedArchive,
    },
}

#[cfg(all(feature = "redb", feature = "blob"))]
async fn preflight_import(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    request: &medulla_catalog_types::connector_pack::ConnectorPackImportRequest,
    checked: Option<import::CheckedArchive>,
) -> Result<Preflight, String> {
    validate_import_identity(verified, request)?;
    require_pack_admin(state, verified).await?;
    let store = agent_library_store(state).await?;
    // An import replaces stored rows that no longer decode (R041.2); every
    // other read refuses them with PACK_RECORD_UNDECODABLE.
    let status = store.connector_pack_status_with(
        &request.context.tenant_id,
        &request.index.connector,
        medulla_persistence_catalog_ledgers::connector_pack::undecodable::UndecodableRows::Replace,
    )?;
    let bootstrap = state.read().await.connector_pack_importers.clone();
    authorize_importer(
        &store,
        verified,
        &request.index.connector,
        bootstrap.as_deref(),
    )?;
    if let Some(result) = replay_or_unchanged(request, &status)? {
        return Ok(Preflight::Unchanged(result));
    }
    honour_self_served_pin(&store, verified, request)?;
    let blob = import_blob_store(state, request).await?;
    let archive = match checked {
        Some(checked) => checked,
        None => import::CheckedArchive {
            archive: read_import_archive(&blob, verified, request).await?,
            checked: None,
        },
    };
    Ok(Preflight::Ready {
        store,
        blob,
        archive,
    })
}

#[cfg(all(feature = "redb", feature = "blob"))]
fn validate_import_identity(
    verified: &VerifiedRequestContext,
    request: &medulla_catalog_types::connector_pack::ConnectorPackImportRequest,
) -> Result<(), String> {
    if request.context.tenant_id != verified.tenant() {
        return Err(
            "ACCESS_DENIED: connector pack tenant must match verified request tenant".to_string(),
        );
    }
    let expected_key = format!(
        "connector-pack:{}:import:{}:{}",
        request.index.connector.as_str(),
        request.index.pack_digest,
        request
            .expected_head
            .as_ref()
            .map_or(0, |head| head.binding_revision)
    );
    if verified.idempotency_key() != expected_key {
        return Err(
            "IDEMPOTENCY_CONFLICT: ConnectorPack.import requires its deterministic operation key"
                .to_string(),
        );
    }
    medulla_catalog_types::connector_pack::validate_connector(&request.index.connector)?;
    let computed = medulla_catalog_types::connector_pack::digest::pack_digest(&request.index)?;
    if computed != request.index.pack_digest {
        return Err("PACK_DIGEST_MISMATCH: connector pack digest is not canonical".to_string());
    }
    if request.index.schema_version
        != medulla_catalog_types::connector_pack::CONNECTOR_PACK_SCHEMA_VERSION
    {
        return Err("MALFORMED_INDEX: unsupported connector pack schema version".to_string());
    }
    let within = |part: &str, size: u64, bound: u64| {
        let name = &request.index.connector;
        match medulla_catalog_types::connector_pack::too_large(name, part, size, bound) {
            Some(detail) => Err(format!("PACK_TOO_LARGE: {detail}")),
            None => Ok(()),
        }
    };
    within(
        "archive",
        request.index.archive.length,
        medulla_catalog_types::connector_pack::MAX_PACK_ARCHIVE_BYTES,
    )?;
    let encoded =
        medulla_storage_recovery::codec::encode_bounded(&request.index, "connector pack index")?;
    within(
        "index",
        encoded.len() as u64,
        medulla_catalog_types::connector_pack::MAX_PACK_INDEX_BYTES as u64,
    )?;
    Ok(())
}

#[cfg(all(feature = "redb", feature = "blob"))]
fn replay_or_unchanged(
    request: &medulla_catalog_types::connector_pack::ConnectorPackImportRequest,
    status: &medulla_catalog_types::connector_pack::ConnectorPackStatus,
) -> Result<Option<medulla_catalog_types::connector_pack::PackImportResult>, String> {
    let actual_head =
        status
            .head
            .as_ref()
            .map(|head| medulla_catalog_types::connector_pack::PackHeadRef {
                binding_revision: head.binding_revision,
                pack_digest: head.pack_digest,
            });
    if status
        .head
        .as_ref()
        .is_some_and(|head| head.pack_digest == request.index.pack_digest)
    {
        // A first import expects no head: its repeat finds the head at revision 1.
        let expected = request
            .expected_head
            .as_ref()
            .map_or(0, |head| head.binding_revision);
        if let (Some(receipt), Some(head)) = (status.last_receipt.clone(), status.head.as_ref()) {
            if expected.checked_add(1) == Some(head.binding_revision)
                && receipt.pack_digest == request.index.pack_digest
            {
                return Ok(Some(
                    medulla_catalog_types::connector_pack::PackImportResult::Imported {
                        receipt: Box::new(receipt),
                    },
                ));
            }
        }
        if actual_head == request.expected_head {
            return Ok(Some(
                medulla_catalog_types::connector_pack::PackImportResult::Unchanged {
                    pack_digest: request.index.pack_digest,
                    binding_revision: status.head.as_ref().unwrap().binding_revision,
                },
            ));
        }
    }
    if actual_head != request.expected_head {
        return Err("PACK_HEAD_CONFLICT: connector pack head changed".to_string());
    }
    Ok(None)
}

#[cfg(all(feature = "redb", feature = "blob"))]
async fn import_blob_store(
    state: &Arc<RwLock<ServerState>>,
    _request: &medulla_catalog_types::connector_pack::ConnectorPackImportRequest,
) -> Result<Arc<medulla_server_blob::blob::BlobCursors>, String> {
    state
        .read()
        .await
        .blob_cursors()
        .cloned()
        .ok_or_else(|| "ARCHIVE_MISSING: Blob substrate disabled".to_string())
}

#[cfg(all(feature = "redb", feature = "blob"))]
async fn read_import_archive(
    blob: &Arc<medulla_server_blob::blob::BlobCursors>,
    verified: &VerifiedRequestContext,
    request: &medulla_catalog_types::connector_pack::ConnectorPackImportRequest,
) -> Result<Vec<u8>, String> {
    use sha2::{Digest, Sha256};

    let carrier = CarrierAuthority::from_verified(verified)?;
    let digest = request.index.archive.blob_digest.clone();
    let owner = carrier.owner_scope().to_string();
    let expected_length = request.index.archive.length;
    let expected_sha = request.index.archive.sha256;
    let archive_blob = Arc::clone(blob);
    let archive = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        let manifest = archive_blob
            .store
            .get_manifest(&digest)?
            .filter(|manifest| manifest.owner_scope == owner)
            .ok_or_else(|| "ARCHIVE_MISSING: unknown blob digest".to_string())?;
        if manifest.len != expected_length {
            return Err("ARCHIVE_DIGEST_MISMATCH: archive length differs".to_string());
        }
        let mut hasher = Sha256::new();
        let mut archive = Vec::with_capacity(expected_length as usize);
        for chunk in manifest.chunks {
            let bytes = archive_blob
                .store
                .get_chunk(&chunk)?
                .ok_or_else(|| "ARCHIVE_MISSING: archive chunk is missing".to_string())?;
            hasher.update(&bytes);
            archive.extend_from_slice(&bytes);
        }
        let actual =
            medulla_types_contract::contract::Digest256::from_bytes(hasher.finalize().into());
        if actual != expected_sha {
            return Err("ARCHIVE_DIGEST_MISMATCH: archive SHA-256 differs".to_string());
        }
        Ok::<_, String>(archive)
    })
    .await
    .map_err(|error| format!("archive validation task failed: {error}"))??;
    Ok(archive)
}

/// A connector whose server catalog is self-served imports only under EG's
/// current binding for it and with exactly the server entry that binding
/// pinned. The attestation takes the lock of this server too ([`import_lock`]),
/// so the row read here cannot be re-pinned before this import commits.
#[cfg(all(feature = "redb", feature = "blob"))]
fn honour_self_served_pin(
    store: &medulla_persistence_records::agent_library::AgentLibraryStore,
    verified: &VerifiedRequestContext,
    request: &medulla_catalog_types::connector_pack::ConnectorPackImportRequest,
) -> Result<(), String> {
    let server_name = request.index.server.name.as_str();
    if !medulla_catalog_types::fleet_catalog::is_valid_server_name(server_name) {
        return Ok(());
    }
    let scope = verified.tenant_local_catalog_partition_digest(server_name)?;
    match store.mcp_self_served_catalog_row(verified.tenant(), server_name, scope)? {
        Some(row) => {
            medulla_catalog_types::connector_pack::check_self_served_import(&row, &request.index)
        }
        None => Ok(()),
    }
}

/// Only a holder of the pack administration role imports a pack
/// (MEDULLA-TYPED-PACKS-R074.1); any other caller is refused `ACCESS_DENIED`. An explicit
/// anonymous local-owner store has one owner, which owns the whole namespace.
#[cfg(all(feature = "redb", feature = "blob"))]
async fn require_pack_admin(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
) -> Result<(), String> {
    let state = state.read().await;
    crate::connector_pack_projection::pack_admin::require_pack_admin(
        &state.isolation,
        verified.agent_id(),
    )
}

#[cfg(feature = "redb")]
fn authorize_importer(
    store: &medulla_persistence_records::agent_library::AgentLibraryStore,
    verified: &VerifiedRequestContext,
    connector: &medulla_types_contract::contract::ResourceId,
    bootstrap: Option<&str>,
) -> Result<(), String> {
    let configured =
        medulla_persistence_catalog_ledgers::connector_pack::importer::current_importer(
            store,
            verified.tenant(),
            connector,
            bootstrap,
        )?;
    if configured.as_deref() == Some(verified.agent_id()) {
        return Ok(());
    }
    // Both callers proved the pack administration role, which may read every binding.
    let bound = match configured {
        None => "has no importer".to_string(),
        // A stored binding never names a hash, so the setting does.
        Some(importer) if importer_setting::is_hash(&importer) => importer_setting::refusal(),
        Some(importer) => format!("belongs to importer '{importer}'"),
    };
    Err(format!(
        "IMPORTER_MISMATCH: connector '{}' {bound}, and the caller is '{}'; a pack administrator \
         must bind the caller with ConnectorPack.Bind",
        connector.as_str(),
        verified.agent_id()
    ))
}

/// Doors the served tests in `medulla-h-admin-tests` use to reach crate-private items.
#[cfg(all(any(test, feature = "test-support"), feature = "redb"))]
pub mod test_access {
    /// Take the per-tenant pack lock the pack writes serialize on.
    pub async fn tenant_pack_lock(
        tenant_id: &str,
    ) -> Result<tokio::sync::OwnedRwLockWriteGuard<()>, String> {
        super::tenant_pack_lock(tenant_id).await
    }

    /// Take the locks of one import.
    #[cfg(feature = "blob")]
    pub async fn import_lock(tenant_id: &str, names: [&str; 2]) -> Result<impl Send, String> {
        super::import_lock(tenant_id, names).await
    }

    /// Whether an import holds the lock of this connector.
    #[cfg(feature = "blob")]
    pub fn connector_is_locked(tenant_id: &str, connector: &str) -> bool {
        let at = super::ConnectorLock::stripe_of(tenant_id, connector);
        super::ConnectorLock::stripe(at).try_lock().is_err()
    }

    /// How many more imports of this tenant may be checked now.
    #[cfg(feature = "blob")]
    pub fn free_places(tenant_id: &str) -> usize {
        super::import_places().free_for(tenant_id)
    }

    /// Take the place of one import with an archive of this length.
    #[cfg(feature = "blob")]
    pub async fn import_place(tenant_id: &str, archive_bytes: u64) -> Result<impl Send, String> {
        super::import_place(tenant_id, archive_bytes).await
    }

    /// How many packs were checked before the lock of their tenant.
    #[cfg(feature = "blob")]
    pub fn checked_before_lock() -> u64 {
        super::import::checked_before_lock()
    }
}
