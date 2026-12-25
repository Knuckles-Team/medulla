//! M3 cluster-admin routing and catalog/rebalance operations.
// The module is declared in every build (the dispatch arm that reaches
// `try_handle` carries no cfg): the substrate-free reads serve everywhere, the
// redb-bound machinery below stays feature-gated item by item.
#![allow(unused_imports)] // the gated imports below serve the redb-gated ops only

#[cfg(feature = "redb")]
use medulla_mutation_types::mutation_scope::DurabilityDomain;
#[cfg(feature = "redb")]
use medulla_persistence::AsRedb;
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
#[cfg(feature = "kv")]
use medulla_server_blob::kv::KvStateExt;
use std::sync::Arc;

use tokio::sync::RwLock;

#[cfg(feature = "redb")]
use medulla_persistence_shardops::backup::DanglingReferences;
use medulla_persistence_shardops::rebalance::plan_rebalance;
use medulla_persistence_shardops::rebalance::shard_loads_from_catalog;
use medulla_persistence_shardops::rebalance::shard_loads_from_graph_loads;
use medulla_persistence_shardops::refused_check::{Refusal, RefusedCheck};
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::state::ServerState;
use medulla_types_contract::contract::Nonce;

use medulla_server_ops::api::admin::saga::begin_admin_saga_with_nonce;
use medulla_server_ops::api::admin::saga::finish_admin_saga;
use {
    medulla_h_admin_content::admin::backup::cleanup_backup_stage,
    medulla_h_admin_content::admin::backup::cleanup_restore_retry_stage,
    medulla_h_admin_content::admin::backup::create_private_directory,
    medulla_h_admin_content::admin::backup::now_secs,
    medulla_h_admin_content::admin::backup::opaque_ref,
    medulla_h_admin_content::admin::backup::resolve_backup_destination,
    medulla_h_admin_content::admin::backup::resolve_backup_source,
};
use {
    medulla_h_admin_content::admin::saga::catalog_saga,
    medulla_h_admin_content::admin::saga::live_graph_loads,
    medulla_h_admin_content::admin::saga::no_catalog,
    medulla_h_admin_content::admin::saga::rebalance_opts,
    medulla_h_admin_content::admin::saga::rebalance_plan_report,
    medulla_h_admin_content::admin::saga::reshard_report,
};

/// The number of schedules with a time that passed and that nobody acted on, and the oldest of
/// these times in Unix milliseconds. The caller counts them: the schedules belong to the jobs.
pub type PassedSchedules = (u64, Option<u64>);

/// Route an M3 admin method (CONCEPT:MEDULLA-KG.backend.m3-admin-dispatch). `Ok(resp)` = handled; `Err(method)` = not an
/// admin method (unreachable — the dispatch arm only routes admin variants here).
// Exists in every build: the three substrate-free reads below are part of the
// documented caller chains (MEDULLA-CONTRACT-R054, MEDULLA-OBSERVE-R006.1 /
// R010.1) and must serve without `redb`; the durable-substrate ops stay
// `redb`-gated and refuse by name otherwise — the same refusal the runtime
// `as_redb` path returns when the process has no durable backend.
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-h-compute's router modules).
#[allow(unused_variables)] // caller/attempt_nonce serve the redb-gated ops only
#[allow(clippy::result_large_err)]
pub async fn try_handle(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    caller: Option<&str>,
    attempt_nonce: Option<Nonce>,
    passed_schedules: PassedSchedules,
    method: Method,
) -> Result<Response, Method> {
    // The served contract read needs no durable substrates (MEDULLA-CONTRACT-R054):
    // serve it before the backend gate.
    if let Method::DescribeContract { .. } = method {
        return Ok(medulla_h_admin_content::admin::describe_contract::handle(
            req_id, method,
        ));
    }
    // The runtime introspection reads process registries, never a substrate
    // (MEDULLA-OBSERVE-R006.1): serve it before the backend gate too.
    if let Method::Introspect { .. } = method {
        return Ok(medulla_h_admin_content::admin::introspect::handle(state, req_id, method).await);
    }
    // The profile samples the process or reads the same registries: no substrate either.
    if let Method::Profile { .. } = method {
        return Ok(medulla_h_admin_content::admin::profile::handle(req_id, method).await);
    }
    #[cfg(feature = "redb")]
    {
        // Keep the backend owner alive across every async helper call.
        let backend_arc = { state.read().await.persistence.clone() };
        let Some(backend) = backend_arc.as_ref().and_then(|p| p.as_redb()) else {
            return Ok(Response::err(
                req_id,
                "ENGINE_UNAVAILABLE: M3 resharding admin requires a durable redb backend (no persist dir / not a \
                 redb build)",
            ));
        };
        let original_method = method.clone();
        let call = AdminSagaCall {
            req_id,
            caller,
            backend,
            original_method: &original_method,
            attempt_nonce,
        };
        match method {
            Method::Reshard { graph, to_shard } => Ok(handle_reshard(call, graph, to_shard).await),
            Method::CatalogAssign { graph, shard, node } => Ok(catalog_saga::<
                medulla_protocol_types_result_contract::result_contract::cluster::CatalogAssign,
            >(
                req_id,
                caller,
                backend,
                &original_method,
                attempt_nonce,
                |catalog| catalog.assign(&medulla_kernel::persist::sanitize(&graph), shard, node),
            )),
            Method::CatalogReassign { graph, shard } => Ok(catalog_saga::<
                medulla_protocol_types_result_contract::result_contract::cluster::CatalogReassign,
            >(
                req_id,
                caller,
                backend,
                &original_method,
                attempt_nonce,
                |catalog| catalog.reassign(&medulla_kernel::persist::sanitize(&graph), shard),
            )),
            Method::CatalogRemove { graph } => Ok(catalog_saga::<
                medulla_protocol_types_result_contract::result_contract::cluster::CatalogRemove,
            >(
                req_id,
                caller,
                backend,
                &original_method,
                attempt_nonce,
                |catalog| catalog.remove(&medulla_kernel::persist::sanitize(&graph)),
            )),
            Method::CatalogList => Ok(handle_catalog_list(req_id, backend)),
            Method::RebalancePlan {
                tolerance,
                max_moves,
            } => handle_rebalance_plan(state, req_id, backend, tolerance, max_moves).await,
            Method::RebalanceExecute {
                tolerance,
                max_moves,
            } => handle_rebalance_execute(state, call, tolerance, max_moves).await,
            Method::Backup { destination, label } => {
                handle_backup(state, req_id, destination, label).await
            }
            Method::Restore {
                source,
                target_shards,
                allow_dangling,
            } => handle_restore(call, source, target_shards, allow_dangling).await,
            Method::ReleaseHold {
                execute,
                drop_before_ms,
            } => Ok(super::release_hold::handle(
                state,
                call,
                passed_schedules,
                execute,
                drop_before_ms,
            )
            .await),
            other => Err(other),
        }
    }
    #[cfg(not(feature = "redb"))]
    {
        // No durable backend is compiled in: the substrate-bound admin ops
        // refuse by name — the same refusal the runtime `as_redb` path above
        // returns when the process has no durable backend.
        Ok(Response::err(
            req_id,
            "ENGINE_UNAVAILABLE: M3 admin requires a durable redb backend (not a redb build)",
        ))
    }
}

#[cfg(feature = "redb")]
async fn handle_reshard(call: AdminSagaCall<'_>, graph: String, to_shard: u32) -> Response {
    let saga = match call.begin_saga(DurabilityDomain::MultiGraph) {
        Ok(saga) => saga,
        Err(response) => return *response,
    };
    let fname = medulla_kernel::persist::sanitize(&graph);
    let report = match call.backend.reshard_graph(&fname, to_shard).await {
        Ok(report) => report,
        Err(e) => return Response::err(call.req_id, format!("Reshard failed: {e}")),
    };
    match ResultPayload::of::<
        medulla_protocol_types_result_contract::result_contract::cluster::Reshard,
    >(reshard_report(&report))
    .and_then(|result| finish_admin_saga(call.backend, saga.batch, saga.created_at_ms, result))
    {
        Ok(result) => Response::ok(call.req_id, result),
        Err(error) => Response::err(call.req_id, error),
    }
}

#[cfg(feature = "redb")]
fn handle_catalog_list(
    req_id: u64,
    backend: &medulla_persistence::redb_backend::RedbBackend,
) -> Response {
    let Some(cat) = backend.catalog() else {
        return no_catalog(req_id);
    };
    let placements = cat
        .entries()
        .into_iter()
        .map(|(graph, assignment)| {
            medulla_protocol_types_result_contract::result_contract::cluster::CatalogPlacement {
                graph,
                shard: assignment.shard,
                node: assignment.node,
            }
        })
        .collect();
    Response::ok(
        req_id,
        ResultPayload::of::<
            medulla_protocol_types_result_contract::result_contract::cluster::CatalogList,
        >(
            medulla_protocol_types_result_contract::result_contract::cluster::CatalogListing {
                placements,
            },
        ),
    )
}

#[cfg(feature = "redb")]
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-h-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_rebalance_plan(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    backend: &medulla_persistence::redb_backend::RedbBackend,
    tolerance: Option<f64>,
    max_moves: Option<usize>,
) -> Result<Response, Method> {
    let (loads, k) = live_graph_loads(state).await;
    let shards = match backend.catalog() {
        Some(cat) => shard_loads_from_catalog(&cat, &loads, k),
        None => {
            // No catalog ⇒ pure MEDULLA-026 routing for the placement view.
            let routed: Vec<(String, u32, u64)> = loads
                .iter()
                .map(|(g, l)| {
                    (
                        g.clone(),
                        medulla_persistence_shardops::shard_layout::shard_index(g, k) as u32,
                        *l,
                    )
                })
                .collect();
            shard_loads_from_graph_loads(&routed, k)
        }
    };
    let plan = plan_rebalance(&shards, rebalance_opts(tolerance, max_moves));
    Ok(Response::ok(
        req_id,
        ResultPayload::of::<
            medulla_protocol_types_result_contract::result_contract::cluster::RebalancePlan,
        >(rebalance_plan_report(&plan, &shards)),
    ))
}

/// The request identity every saga-backed admin operation carries: who asked,
/// for which method, against which durable backend, under which retry nonce.
#[cfg(feature = "redb")]
#[derive(Clone, Copy)]
pub(super) struct AdminSagaCall<'a> {
    pub(super) req_id: u64,
    caller: Option<&'a str>,
    pub(super) backend: &'a medulla_persistence::redb_backend::RedbBackend,
    original_method: &'a Method,
    attempt_nonce: Option<Nonce>,
}

#[cfg(feature = "redb")]
impl AdminSagaCall<'_> {
    /// Begin this call's admin saga in `domain`. `Err` is already the finished
    /// response: the begin failure, or the durable answer of an earlier attempt
    /// that this one replays.
    pub(super) fn begin_saga(
        &self,
        domain: DurabilityDomain,
    ) -> Result<medulla_server_ops::api::admin::saga::AdminSaga, Box<Response>> {
        let mut saga = begin_admin_saga_with_nonce(
            self.backend,
            self.req_id,
            self.caller,
            self.original_method,
            domain,
            self.attempt_nonce,
        )
        .map_err(|error| Box::new(Response::err(self.req_id, error)))?;
        match saga.replayed.take() {
            Some(result) => Err(Box::new(Response::ok(self.req_id, result))),
            None => Ok(saga),
        }
    }
}

#[cfg(feature = "redb")]
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-h-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_rebalance_execute(
    state: &Arc<RwLock<ServerState>>,
    call: AdminSagaCall<'_>,
    tolerance: Option<f64>,
    max_moves: Option<usize>,
) -> Result<Response, Method> {
    let AdminSagaCall {
        req_id, backend, ..
    } = call;
    let saga = match call.begin_saga(DurabilityDomain::MultiGraph) {
        Ok(saga) => saga,
        Err(response) => return Ok(*response),
    };
    let Some(cat) = backend.catalog() else {
        return Ok(no_catalog(req_id));
    };
    let (loads, k) = live_graph_loads(state).await;
    let shards = shard_loads_from_catalog(&cat, &loads, k);
    let plan = plan_rebalance(&shards, rebalance_opts(tolerance, max_moves));
    match backend.rebalance_execute(&plan).await {
        Ok(reports) => {
            let executed = reports.iter().map(reshard_report).collect();
            match ResultPayload::of::<
                medulla_protocol_types_result_contract::result_contract::cluster::RebalanceExecute,
            >(
                medulla_protocol_types_result_contract::result_contract::cluster::RebalanceExecution { executed },
            )
            .and_then(|result| finish_admin_saga(backend, saga.batch, saga.created_at_ms, result))
            {
                Ok(result) => Ok(Response::ok(req_id, result)),
                Err(error) => Ok(Response::err(req_id, error)),
            }
        }
        Err(e) => Ok(Response::err(
            req_id,
            format!("RebalanceExecute failed: {e}"),
        )),
    }
}

#[cfg(feature = "redb")]
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-h-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_backup(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    destination: String,
    label: Option<String>,
) -> Result<Response, Method> {
    // ONLINE, no quiesce: per-shard begin_read() MVCC snapshot streamed verbatim.
    // The engine version + wall-clock timestamp are supplied HERE (application
    // code) — the library `backup` fn never reads the clock.
    if label
        .as_ref()
        .is_some_and(|value| value.len() > 256 || value.chars().any(char::is_control))
    {
        return Ok(Response::err(
            req_id,
            "INVALID_ARGUMENT: backup label is invalid",
        ));
    }
    let (destination, stage) = match resolve_backup_destination(&destination, req_id) {
        Ok(value) => value,
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let others = RefusedCheck::OtherStores.refusal();
    let ts = now_secs();
    // Durable stores this backend does NOT own but a restore is incomplete
    // without. redb's exclusive per-file lock means the backup path cannot open
    // them itself, so the live handles are handed in from here. `rbac.redb` is
    // the one that made a restore dangerous: without it a rebuilt engine comes
    // up with NO roles, grants or registered identities.
    #[cfg(feature = "security")]
    let rbac_store = {
        let guard = state.read().await;
        guard
            .isolation
            .policy_store()
            .map(medulla_persistence_shardops::durable_stores::RbacBundledStore)
    };
    #[cfg(feature = "kv")]
    let kv_store = { state.read().await.kv_store().cloned() };
    #[cfg(feature = "redb")]
    let agent_library = {
        let mut guard = state.write().await;
        match guard.ensure_agent_library() {
            Ok(store) => Some(store),
            Err(error) => return Ok(refuse_backup(req_id, &stage, others(error))),
        }
    };
    #[cfg(feature = "redb")]
    let branch_registry = {
        let guard = state.read().await;
        match medulla_persistence_auxiliary_stores::branch_registry_store::shared_branch_registry(
            &guard,
        ) {
            Ok(registry) => Some(registry),
            Err(error) => return Ok(refuse_backup(req_id, &stage, others(error))),
        }
    };
    // The SQL tables and grants of every tenant, each in files of its own.
    #[cfg(feature = "query")]
    let sql_catalogs = {
        let persist_dir = state.read().await.persist_dir.clone();
        match persist_dir.map(|dir| {
            medulla_server_auth::sql_tables::bundled_catalogs(std::path::Path::new(&dir))
        }) {
            Some(Err(error)) => return Ok(refuse_backup(req_id, &stage, others(error))),
            Some(Ok(catalogs)) => catalogs,
            None => Vec::new(),
        }
    };
    #[cfg(feature = "blob")]
    let files_outside = {
        use medulla_server_blob::blob::BlobStateExt as _;
        let guard = state.read().await;
        guard
            .blob_cursors()
            .and_then(|cursors| cursors.store.outside_place())
    };
    #[cfg(not(feature = "blob"))]
    let files_outside: Option<String> = None;
    let Some(persistence) = state.read().await.persistence.clone() else {
        return Ok(Response::err(
            req_id,
            "ENGINE_UNAVAILABLE: no durable store",
        ));
    };
    // The copy takes as long as the disk needs, so it runs outside the threads that answer
    // requests. It publishes the bundle itself: a caller that goes away leaves a whole bundle.
    let staged = stage.clone();
    let copied = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        let backend = persistence
            .as_redb()
            .ok_or_else(|| others("the engine has no durable store".to_string()))?;
        let mut extra_stores: Vec<&dyn medulla_server_api::api::persistence::BundledStoreSource> =
            Vec::new();
        #[cfg(feature = "security")]
        if let Some(rbac_store) = rbac_store.as_ref() {
            extra_stores.push(rbac_store);
        }
        #[cfg(feature = "kv")]
        if let Some(kv_store) = kv_store.as_deref() {
            extra_stores.push(kv_store);
        }
        #[cfg(feature = "redb")]
        if let Some(agent_library) = agent_library.as_deref() {
            extra_stores.push(agent_library);
        }
        #[cfg(feature = "redb")]
        if let Some(branch_registry) = branch_registry.as_deref() {
            extra_stores.push(branch_registry);
        }
        #[cfg(feature = "query")]
        for catalog in &sql_catalogs {
            extra_stores.push(catalog);
        }
        let report = backend.backup_checked(
            &staged,
            medulla_version::VERSION,
            ts,
            label.as_deref().unwrap_or(""),
            &extra_stores,
            files_outside.as_deref(),
        )?;
        std::fs::rename(&staged, &destination)
            .map_err(|error| RefusedCheck::BundleFolder.refusal()(error.to_string()))?;
        Ok(report)
    })
    .await;
    match copied {
        Ok(Ok(report)) => Ok(Response::ok(
            req_id,
            ResultPayload::of::<medulla_protocol_types::result_contract::storage::Backup>(
                backup_receipt(report),
            ),
        )),
        Ok(Err(refusal)) => Ok(refuse_backup(req_id, &stage, refusal)),
        Err(error) => {
            let refusal = RefusedCheck::OtherStores.refusal()(error.to_string());
            Ok(refuse_backup(req_id, &stage, refusal))
        }
    }
}

/// The answer of a backup.
#[cfg(feature = "redb")]
fn backup_receipt(
    report: medulla_persistence_shardops::backup::BackupReport,
) -> medulla_protocol_types_result_contract::storage_wire::BackupReceipt {
    medulla_protocol_types_result_contract::storage_wire::BackupReceipt {
        shards: report.shards,
        graph_scopes: report.graph_scopes(),
        notices: report.notices(),
        dangling_references: report.references.dangling,
        excluded_stores: medulla_persistence_shardops::backup::left_out(&report.stores),
        stores: report.stores,
        shard_counts: report.shard_counts,
        xshard_prepares: report.xshard_prepares,
        xshard_decisions: report.xshard_decisions,
        bundled_stores: report.bundled_stores,
        admin_batches: report.admin_mutations.batches,
        prepared_parents: report.admin_mutations.prepared,
        encrypted_recovery_plans: report.admin_mutations.encrypted_private_payloads,
    }
}

/// Answer the check of a backup or restore that failed, and remove what it wrote. The log of the
/// server has the detail under the same reference (MEDULLA-DURABLE-KERNEL-R862.11).
#[cfg(feature = "redb")]
fn refuse_backup(req_id: u64, stage: &std::path::Path, refusal: Refusal) -> Response {
    cleanup_backup_stage(stage);
    let error_ref = opaque_ref(&refusal.detail);
    tracing::warn!(
        check = ?refusal.check,
        %error_ref,
        "backup or restore refused: {}",
        refusal.detail
    );
    Response::err(
        req_id,
        format!("{}; error_ref={error_ref}", refusal.public_text()),
    )
}

#[cfg(feature = "redb")]
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-h-compute's router modules).
#[allow(clippy::result_large_err)]
async fn handle_restore(
    call: AdminSagaCall<'_>,
    source: String,
    target_shards: usize,
    allow_dangling: bool,
) -> Result<Response, Method> {
    let AdminSagaCall {
        req_id, backend, ..
    } = call;
    if !(1..=64).contains(&target_shards) {
        return Ok(Response::err(
            req_id,
            "INVALID_ARGUMENT: restore target shard count is outside bounds",
        ));
    }
    let saga = match call.begin_saga(DurabilityDomain::ControlPlane) {
        Ok(saga) => saga,
        Err(response) => return Ok(*response),
    };
    let source = match resolve_backup_source(&source) {
        Ok(value) => value,
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    // The running engine holds an exclusive lock on its live persist dir, so an
    // in-place restore is offline-only (use the `restore` CLI). Over the wire we
    // STAGE the rebuilt copy in a sibling dir for the operator to swap in.
    let Some(persist_dir) = backend.persist_dir() else {
        return Ok(Response::err(
            req_id,
            "ENGINE_UNAVAILABLE: cannot resolve the engine persist dir for a staged restore",
        ));
    };
    let stage_token = opaque_ref(&saga.batch.batch_id);
    let suffix = stage_token.trim_start_matches("sha256:");
    let stage = persist_dir.with_file_name(format!(
        "{}.restored-{}",
        persist_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "eg".to_string()),
        suffix
    ));
    // A crash after rebuilding the stage but before committing the
    // portable receipt leaves the parent Prepared. Its deterministic
    // retry must rebuild from a clean target rather than becoming
    // permanently wedged on existing files. Never follow a substituted
    // symlink outside the engine-owned sibling location.
    let retry_stage = stage.clone();
    match medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        cleanup_restore_retry_stage(&retry_stage)
    })
    .await
    {
        Ok(Ok(())) => {}
        Ok(Err(error)) => return Ok(Response::err(req_id, error)),
        Err(error) => {
            return Ok(Response::err(
                req_id,
                format!(
                    "INTERNAL: Restore retry inspection failed; error_ref={}",
                    opaque_ref(&error.to_string())
                ),
            ));
        }
    }
    if let Err(error) = create_private_directory(&stage) {
        return Ok(Response::err(req_id, error));
    }
    let dangling = match allow_dangling {
        true => DanglingReferences::Count,
        false => DanglingReferences::Refuse,
    };
    let target = stage.clone();
    let restored = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        medulla_persistence_shardops::backup::restore_bundle_checked(
            &source,
            &target,
            target_shards,
            dangling,
        )
    })
    .await
    .unwrap_or_else(|error| Err(RefusedCheck::GraphStores.refusal()(error.to_string())));
    match restored {
        Ok(r) => {
            // The receipt is portable and contains no local username or
            // filesystem reference. The deterministic stage token is
            // sufficient for an operator-side swap workflow.
            let receipt = medulla_protocol_types_result_contract::storage_wire::RestoreReceipt {
                stage_ref: stage_token,
                restored_shards: r.restored_shards,
                graphs: r.migration.graphs,
                nodes: r.migration.nodes,
                edges: r.migration.edges,
                ledger: r.migration.ledger,
                semantic: r.migration.semantic,
                audit: r.migration.audit,
                auxiliary: r.migration.auxiliary,
                global: r.migration.global,
                xshard_prepares: r.manifest.xshard_prepares,
                xshard_decisions: r.manifest.xshard_decisions,
                admin_batches: r.admin_mutations.batches,
                prepared_parents: r.admin_mutations.prepared,
                encrypted_recovery_plans: r.admin_mutations.encrypted_private_payloads,
                notices: r.notices(),
                dangling_references: r.references.dangling,
                stores: r.manifest.stores,
            };
            let committed = ResultPayload::of::<
                medulla_protocol_types::result_contract::storage::Restore,
            >(receipt)
            .and_then(|durable| {
                finish_admin_saga(backend, saga.batch, saga.created_at_ms, durable)
            });
            match committed {
                // Return the same portable receipt on first execution and
                // replay. The local staging path is intentionally neither
                // persisted nor exposed through the protocol.
                Ok(result) => Ok(Response::ok(req_id, result)),
                Err(error) => Ok(Response::err(req_id, error)),
            }
        }
        Err(refusal) => Ok(refuse_backup(req_id, &stage, refusal)),
    }
}
