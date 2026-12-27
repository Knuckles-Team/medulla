//! Graph lifecycle and identity helpers for router dispatch.

use super::*;
#[cfg(feature = "redb")]
use medulla_persistence_auxiliary_stores::cold_offload::ColdTrackerStateExt;
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;
use medulla_server_graph_request_boundary::dispatch::shared::validate_get_identity_graph;

/// A `CreateGraph` that finds the graph already resident is either a retry of a
/// durably-committed create (idempotent success) or a genuine collision.
async fn reconcile_existing_graph_create(
    backend: &Arc<dyn PersistenceBackend>,
    attempt: medulla_server_mutation::mutation::LifecycleAttempt<'_>,
    graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
    created_result: ResultPayload,
    unreadable: bool,
) -> Response {
    let req_id = attempt.request_id;
    let graph_name = attempt.graph;
    match medulla_server_mutation::mutation_batch::lifecycle_was_committed(
        backend,
        attempt,
        Method::CreateGraph {
            graph_name: graph_name.to_string(),
            graph_type,
        },
    )
    .await
    {
        Ok(true) => Response::ok(req_id, created_result),
        Ok(false) if unreadable => {
            Response::err(req_id, medulla_core::registry::unreadable_graph(graph_name))
        }
        Ok(false) => Response::err(
            req_id,
            format!("INVALID_ARGUMENT: Graph '{graph_name}' already exists"),
        ),
        Err(e) => Response::err(
            req_id,
            medulla_protocol_types_result_contract::error_registry::classify_refusal(
                "INTERNAL",
                "durable graph-create reconciliation failed: ",
                &e,
            ),
        ),
    }
}

/// The authoritative version the durable lifecycle commit published. Anything
/// other than a positive version means the registry must not publish this
/// incarnation.
async fn read_committed_graph_version(
    backend: &Arc<dyn PersistenceBackend>,
    graph_fname: &str,
    req_id: u64,
) -> Result<u64, Box<Response>> {
    match backend.read_mutation_graph_version(graph_fname).await {
        Ok(Some(version)) if version > 0 => Ok(version),
        Ok(Some(_)) => Err(Box::new(Response::err(
            req_id,
            "INTERNAL: durable graph registration published an invalid zero version",
        ))),
        Ok(None) => Err(Box::new(Response::err(
            req_id,
            "INTERNAL: durable graph registration published no authoritative version",
        ))),
        Err(error) => Err(Box::new(Response::err(
            req_id,
            format!("INTERNAL: durable graph version read failed: {error}"),
        ))),
    }
}

/// Whether the store holds no node of a graph that was just created and that nobody can write
/// yet. Its memory image is then complete from the start, so a node it lacks is absent without a
/// look at the store (MEDULLA-DURABLE-KERNEL-R086.16). A store that does not answer proves
/// nothing, and every miss goes on to it.
async fn store_holds_no_row(backend: &Arc<dyn PersistenceBackend>, graph_fname: &str) -> bool {
    let (backend, fname) = (Arc::clone(backend), graph_fname.to_string());
    medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        backend.read_graph_material_page_blocking(&fname, None, 1)
    })
    .await
    .is_ok_and(|page| matches!(page, Ok(Some(page)) if page.nodes.is_empty()))
}

/// The caller identity a graph lifecycle request commits under.
pub struct GraphLifecycleRequest {
    req_id: u64,
    req_agent_id: Option<String>,
    attempt_nonce: Option<medulla_types_contract::contract::Nonce>,
    idempotency_key: String,
    /// Verified carrier tenant scope (EH-375): part of the durable lifecycle batch id,
    /// so two tenants sharing an agent id + idempotency key never replay each other.
    tenant_scope: String,
    /// The verified caller, whom a kept name of a new graph has to fit.
    context: VerifiedRequestContext,
    /// The name of the new graph is admitted already ([`Self::with_admitted_name`]).
    admitted_name: bool,
    /// The verified scopes of the caller: they tell which markings it holds.
    scopes: Vec<String>,
    /// The verified principal, recorded as the graph's creator (MEDULLA-IDENTITY-R700.7).
    principal: String,
    /// The knowledge-bundle import this creation belongs to (MEDULLA-DURABLE-KERNEL-R877.3): the
    /// new graph's registry row and entry carry the id until the import marks it ready.
    importing: Option<String>,
    /// Whether the request belongs to a run of an agent that acts for the principal.
    in_agent_run: bool,
    reader: medulla_graph_core::rls::Reader,
    /// The owning tenant an engine-internal create names for the new graph's
    /// durable `graph_meta` row (MEDULLA-IDENTITY-R765.1), set by
    /// [`Self::with_graph_owner_tenant`]. `None` leaves the row's owner to the
    /// `GraphType::Tenant` rule of the lifecycle row writer.
    graph_owner_tenant: Option<String>,
}

impl GraphLifecycleRequest {
    /// The lifecycle identity of a verified request: the tenant scope comes only from
    /// the verified carrier, never a request field.
    pub fn verified(
        req_id: u64,
        req_agent_id: Option<String>,
        verified: &VerifiedRequestContext,
        idempotency_key: String,
    ) -> Result<Self, String> {
        let carrier =
            medulla_server_api_knob_config::carrier::CarrierAuthority::from_verified(verified)?;
        Ok(Self {
            req_id,
            req_agent_id,
            attempt_nonce: verified.attempt_nonce(),
            idempotency_key,
            tenant_scope: carrier.tenant_scope().to_string(),
            context: verified.clone(),
            admitted_name: false,
            scopes: carrier.scopes().to_vec(),
            in_agent_run: carrier.acting_run().is_some(),
            reader: carrier.reader().clone(),
            principal: verified.principal().to_string(),
            importing: None,
            graph_owner_tenant: None,
        })
    }
}

impl GraphLifecycleRequest {
    /// The same identity for a step the engine takes inside another request:
    /// the caller's attempt nonce belongs to that request's own write, so the
    /// step records none and replays under its own idempotency key.
    pub fn without_attempt_nonce(mut self) -> Self {
        self.attempt_nonce = None;
        self
    }
}

impl GraphLifecycleRequest {
    /// Name the owning tenant an engine-internal create of a tenant's storage
    /// graph records on the new graph's durable `graph_meta` row
    /// (MEDULLA-IDENTITY-R765.1). Only internal creates set this; a public
    /// create leaves the row's owner to the `GraphType::Tenant` rule of the
    /// lifecycle row writer.
    pub fn with_graph_owner_tenant(mut self, tenant: &str) -> Self {
        self.graph_owner_tenant = Some(tenant.to_string());
        self
    }
}

impl GraphLifecycleRequest {
    /// The engine built the name of the new graph from an existing one, as it does for the
    /// writes of a branch, or judged it before it replicated the request.
    pub fn with_admitted_name(mut self) -> Self {
        self.admitted_name = true;
        self
    }
}

impl GraphLifecycleRequest {
    /// Create the graph in the `importing` state of the import that `marker` names: hidden from every read
    /// by `check_graph_access` from the moment it is published, until its marker is cleared.
    pub fn importing(mut self, marker: &str) -> Self {
        self.importing = Some(marker.to_string());
        self
    }
}

impl GraphLifecycleRequest {
    /// Commit under its own attempt nonce. An engine-internal lifecycle step
    /// (for example a projection worker creating its reserved graph) is a
    /// separate durable operation from the caller's write that follows it; it
    /// must not consume the caller's nonce, or that write is refused as a
    /// replay (`REPLAY_NONCE_CONSUMED`).
    pub fn with_own_attempt_nonce(mut self) -> Self {
        self.attempt_nonce = Some(medulla_types_contract::contract::Nonce::minted());
        self
    }
}
pub async fn create_graph(
    state: &Arc<RwLock<ServerState>>,
    request: GraphLifecycleRequest,
    graph_name: String,
    graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
) -> Response {
    let req_id = request.req_id;
    // Refuse a reserved RBAC-resource name (e.g. `foreign-source:`) BEFORE the durable
    // lifecycle commit; the registry re-checks at its own chokepoint.
    if let Err(reserved) = medulla_core::registry::validate_graph_name(&graph_name) {
        return Response::err(req_id, reserved);
    }
    if !request.admitted_name {
        let admitted = medulla_server_auth::access::admit_new_graph(
            &*timed_read(state).await,
            &request.context,
            &graph_name,
            graph_type,
        );
        if let Err(reserved) = admitted {
            return Response::err(req_id, reserved);
        }
    }
    match ResultPayload::of::<
        medulla_protocol_types_result_contract::result_contract::cluster::CreateGraph,
    >(
        medulla_protocol_types_result_contract::result_contract::cluster::GraphCreated {
            created: graph_name.clone(),
        },
    ) {
        Ok(created_result) => {
            create_declared_graph(state, request, graph_name, graph_type, created_result).await
        }
        Err(error) => Response::err(req_id, error),
    }
}

/// `CreateGraph` once its declared result is encoded: the durable registration,
/// then the resident incarnation.
async fn create_declared_graph(
    state: &Arc<RwLock<ServerState>>,
    request: GraphLifecycleRequest,
    graph_name: String,
    graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
    created_result: ResultPayload,
) -> Response {
    let GraphLifecycleRequest {
        req_id,
        req_agent_id,
        attempt_nonce,
        idempotency_key,
        tenant_scope,
        context: _,
        admitted_name: _,
        scopes: _,
        in_agent_run: _,
        reader: _,
        principal,
        importing,
        graph_owner_tenant,
    } = request;
    // MEDULLA-IDENTITY-R765.1: a tenant graph records the caller's verified
    // tenant as its owning tenant in the registry entry, written here at the
    // incarnation commit. A create that holds no verified tenant refuses
    // before anything commits: an owner is never derived from a graph name, a
    // write signal or a grant. Any other graph keeps the creator as its owner,
    // which is what peer-deny / manager-access checks resolve against.
    let owner =
        if graph_type == medulla_protocol_types_result_contract::support_04::GraphType::Tenant {
            if tenant_scope.trim().is_empty() {
                return Response::err(
                req_id,
                "ACCESS_DENIED: a tenant graph is created by a caller holding a verified tenant",
            );
            }
            Some(tenant_scope.to_string())
        } else {
            req_agent_id.clone()
        };
    // Lifecycle shares the same per-graph serialization lane as ordinary
    // MutationBatch/txn writes.  The durable identity must land before the
    // registry publishes this incarnation.
    let _mutation_guard =
        medulla_server_api_knob_config::routed_write_coalescer::lock_graph(&graph_name).await;
    let (backend, already_exists, unreadable) = {
        let s = timed_read(state).await;
        (
            s.persistence.clone(),
            s.registry.exists(&graph_name),
            s.registry.unreadable(&graph_name).is_some(),
        )
    };
    let Some(backend) = backend else {
        return Response::err(
            req_id,
            "ENGINE_UNAVAILABLE: graph creation requires durable persistence",
        );
    };
    if already_exists {
        return reconcile_existing_graph_create(
            &backend,
            medulla_server_mutation::mutation::LifecycleAttempt {
                action: "create",
                tenant_scope: &tenant_scope,
                graph: &graph_name,
                request_id: req_id,
                attempt_nonce,
                principal: req_agent_id.as_deref(),
                idempotency_key: &idempotency_key,
            },
            graph_type,
            created_result,
            unreadable,
        )
        .await;
    }
    let mut lifecycle = medulla_server_mutation::mutation_batch::LifecycleCommitRequest::new(
        &backend,
        "create",
        medulla_server_mutation::mutation_batch::CommitOrigin {
            request_id: req_id,
            principal: req_agent_id.as_deref(),
        },
        &idempotency_key,
        &graph_name,
        Method::CreateGraph {
            graph_name: graph_name.clone(),
            graph_type,
        },
        &created_result,
    );
    lifecycle = lifecycle.with_attempt_nonce(attempt_nonce);
    lifecycle = lifecycle.with_tenant_scope(&tenant_scope);
    // MEDULLA-IDENTITY-R765.1: an engine-internal create of a tenant's storage
    // graph names its owning tenant, so the durable `graph_meta` row records
    // the owner at creation.
    if let Some(owner) = graph_owner_tenant.as_deref() {
        lifecycle = lifecycle.with_graph_owner_tenant(owner);
    }
    let committed = medulla_server_mutation::mutation_batch::commit_lifecycle(lifecycle)
        .await
        .and_then(|committed| committed.record.batch.created_incarnation());
    let incarnation_id = match committed {
        Ok(incarnation_id) => incarnation_id,
        Err(e) => {
            return Response::err(
                req_id,
                medulla_protocol_types_result_contract::error_registry::classify_refusal(
                    "INTERNAL",
                    "durable graph registration failed: ",
                    &e,
                ),
            );
        }
    };
    let graph_fname = medulla_kernel::persist::sanitize(&graph_name);
    // The creator is recorded before the committed version is read: the record is a durable
    // commit in the graph's scope, and the registry must publish the version that includes it.
    #[cfg(feature = "redb")]
    {
        use medulla_persistence::AsRedb;
        if let Some(redb) = backend.as_redb() {
            if let Err(error) = redb.record_graph_creator(&graph_fname, &principal).await {
                return Response::err(
                    req_id,
                    medulla_protocol_types_result_contract::error_registry::classify_refusal(
                        "INTERNAL",
                        "durable graph creator record failed: ",
                        &error,
                    ),
                );
            }
        }
    }
    // The import marker lands on the graph's durable registry row before the registry publishes
    // the graph, so no reader and no restart ever sees it unmarked.
    #[cfg(feature = "redb")]
    if let Some(marker) = importing.as_deref() {
        use medulla_persistence::AsRedb;
        if let Some(redb) = backend.as_redb() {
            if let Err(error) = redb.set_graph_importing(&graph_fname, Some(marker)).await {
                return Response::err(
                    req_id,
                    medulla_protocol_types_result_contract::error_registry::classify_refusal(
                        "INTERNAL",
                        "durable graph import marker failed: ",
                        &error,
                    ),
                );
            }
        }
    }
    #[cfg(not(feature = "redb"))]
    let _ = (&principal, &importing);
    let committed_version = match read_committed_graph_version(&backend, &graph_fname, req_id).await
    {
        Ok(version) => version,
        Err(response) => return *response,
    };
    let holds_no_row = store_holds_no_row(&backend, &graph_fname).await;

    let mut s = timed_write(state).await;
    // Bounded hot-context cache admission (CONCEPT:MEDULLA-KG.sharding.lazy-graph-catalog, DIST-P2-3): a
    // new graph is about to be resident, so make room for it FIRST — evict
    // the coldest resident graph if the finite cap is already reached.
    #[cfg(feature = "redb")]
    {
        let cap = medulla_persistence_auxiliary_stores::cold_offload::max_resident_graphs();
        let tracker = s.ensure_cold_tracker();
        medulla_persistence_auxiliary_stores::cold_offload::admit_capacity(
            &mut s,
            &tracker,
            &graph_name,
            cap,
        );
        // `s`: &mut ServerState via RwLockWriteGuard's DerefMut
    }
    // The recorded owner: the verified tenant for a tenant graph
    // (MEDULLA-IDENTITY-R765.1), the creator otherwise. Peer-deny /
    // manager-access checks resolve non-tenant graphs against it.
    match s.registry.create_graph_with_incarnation(
        &graph_name,
        graph_type,
        owner,
        incarnation_id,
        committed_version,
    ) {
        Ok(()) => {
            s.registry.set_importing(&graph_name, importing);
            if holds_no_row {
                if let Some(entry) = s.registry.get_in_any_phase(&graph_name) {
                    entry.core.mark_bloom_complete();
                }
            }
            medulla_kernel::metrics::process().set_graph_size(&graph_name, 0, 0);
            // MEDULLA-IDENTITY-R765.4: graph creation provisions no grant.
            // The registry entry records the owning tenant (the owner decision
            // above, MEDULLA-IDENTITY-R765.1) and the access chokepoint
            // decides the tenant graph by the caller's role in it
            // (MEDULLA-IDENTITY-R765.3); per-graph grants exist only for the
            // tenant-tree shared links and the explicit elevations, and the
            // commons Read exception is issued with the tenant membership
            // role (MEDULLA-IDENTITY-R006).
            Response::ok(req_id, created_result)
        }
        Err(e) => Response::err(req_id, e),
    }
}

/// A `DeleteGraph` that finds nothing in the catalog is either a retry of a
/// durably-committed delete (idempotent success) or a genuine miss.
async fn reconcile_missing_graph_delete(
    state: &Arc<RwLock<ServerState>>,
    backend: &Arc<dyn PersistenceBackend>,
    attempt: medulla_server_mutation::mutation::LifecycleAttempt<'_>,
    deleted_result: ResultPayload,
) -> Response {
    let req_id = attempt.request_id;
    let graph_name = attempt.graph;
    let principal = attempt.principal;
    match medulla_server_mutation::mutation_batch::lifecycle_was_committed(
        backend,
        attempt,
        Method::DeleteGraph {
            graph_name: graph_name.to_string(),
        },
    )
    .await
    {
        // A delete that committed and could not finish removing the rights of its
        // name is finished here.
        Ok(true) => {
            forget_graph_files(state, graph_name).await;
            let mut s = timed_write(state).await;
            match end_graph_access(&mut s, principal, graph_name) {
                Ok(_) => Response::ok(req_id, deleted_result),
                Err(e) => Response::err(req_id, rights_left_refusal(&e)),
            }
        }
        Ok(false) => Response::err(
            req_id,
            format!("INVALID_ARGUMENT: Graph '{graph_name}' not found"),
        ),
        Err(e) => Response::err(
            req_id,
            medulla_protocol_types_result_contract::error_registry::classify_refusal(
                "INTERNAL",
                "durable graph-delete reconciliation failed: ",
                &e,
            ),
        ),
    }
}

pub async fn delete_graph(
    state: &Arc<RwLock<ServerState>>,
    request: GraphLifecycleRequest,
    state_machine_authorized: bool,
    graph_name: &str,
) -> Response {
    let req_id = request.req_id;
    match ResultPayload::of::<
        medulla_protocol_types_result_contract::result_contract::cluster::DeleteGraph,
    >(
        medulla_protocol_types_result_contract::result_contract::cluster::GraphDeleted {
            deleted: graph_name.to_string(),
        },
    ) {
        Ok(deleted_result) => {
            delete_declared_graph(
                state,
                request,
                state_machine_authorized,
                graph_name,
                deleted_result,
            )
            .await
        }
        Err(error) => Response::err(req_id, error),
    }
}

/// MEDULLA-IDENTITY-R778: remove every right that names `graph_name`. Returns how many
/// records changed.
#[cfg(feature = "security")]
fn end_graph_access(
    s: &mut ServerState,
    actor: Option<&str>,
    graph_name: &str,
) -> Result<usize, String> {
    let ended = s
        .isolation
        .try_end_graph_access(graph_name, deletion_actor(actor));
    s.publish_identity_view();
    ended
}

#[cfg(not(feature = "security"))]
fn end_graph_access(
    _s: &mut ServerState,
    _actor: Option<&str>,
    _graph_name: &str,
) -> Result<usize, String> {
    Ok(0)
}

#[cfg(feature = "security")]
fn deletion_actor(actor: Option<&str>) -> medulla_isolation::isolation::AuditActor<'_> {
    medulla_isolation::isolation::AuditActor {
        principal: actor.unwrap_or("engine"),
        now_ms: medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
        tenant: None,
    }
}

/// The refusal of a delete whose graph is gone while rights of its name are left.
fn rights_left_refusal(error: &str) -> String {
    medulla_protocol_types_result_contract::error_registry::classify_refusal(
        "INTERNAL",
        "the graph is deleted, rights of its name are left; delete again: ",
        error,
    )
}

/// The last access gate and the removal of the graph's rights, under one write lock and
/// before the purge: a crash between the two stores leaves no right of a deleted graph.
/// The gate is asked first because the removal takes away what the caller may hold the
/// graph by.
async fn end_access_before_purge(
    state: &Arc<RwLock<ServerState>>,
    req_agent_id: Option<&str>,
    graph_name: &str,
    state_machine_authorized: bool,
) -> Result<usize, String> {
    let mut s = timed_write(state).await;
    if !state_machine_authorized {
        if let Some(entry) = s.registry.catalog_record(graph_name) {
            check_graph_access(
                &s.isolation,
                req_agent_id,
                graph_name,
                entry.graph_type,
                entry.owner.as_deref(),
                entry.importing.as_deref(),
                AccessLevel::Write,
            )?;
        }
    }
    // The rights the caller deletes by end here, before the purge commits.
    medulla_server_api::request_scope::settle_rights()?;
    end_graph_access(&mut s, req_agent_id, graph_name).map_err(|e| {
        medulla_protocol_types_result_contract::error_registry::classify_refusal(
            "INTERNAL",
            "the graph is not deleted, its rights could not be removed: ",
            &e,
        )
    })
}

/// The answer to a purge that failed after `ended` rights were removed.
async fn purge_refusal(
    state: &Arc<RwLock<ServerState>>,
    req_agent_id: Option<&str>,
    graph_name: &str,
    ended: usize,
    error: &str,
) -> String {
    let mut context = "durable graph purge failed: ";
    if ended > 0 {
        context = "durable graph purge failed; the graph still exists, its grants are removed; \
                   delete again or grant again: ";
        audit_failed_delete(state, req_agent_id, graph_name).await;
    }
    medulla_protocol_types_result_contract::error_registry::classify_refusal(
        "INTERNAL", context, error,
    )
}

#[cfg(feature = "security")]
async fn audit_failed_delete(
    state: &Arc<RwLock<ServerState>>,
    req_agent_id: Option<&str>,
    graph_name: &str,
) {
    let mut s = timed_write(state).await;
    if let Err(audit) = s
        .isolation
        .try_audit_delete_failed_after_access_end(graph_name, deletion_actor(req_agent_id))
    {
        tracing::error!(graph = graph_name, "failed delete not audited: {audit}");
    }
}

#[cfg(not(feature = "security"))]
async fn audit_failed_delete(
    _state: &Arc<RwLock<ServerState>>,
    _req_agent_id: Option<&str>,
    _graph_name: &str,
) {
}

/// The verified caller of a `DeleteGraph`.
#[derive(Clone, Copy)]
struct Deleter<'a> {
    agent: Option<&'a str>,
    tenant: &'a str,
    scopes: &'a [String],
    in_agent_run: bool,
    reader: &'a medulla_graph_core::rls::Reader,
}

impl<'a> Deleter<'a> {
    /// The caller as a writer of the rows a delete removes, or `None` when the rows are not
    /// asked: for an administrator outside a run, and for an import that takes back a graph of its own
    /// (MEDULLA-IDENTITY-R944).
    fn judged_writer(
        self,
        isolation: &'a medulla_isolation::isolation::IsolationLayer,
        importing: Option<&str>,
    ) -> Option<medulla_server_api_knob_config::caller_rows::RowWriter<'a>> {
        let writer = medulla_server_api_knob_config::caller_rows::RowWriter {
            isolation,
            agent: self.agent.unwrap_or_default(),
            principal: None,
            tenant: self.tenant,
            scopes: self.scopes,
            in_agent_run: self.in_agent_run,
            reader: self.reader,
        };
        (importing.is_none() && (writer.in_agent_run || !writer.privileged())).then_some(writer)
    }

    /// Whether the caller may remove governance records with the graph (MEDULLA-IDENTITY-R760.8).
    fn removes_records(self, state: &ServerState) -> bool {
        self.agent
            .is_some_and(|agent| state.isolation.is_system(agent))
    }
}

/// Open the graph when its rows decide whether the caller may delete it. A caller without write
/// access to the graph opens nothing and gets the answer of the access gate.
async fn open_for_delete(
    state: &Arc<RwLock<ServerState>>,
    deleter: Deleter<'_>,
    graph_name: &str,
) -> Result<Vec<(String, Arc<medulla_graph_core::graph::GraphCore>)>, String> {
    let judged = {
        let s = timed_read(state).await;
        let Some(record) = s.registry.catalog_record(graph_name) else {
            return Ok(Vec::new());
        };
        check_graph_access(
            &s.isolation,
            deleter.agent,
            graph_name,
            record.graph_type,
            record.owner.as_deref(),
            record.importing.as_deref(),
            AccessLevel::Write,
        )?;
        let judged = deleter
            .judged_writer(&s.isolation, record.importing.as_deref())
            .is_some();
        if !judged && deleter.removes_records(&s) {
            return Ok(Vec::new());
        }
        judged
    };
    let opened =
        medulla_server_api::api::reentry::open_graphs(state, vec![graph_name.to_string()]).await;
    if judged {
        return opened;
    }
    // An administrator may delete a graph that can not be loaded any more. The purge itself then
    // looks for a governance record.
    Ok(opened.unwrap_or_default())
}

/// Whether the rows of the graph let the caller delete it. Called while the graph's lane is
/// held, so no write adds a row between the answer and the purge.
async fn admit_delete(
    state: &Arc<RwLock<ServerState>>,
    deleter: Deleter<'_>,
    graph_name: &str,
) -> Result<(), String> {
    let s = timed_read(state).await;
    let record = s.registry.catalog_record(graph_name);
    let importing = record.as_ref().and_then(|record| record.importing.clone());
    let owner = record.and_then(|record| record.owner.clone());
    let removes_records = deleter.removes_records(&s);
    if let Some(writer) = deleter.judged_writer(&s.isolation, importing.as_deref()) {
        if let Some(entry) = s.registry.loaded(graph_name)? {
            writer.admit_delete(&entry.core, graph_name, owner.as_deref())?;
        }
    }
    // The purge refuses this as well, but the rights that name the graph are gone by then.
    match s.registry.loaded(graph_name) {
        Ok(Some(entry)) if !removes_records => {
            medulla_row_guards::governance_guard::refuse_governance_records(&entry.core)
        }
        _ => Ok(()),
    }
}

/// `DeleteGraph` once its declared result is encoded: the access gate, the durable
/// purge, then the in-memory teardown.
async fn delete_declared_graph(
    state: &Arc<RwLock<ServerState>>,
    request: GraphLifecycleRequest,
    state_machine_authorized: bool,
    graph_name: &str,
    deleted_result: ResultPayload,
) -> Response {
    let GraphLifecycleRequest {
        req_id,
        req_agent_id,
        attempt_nonce,
        idempotency_key,
        tenant_scope,
        context: _,
        admitted_name: _,
        scopes,
        in_agent_run,
        reader,
        principal: _,
        importing: _,
        graph_owner_tenant: _,
    } = request;
    let deleter = Deleter {
        agent: req_agent_id.as_deref(),
        tenant: &tenant_scope,
        scopes: &scopes,
        in_agent_run,
        reader: &reader,
    };
    // The graph is opened before its lane is taken: opening takes the same lane. It stays in
    // memory as long as `_opened` is kept.
    let _opened = if state_machine_authorized {
        Vec::new()
    } else {
        match open_for_delete(state, deleter, graph_name).await {
            Ok(opened) => opened,
            Err(denied) => return Response::err(req_id, denied),
        }
    };
    // Fence gateway/txn writes for this graph across durable purge and RAM
    // teardown.  A retry after a crash at that boundary reconciles from the
    // durable batch record.
    let _mutation_guard =
        medulla_server_api_knob_config::routed_write_coalescer::lock_graph(graph_name).await;
    let (backend, exists, denied) = {
        let s = timed_read(state).await;
        let record = s.registry.catalog_record(graph_name);
        // Read-lock half of the access gate; `teardown_deleted_graph_in_memory`
        // re-checks under the write lock after the durable purge commits.
        let denied = if state_machine_authorized {
            None
        } else {
            record.as_ref().and_then(|record| {
                check_graph_access(
                    &s.isolation,
                    req_agent_id.as_deref(),
                    graph_name,
                    record.graph_type,
                    record.owner.as_deref(),
                    record.importing.as_deref(),
                    AccessLevel::Write,
                )
                .err()
            })
        };
        (s.persistence.clone(), record.is_some(), denied)
    };
    if let Some(denied) = denied {
        return Response::err(req_id, denied);
    }
    let Some(backend) = backend else {
        return Response::err(
            req_id,
            "ENGINE_UNAVAILABLE: graph deletion requires durable persistence",
        );
    };
    if !exists {
        return reconcile_missing_graph_delete(
            state,
            &backend,
            medulla_server_mutation::mutation::LifecycleAttempt {
                action: "delete",
                tenant_scope: &tenant_scope,
                graph: graph_name,
                request_id: req_id,
                attempt_nonce,
                principal: req_agent_id.as_deref(),
                idempotency_key: &idempotency_key,
            },
            deleted_result,
        )
        .await;
    }
    if let Some(decided_at) = medulla_kernel::kernel::dispatch_support::deleted_at_version() {
        // The lane is held, so no write comes between this look and the purge.
        let stands_at = match timed_read(state).await.registry.loaded(graph_name) {
            Ok(entry) => entry.map(|entry| entry.core.version()),
            Err(unreadable) => return Response::err(req_id, unreadable),
        };
        if stands_at != Some(decided_at) {
            return Response::err(
                req_id,
                "WRITE_CONFLICT: the graph was written after its deletion was decided; it is kept",
            );
        }
    }
    if !state_machine_authorized {
        if let Err(denied) = admit_delete(state, deleter, graph_name).await {
            return Response::err(req_id, denied);
        }
    }
    let ended = match end_access_before_purge(
        state,
        req_agent_id.as_deref(),
        graph_name,
        state_machine_authorized,
    )
    .await
    {
        Ok(ended) => ended,
        Err(refused) => return Response::err(req_id, refused),
    };
    if let Err(e) = medulla_server_mutation::mutation_batch::commit_lifecycle(
        medulla_server_mutation::mutation_batch::LifecycleCommitRequest::new(
            &backend,
            "delete",
            medulla_server_mutation::mutation_batch::CommitOrigin {
                request_id: req_id,
                principal: req_agent_id.as_deref(),
            },
            &idempotency_key,
            graph_name,
            Method::DeleteGraph {
                graph_name: graph_name.to_string(),
            },
            &deleted_result,
        )
        .with_attempt_nonce(attempt_nonce)
        .with_tenant_scope(&tenant_scope),
    )
    .await
    {
        let refusal = purge_refusal(state, req_agent_id.as_deref(), graph_name, ended, &e).await;
        return Response::err(req_id, refusal);
    }
    forget_graph_files(state, graph_name).await;

    teardown_deleted_graph_in_memory(
        state,
        req_id,
        req_agent_id.as_deref(),
        graph_name,
        deleted_result,
    )
    .await
}

/// The derived files of the graph, removed under the graph's lane once the purge has committed.
async fn forget_graph_files(state: &Arc<RwLock<ServerState>>, graph_name: &str) {
    let persist_dir = timed_read(state).await.persist_dir.clone();
    medulla_h_retrieve::forget_graph_files(persist_dir.as_deref(), graph_name).await;
}

/// The in-memory teardown half of `DeleteGraph`, after the durable purge has
/// already committed: removes the registry entry and the rights granted during the
/// delete, and forgets every
/// per-graph-NAME-keyed piece of `ServerState` that would otherwise survive
/// a same-name recreate and shadow the new incarnation (write-coalescer
/// cached writer, routed-write-coalescer, per-graph in-flight semaphore,
/// cold-tenant tracker mark) -- see the inline comments at each `.remove()`/
/// `.forget()` call for why each one specifically matters (this is the
/// tenant-churn-corruption fix's own documentation, preserved verbatim).
async fn teardown_deleted_graph_in_memory(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    req_agent_id: Option<&str>,
    graph_name: &str,
    deleted_result: ResultPayload,
) -> Response {
    let mut s = timed_write(state).await;
    match s.registry.delete_graph(graph_name) {
        Ok(()) => {
            medulla_kernel::metrics::process().drop_graph(graph_name);
            // In-memory teardown (CONCEPT:MEDULLA-KG.backend.many-repeated-create-delete) — distinct from the durable
            // purge below. The registry entry (the live GraphCore) is gone, but
            // per-graph state keyed by NAME elsewhere in ServerState would
            // survive and shadow a same-name recreate. Drop it so the recreate
            // starts truly clean every cycle:
            //  • the write-coalescer's cached writer — its worker owns an
            //    `Arc<GraphCore>` of THIS (deleted) incarnation; left cached,
            //    `writer_for` returns it on recreate (it is name-keyed and
            //    ignores the new core) and routes the new tenant's writes into
            //    the orphaned core — silently dropping them in RAM. THIS is the
            //    tenant-churn corruption.
            //  • the per-graph in-flight semaphore (no data, but bounds an
            //    unbounded entry leak across many churn cycles).
            s.write_coalescer.remove(graph_name);
            // The routed-write-coalescer registry does not hold a stale
            // `Arc<GraphCore>` per writer (each queued job carries its own —
            // see its module docs), so this is resource hygiene only, not a
            // tenant-churn correctness fix like the line above.
            s.routed_write_coalescer.remove(graph_name);
            s.per_graph_inflight.remove(graph_name);
            // Cold-tenant tracker (CONCEPT:MEDULLA-KG.backend.r6-feature, R6): forget this graph's access
            // timestamp + offload mark so they don't leak across a same-name recreate.
            #[cfg(feature = "redb")]
            if let Some(tracker) = s.cold_tracker() {
                tracker.forget(graph_name);
            }
            match end_graph_access(&mut s, req_agent_id, graph_name) {
                Ok(_) => Response::ok(req_id, deleted_result),
                Err(e) => Response::err(req_id, rights_left_refusal(&e)),
            }
        }
        Err(e) => Response::err(req_id, e),
    }
}

/// Stable wire names for the server index manifest. Kept as their own
/// mappings so the manifest projection below stays a single expression.
pub fn index_kind_label(kind: medulla_graph_core::index::IndexKind) -> &'static str {
    match kind {
        medulla_graph_core::index::IndexKind::Text => "text",
        medulla_graph_core::index::IndexKind::Temporal => "temporal",
        medulla_graph_core::index::IndexKind::DerivedOwl => "derived_owl",
        medulla_graph_core::index::IndexKind::Spatial => "spatial",
        medulla_graph_core::index::IndexKind::EdgeSearch => "edge_search",
        medulla_graph_core::index::IndexKind::Label => "label",
        medulla_graph_core::index::IndexKind::Property => "property",
        medulla_graph_core::index::IndexKind::Ontology => "ontology",
        medulla_graph_core::index::IndexKind::Vector => "vector",
    }
}

pub fn index_validity_label(validity: medulla_graph_core::index::IndexValidity) -> &'static str {
    match validity {
        medulla_graph_core::index::IndexValidity::Building => "building",
        medulla_graph_core::index::IndexValidity::Valid => "valid",
        medulla_graph_core::index::IndexValidity::Stale => "stale",
        medulla_graph_core::index::IndexValidity::Failed => "failed",
    }
}

pub async fn dispatch_get_identity(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    request_graph: &str,
    agent_id: String,
) -> Response {
    match validate_get_identity_graph(request_graph) {
        Ok(()) => {
            let s = timed_read(state).await;
            // `None` = "no identity registered for `agent_id`" (unknown); `Some(identity)`
            // with an empty `roles` Vec = "registered, confirmed to hold no roles". The two
            // MUST stay distinguishable end-to-end — see `IsolationLayer::get_identity` —
            // so a merge-before-register caller can tell "nothing granted yet" from
            // "already confirmed empty", which is the exact ambiguity this RPC exists to
            // eliminate. `serde_json::to_value` preserves that: `None` serializes to JSON
            // `null`, never to an empty object.
            let identity = s.isolation.get_identity(&agent_id);
            drop(s);
            Response::ok(
                req_id,
                ResultPayload::of::<
                    medulla_protocol_types_result_contract::result_contract::security::GetIdentity,
                >(identity),
            )
        }
        Err(error) => Response::err(req_id, error),
    }
}

/// A unit-returning RBAC admin mutation answers with a fixed acknowledgement
/// string on success and the store's own message on failure; `M` is the op's
/// declared result.
#[cfg(feature = "security")]
fn rbac_admin_ack<M>(req_id: u64, outcome: Result<(), String>, acknowledgement: &str) -> Response
where
    M: medulla_protocol_types_result_contract::result_contract::MethodResult<
        Body = String,
        Encoding = medulla_protocol_types_result_contract::result_contract::encoding::Text,
    >,
{
    match outcome {
        Ok(()) => Response::ok(
            req_id,
            ResultPayload::scalar::<M>(acknowledgement.to_string()),
        ),
        Err(message) => Response::err(req_id, message),
    }
}

#[cfg(feature = "security")]
pub async fn apply_rbac_admin(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    op: medulla_identity_core_types::acl::RbacAdminOp,
    actor: &str,
) -> Response {
    let mut s = timed_write(state).await;
    let audit = medulla_isolation::isolation::AuditActor {
        principal: actor,
        now_ms: medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
        // The served RbacAdmin arm carries no verified tenant in scope yet;
        // the entry names one once it does (R002 follow-up).
        tenant: None,
    };
    let response = rbac_admin_response(&mut s, req_id, op, audit);
    s.publish_identity_view();
    response
}

#[cfg(feature = "security")]
fn rbac_admin_response(
    s: &mut ServerState,
    req_id: u64,
    op: medulla_identity_core_types::acl::RbacAdminOp,
    audit: medulla_isolation::isolation::AuditActor<'_>,
) -> Response {
    use medulla_identity_core_types::acl::RbacAdminOp;
    use medulla_protocol_types_result_contract::result_contract::security as results;
    match op {
        RbacAdminOp::List => {
            let policy = s.isolation.rbac();
            Response::ok(
                req_id,
                ResultPayload::of::<results::RbacList>(results::RbacPolicyListing {
                    roles: policy.roles().cloned().collect(),
                    grants: policy.grants().to_vec(),
                }),
            )
        }
        RbacAdminOp::AddRole(role) => rbac_admin_ack::<results::RbacAddRole>(
            req_id,
            s.isolation
                .try_rbac_admin_audited(RbacAdminOp::AddRole(role), audit)
                .map(drop),
            "role_added",
        ),
        RbacAdminOp::RemoveRole(name) => rbac_admin_ack::<results::RbacRemoveRole>(
            req_id,
            s.isolation
                .try_rbac_admin_audited(RbacAdminOp::RemoveRole(name), audit)
                .map(drop),
            "role_removed",
        ),
        RbacAdminOp::AddGrant(grant) => rbac_admin_ack::<results::RbacAddGrant>(
            req_id,
            s.isolation
                .try_rbac_admin_audited(RbacAdminOp::AddGrant(grant), audit)
                .map(drop),
            "grant_added",
        ),
        RbacAdminOp::GrantResource(grant) => rbac_admin_ack::<results::RbacGrantResource>(
            req_id,
            s.isolation
                .try_rbac_admin_audited(RbacAdminOp::GrantResource(grant), audit)
                .map(drop),
            "resource_granted",
        ),
        RbacAdminOp::RevokeResource { grant_id } => rbac_admin_ack::<results::RbacRevokeResource>(
            req_id,
            s.isolation
                .try_rbac_admin_audited(RbacAdminOp::RevokeResource { grant_id }, audit)
                .map(drop),
            "resource_revoked",
        ),
        // Served by `share::apply_share_op` before this function is reached: a
        // share never touches the RBAC image (MEDULLA-IDENTITY-R023.13.3).
        RbacAdminOp::ShareGrant(_) | RbacAdminOp::ShareRevoke(_) => Response::err(
            req_id,
            "INVALID_ARGUMENT: a share commits through the graph gateway, not the RBAC image",
        ),
        // The ownership plan apply and rollback (MEDULLA-IDENTITY-R700.3): one persisted image
        // each, with the checks of R700.4 before any write.
        RbacAdminOp::ApplyOwnership(op) => {
            let (graph, plan_digest) = (op.graph.clone(), op.plan_digest.clone());
            match s.isolation.try_apply_ownership_audited(op, audit) {
                Ok(principals) => Response::ok(
                    req_id,
                    ResultPayload::of::<results::RbacApplyOwnership>(results::OwnershipApplied {
                        graph,
                        plan_digest,
                        principals,
                    }),
                ),
                Err(message) => Response::err(req_id, message),
            }
        }
        RbacAdminOp::RollbackOwnership(op) => rbac_admin_ack::<results::RbacRollbackOwnership>(
            req_id,
            s.isolation.try_rollback_ownership_audited(op, audit),
            "ownership_rolled_back",
        ),
        RbacAdminOp::RemoveGrant(grant) => {
            match s
                .isolation
                .try_rbac_admin_audited(RbacAdminOp::RemoveGrant(grant), audit)
            {
                Ok(removed) => Response::ok(
                    req_id,
                    ResultPayload::of::<results::RbacRemoveGrant>(results::RbacGrantRemoval {
                        removed,
                    }),
                ),
                Err(message) => Response::err(req_id, message),
            }
        }
    }
}
