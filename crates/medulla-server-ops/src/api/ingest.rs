//! Ingest, graph, jobs and compute handler seams (`IngestApi`, `GraphApi`, `JobsApi`, `ComputeApi`).

#[cfg(feature = "query")]
pub mod embedder;
pub mod graph;
pub mod jobs;

use medulla_method_contract::contract::Nonce;
use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_mutation_types::mutation_scope::MutationSurface;
use medulla_protocol_types::mutation_batch::MutationBatch;
use medulla_protocol_types::protocol::Method;
use medulla_server_api::state::ServerState;
use medulla_server_request_context::carrier::CarrierAuthority;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Largest ingest stream whose worst-case canonical `ApplyOutcome` response
/// (including `u64::MAX` counters) fits the Raft codec's 4096-byte envelope.
pub const MAX_INGEST_STREAM_ITEMS: usize = 49;

/// Ingest handler behaviour reachable from crates below `medulla-handler-ingest`.
pub trait IngestApi: Send + Sync {
    /// Whether `closed_by` names a change the repository index holds. `lookup`
    /// answers a node id with its stored properties, only for a node the
    /// caller may see; an absent and a hidden node answer alike.
    fn change_known(
        &self,
        lookup: &dyn Fn(&str) -> Option<serde_json::Value>,
        closed_by: &str,
    ) -> bool;

    /// File one symptom against `existing`, the stored defects of `request.repo`, through the
    /// one defect book (MEDULLA-SDLC-R003.3). Handler crates below `medulla-handler-ingest` (the
    /// run-trace admission, the incident handler) reach the book through this method; the
    /// caller reads the stored defects and writes the returned node.
    fn file_defect(
        &self,
        existing: Vec<medulla_source_types::lifecycle::Defect>,
        request: medulla_source_types::lifecycle::FileDefectRequest,
    ) -> medulla_source_types::lifecycle::DefectWrite;
}

/// Graph handler behaviour reachable from crates below `medulla-handler-graph`.
#[async_trait::async_trait]
pub trait GraphApi: Send + Sync {
    /// Run a read-only graph method (the terminal graph-ops handler) over `core`.
    #[allow(clippy::too_many_arguments)] // seam signature mirrors the moved handler parameters
    async fn graph_ops_try_handle(
        &self,
        state: &std::sync::Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
        req_id: u64,
        caller: Option<&str>,
        graph_name: &str,
        read_authority: &medulla_server_request_context::carrier::GraphReadAuthority,
        core: std::sync::Arc<medulla_graph_core::graph::GraphCore>,
        method: Method,
    ) -> medulla_protocol_contracts::support_04::Response;
}

/// One downtime job the downtime tick submits through the jobs seam
/// (MEDULLA-DURABLE-KERNEL-R101.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DowntimeJobRequest {
    /// The IRI of the selected `dw:JobType`.
    pub iri: String,
    /// The registered intent the job runs.
    pub intent: String,
    /// The type's priority.
    pub priority: u16,
    /// The type's CPU budget, in milliseconds.
    pub cpu_ms: u64,
    /// The type's memory budget, in bytes.
    pub memory_bytes: u64,
    /// Names this selection; a second request with the same key submits nothing.
    pub idempotency_key: String,
}

/// One ingest task write the jobs seam stores on its reserved queue
/// (MEDULLA-INGEST-WORKER-R001.4.1).
#[derive(Clone, Copy, Debug)]
pub struct IngestTaskWrite<'a> {
    /// The verified tenant.
    pub tenant: &'a str,
    /// The verified principal.
    pub actor: &'a str,
    /// The reserved ingest queue name.
    pub queue: &'a str,
    /// The snake-case ingest job kind.
    pub kind: &'a str,
    /// The deterministic 64-hex task id.
    pub task_id: &'a str,
    /// The canonical JSON of the envelope.
    pub payload: &'a str,
}

/// Jobs handler behaviour reachable from crates below `medulla-handler-jobs`.
pub trait JobsApi: Send + Sync {
    /// Register the downtime intents that have an installed body; registering again keeps
    /// their history (MEDULLA-DURABLE-KERNEL-R101.3, R101.7).
    #[allow(unused_variables)]
    fn register_downtime_intents(&self, persist_dir: &Option<String>) -> Result<(), String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// Whether `intent` names a registered job intent.
    #[allow(unused_variables)]
    fn intent_registered(
        &self,
        persist_dir: &Option<String>,
        intent: &str,
    ) -> Result<bool, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// Submit one background job for a selected downtime type and answer its job
    /// id. A repeated `idempotency_key` submits nothing and refuses.
    #[allow(unused_variables)]
    fn submit_downtime_job(
        &self,
        persist_dir: &Option<String>,
        request: &DowntimeJobRequest,
    ) -> Result<String, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// Resolve a completed typed job result of the caller for the shared KnowledgeBatch stream;
    /// the graph already passed its ACL and placement checks.
    #[cfg(all(feature = "jobs", feature = "knowledge-batch"))]
    #[allow(unused_variables)]
    fn knowledge_stream_result(
        &self,
        persist_dir: &Option<String>,
        authority: &medulla_server_request_context::carrier::CarrierAuthority,
        graph: &str,
        job_id: &str,
    ) -> Result<medulla_jobs::TypedJobResult, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// Enqueue one ingest task on the served task queue through the mutation
    /// gateway (TaskQueueEnqueue). The write is idempotent on task id: a task
    /// that already exists is not written again and the call reports
    /// `deduplicated = true` (MEDULLA-INGEST-WORKER-R001.4).
    #[allow(unused_variables)]
    fn enqueue_ingest_task(
        &self,
        persist_dir: &Option<String>,
        write: &IngestTaskWrite<'_>,
    ) -> Result<bool, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// The dead-letter count of one tenant task queue (MEDULLA-INGEST-WORKER-R001.9).
    #[allow(unused_variables)]
    fn task_queue_dead_letters(
        &self,
        persist_dir: &Option<String>,
        tenant: &str,
        queue: &str,
    ) -> Result<u64, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// Whether task `task_id` of `tenant` is still waiting for a worker: stored and never
    /// claimed. An unknown id, and another tenant's, read as not pending
    /// (MEDULLA-DECISION-ENGINE-R651.11).
    #[allow(unused_variables)]
    fn task_pending(
        &self,
        persist_dir: &Option<String>,
        tenant: &str,
        task_id: &str,
    ) -> Result<bool, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// The queued count, running count and oldest enqueue time of one tenant
    /// task queue (MEDULLA-INGEST-WORKER-R001.4.1).
    #[allow(unused_variables)]
    fn task_queue_load(
        &self,
        persist_dir: &Option<String>,
        tenant: &str,
        queue: &str,
    ) -> Result<(u64, u64, Option<i64>), String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }
}

/// Compute handler behaviour reachable from crates below `medulla-handler-compute`.
pub trait ComputeApi: Send + Sync {}

/// Compile a blob mutation batch at the authoritative clock and the current native version.
pub fn compile_blob_batch(
    store: &dyn medulla_server_blob::blob::store::ChunkStore,
    req_id: u64,
    authority: &CarrierAuthority,
    method: &Method,
) -> Result<(MutationBatch, u64), String> {
    compile_blob_batch_with_nonce(store, req_id, authority, method, None)
}

/// [`compile_blob_batch`] with an explicit attempt nonce.
pub fn compile_blob_batch_with_nonce(
    store: &dyn medulla_server_blob::blob::store::ChunkStore,
    req_id: u64,
    authority: &CarrierAuthority,
    method: &Method,
    attempt_nonce: Option<Nonce>,
) -> Result<(MutationBatch, u64), String> {
    let scope = authority.namespace("blob-cas", "control");
    let expected = store.mutation_version(authority.tenant_scope(), &scope)?;
    let now = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    compile_blob_batch_at_with_nonce(
        store,
        req_id,
        authority,
        method,
        expected,
        now,
        attempt_nonce,
    )
}

/// [`compile_blob_batch_at`] with an explicit attempt nonce.
pub fn compile_blob_batch_at_with_nonce(
    _store: &dyn medulla_server_blob::blob::store::ChunkStore,
    identity_id: u64,
    authority: &CarrierAuthority,
    method: &Method,
    expected: u64,
    now: u64,
    attempt_nonce: Option<Nonce>,
) -> Result<(MutationBatch, u64), String> {
    let scope = authority.namespace("blob-cas", "control");
    let batch_id = medulla_server_batch_compile::batch_compile::digest::opaque_request_key(
        "blob",
        &scope,
        identity_id,
        method,
    );
    let batch = medulla_server_batch_compile::batch_compile::compile::compile_opaque_method(
        medulla_server_batch_compile::batch_compile::compile::CompileBatch {
            status_writer: medulla_types::edit_machine::StatusWriter::Caller,
            batch_id: &batch_id,
            request_id: identity_id,
            attempt_nonce,
            principal: Some(authority.actor_scope()),
            tenant: authority.tenant_scope(),
            graph: &scope,
            placement_epoch: 0,
            idempotency_key: &batch_id,
            expected_graph_version: Some(expected),
            fencing_token: None,
            created_at_ms: now,
            default_surface: MutationSurface::Other,
            authoritative_state: None,
        },
        method,
        MutationSurface::Other,
        DurabilityDomain::BlobStore,
        "blob_operation",
    )?;
    Ok((batch, now))
}

/// Convenience: build a `BlobCursors` over a fresh native CAS in `dir` (used by
/// integration tests to drive the handler end to end).
#[cfg(any(test, feature = "test-support"))]
pub fn cursors_for_test(dir: &str) -> std::sync::Arc<medulla_server_blob::blob::BlobCursors> {
    let store =
        std::sync::Arc::new(medulla_server_blob::blob::store::RedbChunkStore::open(dir).unwrap());
    std::sync::Arc::new(medulla_server_blob::blob::BlobCursors::new(store))
}

/// The installed ingest seam of `state`, or `None` before installation.
pub async fn ingest_seam(state: &Arc<RwLock<ServerState>>) -> Option<Arc<dyn IngestApi>> {
    state
        .read()
        .await
        .seams
        .ingest
        .get()
        .and_then(|h| h.downcast_ref::<Arc<dyn IngestApi>>())
        .cloned()
}

/// Install the ingest seam; `false` when it was already installed.
pub fn install_ingest_seam(
    reg: &medulla_server_api::api::registry::SeamRegistry,
    api: Arc<dyn IngestApi>,
) -> bool {
    reg.ingest
        .set(Arc::new(api) as medulla_server_api::state::ErasedHandle)
        .is_ok()
}

/// The installed graph seam of `state`, or `None` before installation.
pub async fn graph_seam(state: &Arc<RwLock<ServerState>>) -> Option<Arc<dyn GraphApi>> {
    state
        .read()
        .await
        .seams
        .graph
        .get()
        .and_then(|h| h.downcast_ref::<Arc<dyn GraphApi>>())
        .cloned()
}

/// Install the graph seam; `false` when it was already installed.
pub fn install_graph_seam(
    reg: &medulla_server_api::api::registry::SeamRegistry,
    api: Arc<dyn GraphApi>,
) -> bool {
    reg.graph
        .set(Arc::new(api) as medulla_server_api::state::ErasedHandle)
        .is_ok()
}

/// The installed jobs seam of `state`, or `None` before installation.
pub async fn jobs_seam(state: &Arc<RwLock<ServerState>>) -> Option<Arc<dyn JobsApi>> {
    state
        .read()
        .await
        .seams
        .jobs
        .get()
        .and_then(|h| h.downcast_ref::<Arc<dyn JobsApi>>())
        .cloned()
}

/// Install the jobs seam; `false` when it was already installed.
pub fn install_jobs_seam(
    reg: &medulla_server_api::api::registry::SeamRegistry,
    api: Arc<dyn JobsApi>,
) -> bool {
    reg.jobs
        .set(Arc::new(api) as medulla_server_api::state::ErasedHandle)
        .is_ok()
}

/// The installed compute seam of `state`, or `None` before installation.
pub async fn compute_seam(state: &Arc<RwLock<ServerState>>) -> Option<Arc<dyn ComputeApi>> {
    state
        .read()
        .await
        .seams
        .compute
        .get()
        .and_then(|h| h.downcast_ref::<Arc<dyn ComputeApi>>())
        .cloned()
}

/// Install the compute seam; `false` when it was already installed.
pub fn install_compute_seam(
    reg: &medulla_server_api::api::registry::SeamRegistry,
    api: Arc<dyn ComputeApi>,
) -> bool {
    reg.compute
        .set(Arc::new(api) as medulla_server_api::state::ErasedHandle)
        .is_ok()
}
