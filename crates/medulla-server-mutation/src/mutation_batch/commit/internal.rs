use std::sync::{Arc, OnceLock};

use medulla_server_api_knob_config::{
    routed_write_coalescer::lock_graph, routed_write_coalescer::lock_graphs,
    routed_write_coalescer::striped_lock,
};

use medulla_server_api_knob_config::mutation_batch::{
    identity_metadata::MetadataCaller, person_rows,
};
use sha2::{Digest, Sha256};
use tokio::sync::{Mutex, OwnedMutexGuard};

use medulla_graph_core::graph::{ChangedRows, GraphCore};
use medulla_mutation_types::governance_record::RecordWrites;
use medulla_mutation_types::mutation_scope::MutationSurface;
use medulla_protocol_types::mutation_batch::MutationStateDescriptor;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::api::persistence::{PersistenceBackend, StagedStateCommit};
use medulla_types_contract::contract::Nonce;

use medulla_server_api::{
    batch_compile::compile::authoritative_graph_version,
    batch_compile::compile::compile_methods_with_source_dirty,
    batch_compile::compile::recorded_source_dirty_input, batch_compile::compile::CompileBatch,
    batch_compile::compile::SourceDirtyBasis,
};

/// What a commit of a writer that is, or is not, the System identity may write; who answers for
/// the states of its records is what the served request says.
fn writes_of(system: bool) -> RecordWrites {
    RecordWrites::of_system(system)
        .with_states(medulla_kernel::kernel::dispatch_support::record_writes().states())
}

/// The serialization lane for one transaction coordinator (a Commit parent
/// receipt id). It is a SEPARATE stripe table from [`lock_graph`], and that is
/// load-bearing: Commit holds this lane and then takes `lock_graph(txn.graph)`.
/// In one shared table a parent id whose hash landed on its own graph's stripe
/// re-entered a non-reentrant mutex and hung that Commit forever; a collision
/// with another graph's stripe could close a lock-order cycle with a writer of
/// that graph. With two tables the order is always coordinator, then graph.
pub async fn lock_txn_coordinator(parent_id: &str) -> OwnedMutexGuard<()> {
    static LOCKS: OnceLock<Vec<Arc<Mutex<()>>>> = OnceLock::new();
    striped_lock(&LOCKS, parent_id).await
}

/// Who owns the nodes an internal commit creates (MEDULLA-IDENTITY-R760.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowOwner<'a> {
    /// Nobody: the engine wrote the nodes for the principal the commit is attributed to.
    #[default]
    Principal,
    /// The verified agent whose write-set this is.
    Agent(&'a str),
    /// The write-set is an image whose rows already carry their stamps.
    Stamped,
}

/// Parameters for one internal graph write. Keeping the coordinator's options
/// in one object makes the strict promotion path share exactly the same commit
/// protocol as ordinary internal writes.
pub struct InternalGraphCommitRequest<'a> {
    pub(crate) persistence: Option<&'a Arc<dyn PersistenceBackend>>,
    pub(crate) core: &'a Arc<GraphCore>,
    pub(crate) request_id: u64,
    pub(crate) principal: Option<&'a str>,
    pub(crate) graph: &'a str,
    tenant: &'a str,
    pub(crate) batch_id: &'a str,
    pub(crate) methods: Vec<Method>,
    pub(crate) result: &'a ResultPayload,
    attempt_nonce: Option<Nonce>,
    strict_promotion: bool,
    expected_source_version: Option<u64>,
    /// Whether the writer may write a governance record (MEDULLA-IDENTITY-R760.8). An
    /// internal commit is judged as any other write is: it writes one only when its
    /// request says the System identity is the writer, so the default writes none.
    governance_system: bool,
    row_owner: RowOwner<'a>,
}

impl<'a> InternalGraphCommitRequest<'a> {
    pub fn new(
        persistence: Option<&'a Arc<dyn PersistenceBackend>>,
        core: &'a Arc<GraphCore>,
        origin: super::CommitOrigin<'a>,
        scope: super::CommitScope<'a>,
        batch_id: &'a str,
        methods: Vec<Method>,
        result: &'a ResultPayload,
    ) -> Self {
        Self {
            persistence,
            core,
            request_id: origin.request_id,
            principal: origin.principal,
            graph: scope.graph,
            batch_id,
            methods,
            result,
            attempt_nonce: None,
            strict_promotion: false,
            tenant: scope.tenant,
            expected_source_version: None,
            governance_system: false,
            row_owner: RowOwner::Principal,
        }
    }

    /// Name the owner of the nodes this commit creates.
    pub fn with_row_owner(mut self, owner: RowOwner<'a>) -> Self {
        self.row_owner = owner;
        self
    }

    /// Name the writer of this commit as a System identity, which alone may write a
    /// governance record (MEDULLA-IDENTITY-R760.8). Left unset, the commit writes none:
    /// engine work (a job result, a stat log, a sweep) never writes one, and a commit that
    /// carries a caller's content is judged by the caller's identity.
    pub fn with_governance_writer(mut self, system: bool) -> Self {
        self.governance_system = system;
        self
    }

    /// Commit only when the graph is still at `version`, the version the write-set was planned
    /// on. Checked under the same per-graph lane as the commit, so a concurrent writer cannot
    /// slip between the check and the write (MEDULLA-FEDERATED-QUERY-R749.1).
    pub fn with_expected_source_version(mut self, version: Option<u64>) -> Self {
        self.expected_source_version = version;
        self
    }

    pub fn with_attempt_nonce(mut self, attempt_nonce: Option<Nonce>) -> Self {
        self.attempt_nonce = attempt_nonce;
        self
    }

    #[cfg(feature = "program-optimization")]
    pub(crate) fn with_strict_promotion(mut self) -> Self {
        self.strict_promotion = true;
        self
    }
}

struct InternalGraphCommit<'a> {
    persistence: &'a Arc<dyn PersistenceBackend>,
    core: &'a Arc<GraphCore>,
    request_id: u64,
    principal: &'a str,
    graph: &'a str,
    /// The tenant the commit belongs to: the verified tenant scope of the request, or the
    /// reserved system tenant for engine work no tenant owns. Never the graph name.
    tenant: &'a str,
    batch_id: &'a str,
    methods: Vec<Method>,
    result: &'a ResultPayload,
    attempt_nonce: Option<Nonce>,
    strict_promotion: bool,
    expected_source_version: Option<u64>,
    governance_system: bool,
    row_owner: RowOwner<'a>,
    graph_fname: String,
}

/// Commit an engine-internal graph write-set (for example an asynchronous job
/// result) through the same staged-state MutationBatch authority as public
/// runtime-result mutations. Payload-bearing graph methods are represented by
/// opaque digests in coordinator metadata; their values exist only in the
/// authoritative graph image, avoiding a second PII-bearing copy in status/outbox
/// tables.
#[cfg(any(
    all(test, feature = "redb", feature = "program-optimization"),
    feature = "jobs",
    all(feature = "raft", feature = "epistemic-tms")
))]
pub async fn commit_internal_graph_methods(
    request: InternalGraphCommitRequest<'_>,
) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String> {
    commit_internal_graph_methods_with_nonce_mode(request).await
}

pub async fn commit_internal_graph_methods_with_nonce(
    request: InternalGraphCommitRequest<'_>,
) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String> {
    commit_internal_graph_methods_with_nonce_mode(request).await
}

/// [`commit_internal_graph_methods_with_nonce`] for a caller that planned the write-set under
/// `lane`, the graph's write lane it still holds.
pub async fn commit_internal_graph_methods_under_lane(
    lane: &medulla_server_api_knob_config::routed_write_coalescer::GraphLockGuard,
    request: InternalGraphCommitRequest<'_>,
) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String> {
    medulla_server_api_knob_config::routed_write_coalescer::refuse_another_lane(
        lane,
        request.graph,
    )?;
    let (input, record) = open_internal_commit(request).await?;
    finish_internal_commit(input, record).await
}

pub(super) async fn commit_internal_graph_methods_with_nonce_mode(
    request: InternalGraphCommitRequest<'_>,
) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String> {
    // Internal graph commits share the authoritative image with the ordinary gateway and
    // transaction commit paths. Hold the same per-graph lane from version discovery through
    // the durable commit and serving publication; otherwise two internal callers can both
    // validate one source version and one can overwrite the other's state transition.
    let _graph_guard = lock_graph(request.graph).await;
    let (input, record) = open_internal_commit(request).await?;
    finish_internal_commit(input, record).await
}

/// Why a commit over several graphs stopped.
#[derive(Debug)]
pub struct GraphsCommitStopped {
    /// The graphs whose write-set is durable, from this attempt or an earlier one.
    pub written: Vec<String>,
    /// The graph that refused.
    pub graph: String,
    pub error: String,
}

/// Commit the write-sets of several graphs, one after the other, under the lanes of all of them.
///
/// `admit` is asked once, before the first write. If it declines, nothing is written and the
/// answer is `false`. A repeat of a commit that has already written a graph is past this decision:
/// `admit` is not asked again, and the graphs that are missing are written. A graph without a write
/// is only locked.
///
/// Every write-set is staged before the first one is written, so a write-set that its graph cannot
/// take stops the commit with nothing written.
pub async fn commit_internal_graphs(
    requests: Vec<InternalGraphCommitRequest<'_>>,
    admit: impl FnOnce() -> bool + Send,
) -> Result<bool, GraphsCommitStopped> {
    let _lanes = lock_graphs(requests.iter().map(|request| request.graph)).await;
    let stopped = |written: &[String], graph: &str, error: String| GraphsCommitStopped {
        written: written.to_vec(),
        graph: graph.to_string(),
        error,
    };
    let mut written = Vec::new();
    let mut opened = Vec::with_capacity(requests.len());
    for request in requests {
        if request.methods.is_empty() {
            continue;
        }
        let graph = request.graph;
        let (input, record) = open_internal_commit(request)
            .await
            .map_err(|error| stopped(&written, graph, error))?;
        if record.is_some() {
            written.push(graph.to_string());
        }
        opened.push((graph, input, record));
    }
    if written.is_empty() && !admit() {
        return Ok(false);
    }
    let mut replays = Vec::new();
    let mut fresh = Vec::new();
    for (graph, input, record) in opened {
        match record {
            Some(record) => replays.push((graph, input, record)),
            None => {
                let prepared = prepare_fresh_internal_graph(input)
                    .await
                    .map_err(|error| stopped(&written, graph, error))?;
                fresh.push((graph, prepared));
            }
        }
    }
    for (graph, input, record) in replays {
        replay_internal_graph(input, record)
            .await
            .map_err(|error| stopped(&written, graph, error))?;
    }
    for (graph, prepared) in fresh {
        commit_prepared_internal_graph(prepared)
            .await
            .map_err(|error| stopped(&written, graph, error))?;
        written.push(graph.to_string());
    }
    Ok(true)
}

/// Read whether the commit of `request` is already durable. The caller holds the graph's lane.
async fn open_internal_commit(
    request: InternalGraphCommitRequest<'_>,
) -> Result<
    (
        InternalGraphCommit<'_>,
        Option<medulla_protocol_types::mutation_batch::MutationBatchRecord>,
    ),
    String,
> {
    let persistence = request.persistence.ok_or_else(|| {
        "internal graph write requires an authoritative MutationBatch backend".to_string()
    })?;
    let principal = request
        .principal
        .ok_or_else(|| "internal graph write requires a verified principal".to_string())?;
    let graph_fname = medulla_kernel::persist::sanitize(request.graph);
    let record = persistence
        .read_mutation_batch(&graph_fname, request.batch_id)
        .await?;
    // The rows are staged from these methods and stored as they are; the compile below admits
    // only the receipt. A replay compiles the same methods.
    let methods = person_rows::admit_unfinished(
        request.core,
        request.methods,
        &MetadataCaller {
            principal: Some(principal),
            tenant: request.tenant,
        },
    )
    .map_err(|refusal| refusal.to_string())?;
    let input = InternalGraphCommit {
        persistence,
        core: request.core,
        request_id: request.request_id,
        principal,
        graph: request.graph,
        tenant: request.tenant,
        batch_id: request.batch_id,
        methods,
        result: request.result,
        attempt_nonce: request.attempt_nonce,
        strict_promotion: request.strict_promotion,
        expected_source_version: request.expected_source_version,
        governance_system: request.governance_system,
        row_owner: request.row_owner,
        graph_fname,
    };
    Ok((input, record))
}

async fn finish_internal_commit(
    input: InternalGraphCommit<'_>,
    record: Option<medulla_protocol_types::mutation_batch::MutationBatchRecord>,
) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String> {
    match record {
        Some(record) => replay_internal_graph(input, record).await,
        None => {
            let prepared = prepare_fresh_internal_graph(input).await?;
            commit_prepared_internal_graph(prepared).await
        }
    }
}

async fn replay_internal_graph(
    input: InternalGraphCommit<'_>,
    record: medulla_protocol_types::mutation_batch::MutationBatchRecord,
) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String> {
    let InternalGraphCommit {
        persistence,
        core,
        request_id,
        principal,
        graph,
        tenant,
        batch_id,
        methods,
        result,
        attempt_nonce,
        graph_fname,
        ..
    } = input;
    // The replay probe asks for the same tenant scope the fresh commit attributed the batch to.
    validate_internal_replay_tenant(&record, tenant)?;
    let mut descriptor = record
        .batch
        .authoritative_state
        .clone()
        .ok_or_else(|| "internal child receipt has no authoritative state".to_string())?;
    let (snapshot, version) = persistence
        .read_authoritative_graph_snapshot(&graph_fname)
        .await?
        .ok_or_else(|| "committed internal graph image is missing".to_string())?;
    descriptor.source_graph_version = version;
    descriptor.target_graph_version = version
        .checked_add(1)
        .ok_or_else(|| "authoritative graph version overflow".to_string())?;
    let created_at_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let probe = compile_methods_with_source_dirty(
        CompileBatch {
            status_writer: medulla_types::edit_machine::StatusWriter::Caller,
            batch_id,
            request_id,
            attempt_nonce,
            principal: Some(principal),
            tenant,
            graph,
            placement_epoch: 0,
            idempotency_key: batch_id,
            expected_graph_version: Some(version),
            fencing_token: None,
            created_at_ms,
            default_surface: MutationSurface::Job,
            authoritative_state: Some(descriptor),
        },
        methods,
        Vec::new(),
        SourceDirtyBasis::Recorded(recorded_source_dirty_input(&record.batch)),
    )?;
    let committed = persistence
        .commit_mutation_batch_state(StagedStateCommit {
            graph_fname: &graph_fname,
            batch: &probe,
            authoritative_state_msgpack: Vec::new(),
            result_msgpack: None,
            committed_at_ms: created_at_ms,
            audited: true,
            // A replay-repair probe commits no fresh rows: no origin.
            origin_method: None,
        })
        .await?;
    if !committed.replayed {
        return Err("internal child replay probe unexpectedly committed fresh work".to_string());
    }
    let expected_result = rmp_serde::to_vec_named(result).map_err(|error| error.to_string())?;
    if committed.record.result_msgpack.as_deref() != Some(expected_result.as_slice()) {
        return Err("internal child receipt has a conflicting terminal result".to_string());
    }
    let committed_descriptor = committed
        .record
        .batch
        .authoritative_state
        .as_ref()
        .ok_or_else(|| "internal child receipt has no authoritative state".to_string())?;
    install_validated_internal_replay_snapshot(core, snapshot, version, committed_descriptor)?;
    Ok(committed)
}

fn validate_internal_replay_tenant(
    record: &medulla_protocol_types::mutation_batch::MutationBatchRecord,
    tenant: &str,
) -> Result<(), String> {
    if record.committing_tenant()? != tenant {
        return Err("internal child replay does not match verified tenant scope".to_string());
    }
    Ok(())
}

fn stage_internal_graph(
    base_snapshot: medulla_graph_core::graph::GraphSnapshot,
    source_version: u64,
    methods: Vec<Method>,
    strict_promotion: bool,
    governance_system: bool,
    writer: Option<&medulla_server_api_knob_config::mutation_batch::node_stamp::NodeWriter<'_>>,
    record_writer: Option<&MetadataCaller<'_>>,
) -> Result<
    (
        medulla_kernel::graph_delta::GraphRowDelta,
        MutationStateDescriptor,
        Vec<Method>,
        Vec<u8>,
    ),
    String,
> {
    let base_snapshot_for_delta = base_snapshot.clone();
    let staged = GraphCore::from_snapshot(base_snapshot, source_version)?;
    // MEDULLA-IDENTITY-R944: a row the engine writes again keeps its markings.
    let methods: Vec<Method> = methods
        .into_iter()
        .map(|method| {
            medulla_server_api_knob_config::caller_rows::keep_markings(&staged, None, method)
        })
        .collect();
    for method in &methods {
        if strict_promotion {
            #[cfg(feature = "program-optimization")]
            super::program::apply_promotion_projectable_method(&staged, method)?;
            #[cfg(not(feature = "program-optimization"))]
            return Err("strict promotion is unavailable in this build".to_string());
        } else {
            apply_projectable_method(&staged, method)?;
        }
    }
    // MEDULLA-IDENTITY-R760.6, staged residual: an internal commit applies its methods
    // to the isolated core WITHOUT the method stamp the compile chokepoint applies to
    // the batch record, so the durable image this function diffs would carry the
    // creates unstamped. When the commit belongs to a tenant, stamp them here with the
    // writer the compile attributes the commit to; the created set is `staged − base`, so a
    // base node is never retro-stamped. Engine work under the reserved system tenant keeps
    // its unstamped image: the tenant leg never hides an unstamped node, while stamping the
    // system tenant would hide those rows from every tenant reader.
    if let Some(writer) = writer {
        let base_ids: std::collections::HashSet<String> = base_snapshot_for_delta
            .nodes
            .iter()
            .map(|(node_id, _)| node_id.clone())
            .collect();
        medulla_server_api_knob_config::mutation_batch::node_stamp::stamp_staged_nodes(
            &staged, &base_ids, writer,
        )?;
    }
    let staged_snapshot = staged.snapshot();
    let row_delta = medulla_kernel::graph_delta::GraphRowDelta::between(
        &base_snapshot_for_delta,
        &staged_snapshot,
    )?;
    // MEDULLA-IDENTITY-R760.8: the one place an internal commit's rows are known, judged
    // against the base image the commit diffs from.
    medulla_row_guards::governance_guard::refuse_governance_delta(
        &base_snapshot_for_delta,
        row_delta.operations(),
        governance_system,
    )?;
    // MEDULLA-IDENTITY-R023.18: these rows are stored as they are, whatever staged them.
    person_rows::refuse_unfinished(
        &base_snapshot_for_delta,
        row_delta.operations(),
        record_writer,
    )?;
    let state_msgpack = row_delta.to_msgpack()?;
    let target_graph_version = source_version
        .checked_add(1)
        .ok_or_else(|| "authoritative graph version overflow".to_string())?;
    let descriptor = MutationStateDescriptor {
        algorithm: medulla_kernel::graph_delta::ROW_DELTA_ALGORITHM.to_string(),
        digest: hex::encode(Sha256::digest(&state_msgpack)),
        source_graph_version: source_version,
        target_graph_version,
    };
    Ok((row_delta, descriptor, methods, state_msgpack))
}

/// A write-set that is staged and compiled, but not written.
struct PreparedInternalGraphCommit<'a> {
    persistence: &'a Arc<dyn PersistenceBackend>,
    core: &'a Arc<GraphCore>,
    graph_fname: String,
    source_version: u64,
    created_at_ms: u64,
    batch: medulla_protocol_types::mutation_batch::MutationBatch,
    result_msgpack: Vec<u8>,
    row_delta: medulla_kernel::graph_delta::GraphRowDelta,
    state_msgpack: Vec<u8>,
    descriptor: MutationStateDescriptor,
}

/// Stage and compile the write-set of `input` on the durable graph. Nothing is written.
async fn prepare_fresh_internal_graph(
    input: InternalGraphCommit<'_>,
) -> Result<PreparedInternalGraphCommit<'_>, String> {
    let InternalGraphCommit {
        persistence,
        core,
        request_id,
        principal,
        graph,
        tenant,
        batch_id,
        methods,
        result,
        attempt_nonce,
        strict_promotion,
        expected_source_version,
        governance_system,
        row_owner,
        graph_fname,
    } = input;
    let (base_snapshot, source_version) = match persistence
        .read_authoritative_graph_snapshot(&graph_fname)
        .await?
    {
        Some(value) => value,
        None => (
            core.snapshot(),
            authoritative_graph_version(persistence, &graph_fname, core).await?,
        ),
    };
    if let Some(expected) = expected_source_version {
        // The planner records the scope's mutation version, so that is the version compared;
        // the snapshot's own counter is a different sequence.
        let current = authoritative_graph_version(persistence, &graph_fname, core).await?;
        if expected != current {
            return Err(format!(
                "SPARQL_UPDATE_BASE_STALE: graph '{graph}' was planned at version {expected} and is now at {current}"
            ));
        }
    }
    use medulla_server_api_knob_config::mutation_batch::node_stamp::OwnerStamp;
    let writer = match row_owner {
        RowOwner::Principal => Some((principal, OwnerStamp::Never)),
        RowOwner::Agent(agent) => Some((agent, OwnerStamp::Always)),
        RowOwner::Stamped => None,
    };
    let staged_writer = writer
        .filter(|_| tenant != medulla_mutation_types::mutation_scope::RESERVED_SYSTEM_TENANT)
        .map(|(writer, owner)| {
            medulla_server_api_knob_config::mutation_batch::node_stamp::NodeWriter {
                principal: Some(writer),
                tenant,
                owner,
            }
        });
    let (row_delta, descriptor, methods, state_msgpack) = stage_internal_graph(
        base_snapshot,
        source_version,
        methods,
        strict_promotion,
        governance_system,
        staged_writer.as_ref(),
        (row_owner != RowOwner::Stamped).then_some(&MetadataCaller {
            principal: Some(principal),
            tenant,
        }),
    )?;
    let created_at_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let mut batch = compile_methods_with_source_dirty(
        CompileBatch {
            status_writer: medulla_types::edit_machine::StatusWriter::Caller,
            batch_id,
            request_id,
            attempt_nonce,
            principal: Some(principal),
            tenant,
            graph,
            placement_epoch: 0,
            idempotency_key: batch_id,
            expected_graph_version: Some(source_version),
            fencing_token: None,
            created_at_ms,
            default_surface: MutationSurface::Job,
            authoritative_state: Some(descriptor.clone()),
        },
        methods,
        Vec::new(),
        SourceDirtyBasis::RowDelta {
            operations: row_delta.operations(),
            replaces_existing_node: row_delta.replaces_existing_node(),
        },
    )?;
    batch.mark_record_writes(writes_of(governance_system));
    let result_msgpack = rmp_serde::to_vec_named(result).map_err(|error| error.to_string())?;
    Ok(PreparedInternalGraphCommit {
        persistence,
        core,
        graph_fname,
        source_version,
        created_at_ms,
        batch,
        result_msgpack,
        row_delta,
        state_msgpack,
        descriptor,
    })
}

async fn commit_prepared_internal_graph(
    prepared: PreparedInternalGraphCommit<'_>,
) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, String> {
    let PreparedInternalGraphCommit {
        persistence,
        core,
        graph_fname,
        source_version,
        created_at_ms,
        batch,
        result_msgpack,
        row_delta,
        state_msgpack,
        descriptor,
    } = prepared;
    let committed = persistence
        .commit_mutation_batch_state(StagedStateCommit {
            graph_fname: &graph_fname,
            batch: &batch,
            authoritative_state_msgpack: state_msgpack,
            result_msgpack: Some(&result_msgpack),
            committed_at_ms: created_at_ms,
            // Preserves this function's existing behavior: internal coordinator
            // write-sets are policy-audited.
            audited: true,
            // Internal coordinator write-sets carry no served-method origin: their
            // rows are judged without one (MEDULLA-UNIFIED-DATA-PLANE-R030.4).
            origin_method: None,
        })
        .await?;
    committed.validate()?;
    if committed.replayed {
        let (snapshot, version) = persistence
            .read_authoritative_graph_snapshot(&graph_fname)
            .await?
            .ok_or_else(|| "committed internal graph image is missing".to_string())?;
        install_validated_internal_replay_snapshot(core, snapshot, version, &descriptor)?;
    } else {
        crate::mutation::publish_committed_row_delta(
            persistence,
            &graph_fname,
            core,
            &row_delta,
            source_version,
        )
        .await?;
        match (
            committed.record.committed_version.graph_target(),
            row_delta.preserves_node_derived_indexes(),
        ) {
            (Some(version), true) => {
                core.mark_dirty_at_preserving_indexes(version);
            }
            (Some(version), false) => {
                core.mark_dirty_at(version);
            }
            (None, true) => core.mark_dirty_preserving_indexes(),
            (None, false) => core.mark_dirty(),
        }
    }
    Ok(committed)
}
/// A digest of everything a [`crate::graph::GraphSnapshot`] persists, in a
/// CANONICAL order, but its embedding space, which [`serves_image`] compares.
fn canonical_graph_image_digest(
    snapshot: &medulla_graph_core::graph::GraphSnapshot,
) -> Result<String, String> {
    let mut nodes: Vec<(&str, &[u8])> = snapshot
        .nodes
        .iter()
        .map(|(node_id, properties)| (node_id.as_str(), properties.as_slice()))
        .collect();
    nodes.sort_unstable();
    let mut edges: Vec<(&str, &str, &[u8])> = snapshot
        .edges
        .iter()
        .map(|(source, target, properties)| {
            (source.as_str(), target.as_str(), properties.as_slice())
        })
        .collect();
    edges.sort_unstable();
    let mut embeddings = snapshot.semantic_store.embeddings_snapshot();
    embeddings.sort_by(|left, right| left.0.cmp(&right.0));
    let canonical = (
        snapshot.schema_version,
        &snapshot.schema_sources,
        nodes,
        edges,
        embeddings,
    );
    let bytes = rmp_serde::to_vec(&canonical)
        .map_err(|error| format!("canonical graph image encode failed: {error}"))?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

/// Whether the serving image holds exactly what the `durable` one does. A space that only the
/// serving store declares is no difference: a generation graph declares its space there when it
/// becomes resident (MEDULLA-DECISION-ENGINE-R174.2). A space the durable image names must match.
fn serves_image(
    serving: &medulla_graph_core::graph::GraphSnapshot,
    durable: &medulla_graph_core::graph::GraphSnapshot,
) -> Result<bool, String> {
    let space = durable.semantic_store.space();
    if space.is_some() && serving.semantic_store.space() != space {
        return Ok(false);
    }
    Ok(canonical_graph_image_digest(serving)? == canonical_graph_image_digest(durable)?)
}

pub(super) fn install_validated_internal_replay_snapshot(
    core: &GraphCore,
    snapshot: medulla_graph_core::graph::GraphSnapshot,
    version: u64,
    descriptor: &MutationStateDescriptor,
) -> Result<(), String> {
    if descriptor.algorithm != medulla_kernel::graph_delta::ROW_DELTA_ALGORITHM
        || version < descriptor.target_graph_version
    {
        return Err(
            "committed internal graph image does not match its state transition".to_string(),
        );
    }
    let current = core.version();
    if current == descriptor.source_graph_version && version == descriptor.target_graph_version {
        return install_replay_at_source(core, snapshot, version, descriptor);
    }
    if current == descriptor.target_graph_version && version == descriptor.target_graph_version {
        return verify_current_replay(core, snapshot);
    }
    if current > descriptor.target_graph_version && version >= current {
        return verify_newer_replay(core, snapshot);
    }
    Err("serving graph version cannot accept the committed replay".to_string())
}

fn install_replay_at_source(
    core: &GraphCore,
    snapshot: medulla_graph_core::graph::GraphSnapshot,
    version: u64,
    descriptor: &MutationStateDescriptor,
) -> Result<(), String> {
    let since = core.writes_seen();
    let delta = medulla_kernel::graph_delta::GraphRowDelta::between(&core.snapshot(), &snapshot)?;
    let bytes = delta.to_msgpack()?;
    if hex::encode(Sha256::digest(bytes)) != descriptor.digest {
        return Err("committed internal graph image does not match its state digest".to_string());
    }
    if core.install_read_snapshot(snapshot, version, &since)? {
        return Ok(());
    }
    Err("serving graph version cannot accept the committed replay".to_string())
}

fn verify_current_replay(
    core: &GraphCore,
    snapshot: medulla_graph_core::graph::GraphSnapshot,
) -> Result<(), String> {
    if !serves_image(&core.snapshot(), &snapshot)? {
        return Err("serving graph image differs from its committed replay".to_string());
    }
    Ok(())
}

fn verify_newer_replay(
    core: &GraphCore,
    snapshot: medulla_graph_core::graph::GraphSnapshot,
) -> Result<(), String> {
    if !serves_image(&core.snapshot(), &snapshot)? {
        return Err("serving graph image differs from its newer authoritative state".to_string());
    }
    Ok(())
}
pub(super) fn apply_projectable_method(core: &GraphCore, method: &Method) -> Result<(), String> {
    match method {
        Method::AddNode {
            node_id,
            properties_msgpack,
        } => {
            core.add_node(node_id.clone(), properties_msgpack.clone());
            Ok(())
        }
        // A node that is stored stays as it is.
        Method::CreateNodeIfAbsent {
            node_id,
            properties_msgpack,
        } => {
            core.create_node_if_absent(node_id.clone(), properties_msgpack.clone());
            Ok(())
        }
        Method::RemoveNode { node_id } => {
            core.remove_node(node_id.clone());
            Ok(())
        }
        Method::AddEdge {
            source_id,
            target_id,
            properties_msgpack,
        } => core.add_edge(
            source_id.clone(),
            target_id.clone(),
            properties_msgpack.clone(),
        ),
        Method::RemoveEdge {
            source_id,
            target_id,
            relationship,
        } => {
            core.remove_edge_scoped(
                source_id.clone(),
                target_id.clone(),
                relationship.as_deref(),
            );
            Ok(())
        }
        Method::CompareAndSetNodeFields {
            node_id,
            conditions_msgpack,
            updates_msgpack,
        } => {
            // Match the staged-transaction contract: malformed maps or a failed
            // predicate are a no-op CAS, not a partial child-batch failure.
            if let (Ok(conditions), Ok(updates)) = (
                medulla_types::msgpack::decode_property_object(conditions_msgpack),
                medulla_types::msgpack::decode_property_object(updates_msgpack),
            ) {
                let _ = core.compare_and_set_fields(node_id, &conditions, &updates);
            }
            Ok(())
        }
        // A batch writes through the same atomic path as a served `BatchUpdate`, so the
        // staged image holds the rows (and vectors) the committed row delta carries.
        Method::BatchUpdate { operations_msgpack } => {
            medulla_graph_algos::algorithms::batch_update(core, operations_msgpack).map(|_| ())
        }
        Method::ClearGraph => {
            core.clear();
            Ok(())
        }
        Method::FromMsgpack { msgpack } => core.from_msgpack(msgpack),
        // Vectors live in the semantic store beside the snapshot; the committed row delta
        // carries them, so the staged image must hold them for its digest to match.
        Method::AddEmbedding { node_id, embedding } => {
            if embedding.is_empty() || embedding.iter().any(|x| !x.is_finite()) {
                return Err(format!("embedding for '{node_id}' is not a finite vector"));
            }
            core.semantic_store
                .write()
                .add_embedding(node_id.clone(), embedding.clone())
                .map_err(|error| format!("embedding for '{node_id}': {error}"))
        }
        #[cfg(feature = "epistemic")]
        Method::RecomputeMaterialization { .. } => Ok(()),
        _ => Err("internal graph MutationBatch contains a non-projectable method".to_string()),
    }
}

/// An ordered, re-openable set of staged segments, each one an encoded
/// [`medulla_kernel::graph_delta::GraphRowDelta`] of at most `MAX_MUTATION_WRITE_BYTES`
/// (MEDULLA-DURABLE-KERNEL-R879.3). Every [`Self::open`] yields a fresh reader over the same
/// segments in the same order, so the digest pass and the commit pass each read them once.
pub trait StagedSegmentSet: Send + Sync {
    fn open(&self) -> Result<Box<dyn medulla_kernel::graph_delta::StagedDeltaSource>, String>;

    /// Whether a segment writes one of the rows `changed`, or an edge that ends at one.
    fn meets(&self, changed: &ChangedRows) -> bool;
}

impl<T: StagedSegmentSet + ?Sized> StagedSegmentSet for &T {
    fn open(&self) -> Result<Box<dyn medulla_kernel::graph_delta::StagedDeltaSource>, String> {
        (**self).open()
    }

    fn meets(&self, changed: &ChangedRows) -> bool {
        (**self).meets(changed)
    }
}

/// One staged graph commit (MEDULLA-DURABLE-KERNEL-R879.3). The staged operations are the
/// segments of `segments`; with `replace` the stored rows are removed first, in the same
/// transaction, so the result is exactly the staged graph.
pub struct StagedGraphCommitRequest<'a> {
    pub persistence: Option<&'a Arc<dyn PersistenceBackend>>,
    /// The serving state: the commit evicts the graph's resident core itself, so a read after
    /// it materializes the committed rows and no caller can leave a stale core behind.
    pub state: &'a Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
    pub origin: super::CommitOrigin<'a>,
    pub graph: &'a str,
    pub tenant: &'a str,
    pub batch_id: &'a str,
    pub result: &'a ResultPayload,
    /// Dropped with the commit: a graph that stays in memory then takes the committed rows, and
    /// both together would hold every row twice.
    pub segments: Box<dyn StagedSegmentSet + 'a>,
    pub replace: bool,
    /// True in a deployment with a Raft group or a placement catalog.
    pub clustered: bool,
    /// The knob `graph.staged_commit_max_bytes`.
    pub max_total_bytes: u64,
    /// Whether the writer is a System identity, which alone may write a governance record
    /// (MEDULLA-IDENTITY-R760.8). Every segment of a commit by any other writer is judged.
    pub governance_system: bool,
    /// The rows the segments were built from.
    pub base: &'a super::StagedBase,
    /// The writer of the commit as it stands when this is asked.
    pub writer_now: &'a super::WriterNow<'a>,
    /// Whether the content was judged as a whole, by the integrity policy of the graph. A row
    /// that has changed since could change that answer.
    pub judged_whole: bool,
}

/// Stored nodes read per page of the base read, and so the most base rows resident at once.
pub const STAGED_BASE_PAGE_ROWS: usize = 4096;

fn staged_refusal(code: medulla_types_contract::contract::ServerErrorCode, detail: &str) -> String {
    format!("{}: {detail}", code.as_str())
}

/// The removal segments, then the staged segments, as the one source of the commit.
struct ChainedSource {
    removals: Option<super::SpillReader>,
    staged: Box<dyn medulla_kernel::graph_delta::StagedDeltaSource>,
    max_total_bytes: u64,
}

impl medulla_kernel::graph_delta::StagedDeltaSource for ChainedSource {
    fn next_segment(&mut self) -> Result<Option<Vec<u8>>, String> {
        if let Some(removals) = self.removals.as_mut() {
            if let Some(segment) = removals.next_segment()? {
                return Ok(Some(segment));
            }
            self.removals = None;
        }
        self.staged.next_segment()
    }

    fn max_total_bytes(&self) -> u64 {
        self.max_total_bytes
    }
}

/// A source with no segments: a replay answers the stored commit without reading any.
struct NoSegments;

impl medulla_kernel::graph_delta::StagedDeltaSource for NoSegments {
    fn next_segment(&mut self) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }

    fn max_total_bytes(&self) -> u64 {
        0
    }
}

fn removal_segment(node_ids: &[String]) -> Result<Vec<u8>, String> {
    let before = {
        let mut snapshot = GraphCore::new().snapshot();
        for node_id in node_ids {
            snapshot
                .nodes
                .push((node_id.clone(), std::sync::Arc::new(Vec::new())));
        }
        snapshot
    };
    medulla_kernel::graph_delta::GraphRowDelta::between(&before, &GraphCore::new().snapshot())?
        .to_msgpack()
}

/// Read the stored graph one page at a time and write the removal of each page's nodes to the
/// spill, adding every segment to the running digest. Removing a node removes its edges, so
/// no edge is read into a removal. Never more than one page of ids is resident.
async fn spill_base_removals(
    persistence: &Arc<dyn PersistenceBackend>,
    staging: &std::path::Path,
    graph_fname: &str,
    digest: &mut medulla_kernel::graph_delta::SegmentDigest,
    batch_id: &str,
    max_total_bytes: u64,
    governance_system: bool,
) -> Result<Option<super::SegmentSpill>, String> {
    let path = staging.join(format!(
        "removal-{}.spill",
        hex::encode(Sha256::digest(batch_id.as_bytes()))
    ));
    let mut spill = super::SegmentSpill::create(path)?;
    let mut cursor: Option<medulla_core::registry::MaterializeCursor> = None;
    let mut wrote = false;
    loop {
        let backend = Arc::clone(persistence);
        let name = graph_fname.to_string();
        let resume = cursor.clone();
        let page = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            backend.read_graph_material_page_blocking(&name, resume, STAGED_BASE_PAGE_ROWS)
        })
        .await
        .map_err(|error| error.to_string())??;
        let Some(page) = page else { break };
        // MEDULLA-IDENTITY-R760.8: a replace removes every stored row, so each stored
        // governance record it would remove is judged as a removal.
        for (id, blob) in &page.nodes {
            medulla_row_guards::governance_guard::refuse_governance_removal(
                id,
                blob,
                governance_system,
            )?;
        }
        let ids: Vec<String> = page.nodes.into_iter().map(|(id, _)| id).collect();
        if !ids.is_empty() {
            let segment = removal_segment(&ids)?;
            digest.push(&segment)?;
            if digest.bytes() > max_total_bytes {
                return Err(staged_refusal(
                    medulla_types_contract::contract::ServerErrorCode::StagedCommitTooLarge,
                    "the stored graph removal alone passes the staged commit limit",
                ));
            }
            spill.push(&segment)?;
            wrote = true;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    spill.finish()?;
    Ok(wrote.then_some(spill))
}

/// Bytes of rows a store writes in a second at least, for the time a refused writer is told.
const WRITTEN_BYTES_PER_SECOND: u64 = 5 * 1024 * 1024;

/// The rows of a staged commit after their judgement.
struct Judged {
    /// The graph and the rights they were judged against.
    standing: super::staged_base::Standing,
    digest: medulla_kernel::graph_delta::SegmentDigest,
    /// What a replace removes.
    removals: Option<super::SegmentSpill>,
}

/// The graph as it is now, when the rows of `request` still stand on it.
async fn standing_of(
    request: &StagedGraphCommitRequest<'_>,
    persistence: &Arc<dyn PersistenceBackend>,
) -> Result<super::staged_base::Standing, super::StagedCommitError> {
    // A replace removes what the caller saw, so any other row stops it.
    let untouched = |changed: &ChangedRows| {
        !request.replace && !request.judged_whole && !request.segments.meets(changed)
    };
    let standing = request
        .base
        .compare(
            request.state,
            persistence,
            request.graph,
            &untouched,
            request.writer_now,
        )
        .await?;
    if request.replace {
        standing.judge_clear(request.graph)?;
    }
    Ok(standing)
}

/// Judge every row of `request` against `standing`, and fix the digest of the commit.
async fn judge_commit(
    request: &StagedGraphCommitRequest<'_>,
    persistence: &Arc<dyn PersistenceBackend>,
    graph_fname: &str,
    standing: super::staged_base::Standing,
) -> Result<Judged, super::StagedCommitError> {
    let mut digest = medulla_kernel::graph_delta::SegmentDigest::new();
    let removals = if request.replace {
        let staging = persistence.staging_dir().ok_or_else(|| {
            "a staged replace needs the store's staging directory, which this backend lacks"
                .to_string()
        })?;
        spill_base_removals(
            persistence,
            &staging,
            graph_fname,
            &mut digest,
            request.batch_id,
            request.max_total_bytes,
            request.governance_system,
        )
        .await?
    } else {
        None
    };
    let mut counted = request.segments.open()?;
    while let Some(segment) = counted.next_segment()? {
        digest.push(&segment)?;
        // MEDULLA-IDENTITY-R760.8, R760.24: the digest binds these bytes to what commits, so
        // judging each segment here judges the commit.
        let delta = medulla_kernel::graph_delta::GraphRowDelta::from_msgpack(&segment)?;
        let rows = medulla_row_guards::sealed_guard::RowsOfWrites::read(
            standing.rows(),
            delta.operations(),
        )?;
        medulla_row_guards::governance_guard::refuse_governance_segment(
            delta.operations(),
            &rows,
            request.governance_system,
        )?;
        crate::mutation::refuse_moved_states(standing.rows(), &rows, delta.operations())?;
        standing.judge_rows(request.graph, &delta)?;
        if digest.bytes() > request.max_total_bytes {
            return Err(staged_refusal(
                medulla_types_contract::contract::ServerErrorCode::StagedCommitTooLarge,
                &format!(
                    "a staged commit may hold {} bytes (knob graph.staged_commit_max_bytes)",
                    request.max_total_bytes
                ),
            )
            .into());
        }
    }
    drop(counted);
    Ok(Judged {
        standing,
        digest,
        removals,
    })
}

/// Commit a staged graph delta (MEDULLA-DURABLE-KERNEL-R879.3): the stored graph is read by
/// page and never whole, the staged segments are read once to fix the digest and once by the
/// commit, and the one owner transaction of
/// `PersistenceBackend::commit_mutation_batch_state_segments` applies them. A commit over the
/// single-write budget refuses in a clustered deployment before any write (R879.4). The
/// resident core is evicted here, after the commit, so the next read materializes the new
/// rows page by page; the spill lives under the store's `staging` directory and is removed
/// on success, on failure and at the next open. A batch id already committed answers the stored commit (R879.5).
pub async fn commit_staged_graph_delta(
    request: StagedGraphCommitRequest<'_>,
) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, super::StagedCommitError> {
    use medulla_kernel::graph_delta::ROW_DELTA_SEGMENTED_ALGORITHM;
    let persistence = request
        .persistence
        .ok_or_else(|| "a staged graph commit requires an authoritative backend".to_string())?;
    let principal = request
        .origin
        .principal
        .ok_or_else(|| "a staged graph commit requires a verified principal".to_string())?;
    let graph_fname = medulla_kernel::persist::sanitize(request.graph);
    let began = std::time::Instant::now();
    // The rows are judged before the lane is taken, so that the other writers of the graph wait for
    // the transaction only (MEDULLA-FEDERATED-QUERY-R747.10).
    let judged = match persistence
        .read_mutation_batch(&graph_fname, request.batch_id)
        .await?
    {
        Some(_) => None,
        None => match standing_of(&request, persistence).await {
            Ok(standing) => judge_commit(&request, persistence, &graph_fname, standing)
                .await
                .ok(),
            Err(_) => None,
        },
    };
    let bytes = judged.as_ref().map_or(0, |judged| judged.digest.bytes());
    let _closed = medulla_server_api_knob_config::routed_write_coalescer::close_lane(
        request.graph,
        std::time::Duration::from_secs(bytes / WRITTEN_BYTES_PER_SECOND),
    );
    let closed_at = began.elapsed();
    let _graph_guard = lock_graph(request.graph).await;
    let tenant = request.tenant;
    let created_at_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let result_msgpack =
        rmp_serde::to_vec_named(request.result).map_err(|error| error.to_string())?;
    let compile = |descriptor: MutationStateDescriptor,
                   source: u64,
                   basis: SourceDirtyBasis<'_>|
     -> Result<_, String> {
        let method = Method::ApplyMutation {
            event_type: "authoritative_state_operation".to_string(),
            query: format!("sha256:{}", descriptor.digest),
            idempotency_key: None,
        };
        let mut batch = compile_methods_with_source_dirty(
            CompileBatch {
                status_writer: medulla_types::edit_machine::StatusWriter::Caller,
                batch_id: request.batch_id,
                request_id: request.origin.request_id,
                attempt_nonce: None,
                principal: Some(principal),
                tenant,
                graph: request.graph,
                placement_epoch: 0,
                idempotency_key: request.batch_id,
                expected_graph_version: Some(source),
                fencing_token: None,
                created_at_ms,
                default_surface: MutationSurface::Job,
                authoritative_state: Some(descriptor),
            },
            vec![method],
            Vec::new(),
            basis,
        )?;
        batch.mark_record_writes(writes_of(request.governance_system));
        Ok(batch)
    };
    let no_segments: medulla_kernel::graph_delta::StagedDeltaHandle =
        Arc::new(std::sync::Mutex::new(Box::new(NoSegments)));

    // R879.5: a batch id that already committed answers the stored commit and reads no segment.
    if let Some(record) = persistence
        .read_mutation_batch(&graph_fname, request.batch_id)
        .await?
    {
        validate_internal_replay_tenant(&record, tenant)?;
        let descriptor = record
            .batch
            .authoritative_state
            .clone()
            .ok_or_else(|| "a staged commit receipt has no state descriptor".to_string())?;
        if descriptor.algorithm != ROW_DELTA_SEGMENTED_ALGORITHM {
            return Err("batch id belongs to a commit that is not a staged commit".into());
        }
        let source = descriptor.source_graph_version;
        let probe = compile(
            descriptor,
            source,
            SourceDirtyBasis::Recorded(recorded_source_dirty_input(&record.batch)),
        )?;
        let committed = persistence
            .commit_mutation_batch_state_segments(
                &graph_fname,
                &probe,
                no_segments,
                None,
                created_at_ms,
                true,
            )
            .await?;
        if !committed.replayed {
            return Err("a staged commit replay probe unexpectedly committed fresh work".into());
        }
        if committed.record.result_msgpack.as_deref() != Some(result_msgpack.as_slice()) {
            return Err("a staged commit receipt has a conflicting terminal result".into());
        }
        return Ok(committed);
    }

    let standing = standing_of(&request, persistence).await?;
    let Judged {
        digest, removals, ..
    } = match judged.filter(|earlier| standing.is_as(&earlier.standing)) {
        Some(earlier) => earlier,
        // Rows or rights have changed since, or the first judgement refused: this one counts.
        None => judge_commit(&request, persistence, &graph_fname, standing).await?,
    };
    if request.clustered
        && digest.bytes() > medulla_mutation_types::mutation_scope::MAX_MUTATION_WRITE_BYTES as u64
    {
        return Err(staged_refusal(
            medulla_types_contract::contract::ServerErrorCode::RdfBulkCommitClusteredUnsupported,
            "a clustered deployment does not replicate a staged commit over the single-write budget",
        )
.into());
    }
    let source_version = persistence
        .read_mutation_graph_version(&graph_fname)
        .await?
        .unwrap_or(0);
    let descriptor = MutationStateDescriptor {
        algorithm: ROW_DELTA_SEGMENTED_ALGORITHM.to_string(),
        digest: digest.finish(),
        source_graph_version: source_version,
        target_graph_version: source_version
            .checked_add(1)
            .ok_or_else(|| "authoritative graph version overflow".to_string())?,
    };
    let batch = compile(
        descriptor,
        source_version,
        SourceDirtyBasis::RowDelta {
            operations: &[],
            replaces_existing_node: request.replace,
        },
    )?;
    let removal_reader = match &removals {
        Some(spill) => Some(spill.open()?),
        None => None,
    };
    let source: medulla_kernel::graph_delta::StagedDeltaHandle =
        Arc::new(std::sync::Mutex::new(Box::new(ChainedSource {
            removals: removal_reader,
            staged: request.segments.open()?,
            max_total_bytes: request.max_total_bytes,
        })));
    let judged = began.elapsed();
    let written = persistence
        .commit_mutation_batch_state_segments(
            &graph_fname,
            &batch,
            source,
            Some(&result_msgpack),
            created_at_ms,
            true,
        )
        .await;
    let committed = match written {
        Ok(committed) => committed,
        // An answer can be lost behind the transaction; then the ledger holds the batch.
        Err(error) => match persistence
            .read_mutation_batch(&graph_fname, request.batch_id)
            .await
        {
            Ok(Some(record)) => medulla_protocol_types::mutation_batch::MutationBatchCommit {
                identity: record.identity.clone(),
                record,
                replayed: false,
            },
            Ok(None) | Err(_) => return Err(error.into()),
        },
    };
    let written = began.elapsed();
    drop(request.segments);
    show_staged_commit(request.state, persistence, request.graph, &graph_fname).await;
    // The answer says that the import has ended, so what it freed has gone back by then.
    give_back_import_memory().await;
    tracing::info!(
        judged_ms = judged.as_millis() as u64,
        transaction_ms = (written - judged).as_millis() as u64,
        shown_ms = (began.elapsed() - written).as_millis() as u64,
        closed_ms = (began.elapsed() - closed_at).as_millis() as u64,
        "staged commit written"
    );
    committed.validate()?;
    Ok(committed)
}

/// Give back what a staged commit freed (MEDULLA-DURABLE-KERNEL-R086.15). A step that fails leaves
/// the memory where it is.
async fn give_back_import_memory() {
    if let Err(error) = medulla_server_api::api::dispatch_support::give_back_after_import().await {
        tracing::warn!(error = %error, "memory that a staged commit freed was not given back");
    }
}

/// The stored rows of a graph in a new core, read page by page, with their version. The caller
/// holds the lane of the graph; a version that moves between two pages refuses all the same. A row
/// that `shown` has too is held once.
fn load_beside(
    persistence: &Arc<dyn PersistenceBackend>,
    shown: &GraphCore,
    graph: &str,
    graph_fname: &str,
) -> Result<(GraphCore, u64), String> {
    let filled = GraphCore::new();
    let (mut cursor, mut version) = (None, None);
    loop {
        let page = persistence
            .read_graph_material_page_blocking(graph_fname, cursor, STAGED_BASE_PAGE_ROWS)?
            .ok_or_else(|| "the image of a staged commit is missing".to_string())?;
        if let Some(read) = page.source_snapshot_version {
            if *version.get_or_insert(read) != read {
                return Err("the stored graph changed while it was loaded".to_string());
            }
        }
        medulla_core::registry::apply_material_page(graph, &filled, &page);
        filled.share_rows_with(
            shown,
            page.nodes.iter().map(|(id, _)| id.as_str()),
            page.edges
                .iter()
                .map(|(from, to, _)| (from.as_str(), to.as_str())),
        );
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    let version = version.ok_or_else(|| "the stored graph names no version".to_string())?;
    Ok((filled, version))
}

/// Bring the memory of a graph to what a staged commit wrote. The commit wrote rows the resident
/// core does not hold, so the graph leaves memory and the next read materializes the committed
/// rows page by page. The commons stays: its new rows are loaded page by page beside the old ones
/// and take their place at once. It leaves memory like the others when that fails: the commit has
/// landed, so a failure here is no refusal.
async fn show_staged_commit(
    state: &Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
    persistence: &Arc<dyn PersistenceBackend>,
    graph: &str,
    graph_fname: &str,
) {
    let kept = {
        let mut state = state.write().await;
        let left = state.registry.evict_resident(graph);
        state.registry.handle(graph).filter(|_| !left)
    };
    let Some(kept) = kept else { return };
    // What the commit freed goes back first, so the rows do not come on top of it.
    give_back_import_memory().await;
    let shown = {
        let (backend, core) = (Arc::clone(persistence), Arc::clone(&kept.core));
        let (graph, name) = (graph.to_string(), graph_fname.to_string());
        medulla_kernel::kernel::dispatch_support::spawn_blocking(move || loop {
            let since = core.writes_seen();
            let (filled, version) = load_beside(&backend, &core, &graph, &name)?;
            if core.install_loaded_core(filled, version, &since) {
                return Ok::<_, String>(());
            }
        })
        .await
        .map_err(|error| error.to_string())
        .and_then(|shown| shown)
    };
    if let Err(error) = shown {
        use medulla_kernel::lock_recovery::WriteRecovery as _;
        tracing::error!(error = %error, "a staged commit landed and its graph is loaded again");
        let mut state = state.write().await;
        if let Some(manifest) = state.registry.materialization_handle(graph) {
            manifest
                .write_recovering("the manifest of a graph a staged commit wrote")
                .fail(true);
        }
        state.registry.evict_resident_if_current(&kept);
    }
}

#[cfg(test)]
mod lane_tests {
    use super::lock_txn_coordinator;
    use medulla_server_api_knob_config::{
        routed_write_coalescer::lock_graph, routed_write_coalescer::lock_stripe,
    };

    /// A Commit holds its coordinator lane and then its graph lane. A parent id
    /// that shares the graph's stripe must not wait on that graph lane.
    // spec: MEDULLA-DURABLE-KERNEL-R065.1
    #[tokio::test]
    async fn coordinator_lane_never_waits_on_a_colliding_graph_lane() {
        let graph = "__commons__";
        let colliding = (0u64..)
            .map(|n| format!("txn-parent-{n}"))
            .find(|id| lock_stripe(id) == lock_stripe(graph))
            .expect("some parent id shares the graph stripe");
        let _graph_lane = lock_graph(graph).await;
        let coordinator = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            lock_txn_coordinator(&colliding),
        )
        .await;
        assert!(
            coordinator.is_ok(),
            "coordinator lane {colliding} waited on the {graph} graph lane"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_kernel::graph_delta::{
        GraphRowDelta, SegmentDigest, StagedDeltaSource, ROW_DELTA_SEGMENTED_ALGORITHM,
    };
    use medulla_protocol_types::mutation_batch::{
        MutationBatch, MutationBatchCommit, MutationBatchRecord, MutationBatchStatus,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex as StdMutex;

    /// A backend that serves the stored graph by page only: the whole-image read is the
    /// trait default, which refuses, so a commit that loaded the graph whole would fail.
    struct StagedProbe {
        pages: Vec<Vec<String>>,
        page_reads: AtomicUsize,
        largest_page: AtomicUsize,
        commits: AtomicUsize,
        stored: StdMutex<Option<MutationBatchRecord>>,
        drained: StdMutex<Vec<Vec<u8>>>,
        staging: std::path::PathBuf,
    }

    impl StagedProbe {
        fn new(pages: Vec<Vec<String>>) -> Arc<Self> {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let staging = std::env::temp_dir().join(format!(
                "medulla-staged-probe-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::SeqCst)
            ));
            Arc::new(Self {
                staging,
                pages,
                page_reads: AtomicUsize::new(0),
                largest_page: AtomicUsize::new(0),
                commits: AtomicUsize::new(0),
                stored: StdMutex::new(None),
                drained: StdMutex::new(Vec::new()),
            })
        }
    }

    #[async_trait::async_trait]
    impl PersistenceBackend for StagedProbe {
        async fn read_mutation_graph_version(&self, _: &str) -> Result<Option<u64>, String> {
            Ok(Some(3))
        }

        async fn read_mutation_batch(
            &self,
            _: &str,
            _: &str,
        ) -> Result<Option<MutationBatchRecord>, String> {
            Ok(self.stored.lock().unwrap().clone())
        }

        fn read_graph_material_page_blocking(
            &self,
            _: &str,
            cursor: Option<medulla_core::registry::MaterializeCursor>,
            _: usize,
        ) -> Result<Option<medulla_core::registry::MaterialPage>, String> {
            self.page_reads.fetch_add(1, Ordering::SeqCst);
            let index = cursor.map_or(0, |cursor| cursor.node_offset);
            let Some(ids) = self.pages.get(index) else {
                return Ok(None);
            };
            self.largest_page.fetch_max(ids.len(), Ordering::SeqCst);
            Ok(Some(medulla_core::registry::MaterialPage {
                nodes: ids.iter().map(|id| (id.clone(), Vec::new())).collect(),
                next_cursor: (index + 1 < self.pages.len()).then(|| {
                    medulla_core::registry::MaterializeCursor {
                        node_offset: index + 1,
                        ..Default::default()
                    }
                }),
                ..Default::default()
            }))
        }

        async fn commit_mutation_batch_state_segments(
            &self,
            _: &str,
            batch: &MutationBatch,
            segments: medulla_kernel::graph_delta::StagedDeltaHandle,
            result_msgpack: Option<&[u8]>,
            committed_at_ms: u64,
            _: bool,
        ) -> Result<MutationBatchCommit, String> {
            let identity = batch.identity.clone();
            if let Some(record) = self.stored.lock().unwrap().clone() {
                return Ok(MutationBatchCommit {
                    record,
                    identity,
                    replayed: true,
                });
            }
            self.commits.fetch_add(1, Ordering::SeqCst);
            let mut digest = SegmentDigest::new();
            let mut source = segments.lock().unwrap();
            while let Some(segment) = source.next_segment()? {
                digest.push(&segment)?;
                self.drained.lock().unwrap().push(segment);
            }
            let descriptor = batch.authoritative_state.clone().unwrap();
            assert_eq!(descriptor.algorithm, ROW_DELTA_SEGMENTED_ALGORITHM);
            assert_eq!(
                digest.finish(),
                descriptor.digest,
                "the digest covers every segment"
            );
            let record = MutationBatchRecord {
                batch: batch.clone(),
                identity: identity.clone(),
                status: MutationBatchStatus::Committed,
                committed_version:
                    medulla_mutation_types::mutation_scope::CommittedVersion::Graph {
                        source: descriptor.source_graph_version,
                        target: descriptor.target_graph_version,
                    },
                result_msgpack: result_msgpack.map(<[u8]>::to_vec),
                committed_at_ms,
            };
            *self.stored.lock().unwrap() = Some(record.clone());
            Ok(MutationBatchCommit {
                record,
                identity,
                replayed: false,
            })
        }

        fn staging_dir(&self) -> Option<std::path::PathBuf> {
            Some(self.staging.clone())
        }

        fn shutdown(&self) {}
    }

    fn spills(backend: &StagedProbe) -> usize {
        std::fs::read_dir(&backend.staging).map_or(0, Iterator::count)
    }

    /// The serving state with `staged-graph` resident, as a served graph is before a commit.
    fn serving_state() -> Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>> {
        let mut state = medulla_server_api::state::ServerState::new_for_test(
            "staged-test-secret",
            medulla_server_api::state::ServerState::test_isolation("agent:staged-test"),
        );
        state
            .registry
            .create_graph(
                "staged-graph",
                medulla_protocol_types_result_contract::support_04::GraphType::Global,
                None,
            )
            .unwrap();
        Arc::new(tokio::sync::RwLock::new(state))
    }

    /// The rows as they stand, at the version the probe reports.
    async fn base(
        state: &tokio::sync::RwLock<medulla_server_api::state::ServerState>,
        graph: &str,
    ) -> super::super::StagedBase {
        let core = state.read().await.registry.get(graph).map_or_else(
            || Arc::new(GraphCore::new()),
            |entry| Arc::clone(&entry.core),
        );
        super::super::StagedBase::of(core, Some(3))
    }

    /// Staged segments held in memory; `opens` counts how often they were read.
    struct Segments {
        bytes: Vec<Vec<u8>>,
        opens: AtomicUsize,
    }

    struct SegmentReader(std::vec::IntoIter<Vec<u8>>);

    impl StagedDeltaSource for SegmentReader {
        fn next_segment(&mut self) -> Result<Option<Vec<u8>>, String> {
            Ok(self.0.next())
        }

        fn max_total_bytes(&self) -> u64 {
            u64::MAX
        }
    }

    impl StagedSegmentSet for Segments {
        fn open(&self) -> Result<Box<dyn StagedDeltaSource>, String> {
            self.opens.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(SegmentReader(self.bytes.clone().into_iter())))
        }

        fn meets(&self, changed: &ChangedRows) -> bool {
            self.bytes.iter().any(|bytes| {
                let delta = GraphRowDelta::from_msgpack(bytes).unwrap();
                delta.operations().iter().any(|operation| {
                    matches!(operation, Method::AddNode { node_id, .. }
                        if changed.nodes.contains(node_id))
                })
            })
        }
    }

    fn staged_segment(index: usize) -> Vec<u8> {
        let mut after = GraphCore::new().snapshot();
        for node in 0..2 {
            after.nodes.push((
                format!("new-{index}-{node}"),
                std::sync::Arc::new(
                    rmp_serde::to_vec_named(&serde_json::json!({"n": node})).unwrap(),
                ),
            ));
        }
        GraphRowDelta::between(&GraphCore::new().snapshot(), &after)
            .unwrap()
            .to_msgpack()
            .unwrap()
    }

    // spec: MEDULLA-DECISION-ENGINE-R174.8.4
    #[test]
    fn a_space_only_the_serving_store_declares_is_no_difference() {
        let space = |revision: &str| {
            medulla_index_types::embedding::EmbeddingSpaceRef::pinned(
                "m", revision, "mh", "ph", 3, false,
            )
            .unwrap()
        };
        let image = |declared: Option<&str>, value: f32| {
            let core = GraphCore::new();
            let mut semantic = core.semantic_store.write();
            if let Some(revision) = declared {
                semantic.declare_space(space(revision)).unwrap();
            }
            semantic.add_embedding("a".into(), vec![value; 3]).unwrap();
            drop(semantic);
            core.snapshot()
        };
        let serves = |serving, durable| serves_image(&serving, &durable).unwrap();
        assert!(serves(image(Some("1"), 1.0), image(None, 1.0)));
        assert!(serves(image(Some("1"), 1.0), image(Some("1"), 1.0)));
        assert!(!serves(image(Some("2"), 1.0), image(Some("1"), 1.0)));
        assert!(!serves(image(None, 1.0), image(Some("1"), 1.0)));
        assert!(!serves(image(Some("1"), 2.0), image(None, 1.0)));
    }

    /// A decodable segment of at least `bytes` bytes: one new node with that much text.
    fn bulk_segment(index: usize, bytes: usize) -> Vec<u8> {
        let mut after = GraphCore::new().snapshot();
        after.nodes.push((
            format!("bulk-{index}"),
            std::sync::Arc::new(
                rmp_serde::to_vec_named(&serde_json::json!({"text": "x".repeat(bytes)})).unwrap(),
            ),
        ));
        GraphRowDelta::between(&GraphCore::new().snapshot(), &after)
            .unwrap()
            .to_msgpack()
            .unwrap()
    }

    fn set(bytes: Vec<Vec<u8>>) -> Segments {
        Segments {
            bytes,
            opens: AtomicUsize::new(0),
        }
    }

    async fn run(
        backend: &Arc<StagedProbe>,
        state: &Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
        segments: &Segments,
        replace: bool,
        clustered: bool,
        max_total_bytes: u64,
    ) -> Result<MutationBatchCommit, String> {
        let how = (replace, clustered, max_total_bytes);
        run_on("staged-graph", backend, state, segments, how).await
    }

    async fn run_on(
        graph: &str,
        backend: &Arc<StagedProbe>,
        state: &Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
        segments: &Segments,
        (replace, clustered, max_total_bytes): (bool, bool, u64),
    ) -> Result<MutationBatchCommit, String> {
        let persistence: Arc<dyn PersistenceBackend> = backend.clone();
        let base = base(state, graph).await;
        commit_staged_graph_delta(StagedGraphCommitRequest {
            persistence: Some(&persistence),
            state,
            origin: super::super::CommitOrigin {
                request_id: 1,
                principal: Some("agent:staged-test"),
            },
            graph,
            tenant: "tenant-staged",
            batch_id: "staged-batch-1",
            result: &ResultPayload::Bool(true),
            segments: Box::new(segments),
            replace,
            clustered,
            max_total_bytes,
            governance_system: false,
            base: &base,
            writer_now: &writer,
            judged_whole: false,
        })
        .await
        .map_err(|refusal| refusal.to_string())
    }

    fn removed_ids(segment: &[u8]) -> Vec<String> {
        GraphRowDelta::from_msgpack(segment)
            .unwrap()
            .operations()
            .iter()
            .map(|operation| match operation {
                Method::RemoveNode { node_id } => node_id.clone(),
                other => panic!("a removal segment holds only RemoveNode, not {other:?}"),
            })
            .collect()
    }

    // spec: MEDULLA-FEDERATED-QUERY-R747.8
    #[tokio::test]
    async fn a_commons_that_can_not_be_shown_after_its_commit_is_loaded_again() {
        // The pages of the probe name no version, so the commons can not take them after the commit.
        let backend = StagedProbe::new(vec![vec!["old".to_string()]]);
        let state = serving_state();
        let staged = set(vec![staged_segment(0)]);
        let commit = run_on(
            "__commons__",
            &backend,
            &state,
            &staged,
            (true, false, u64::MAX),
        )
        .await
        .unwrap();
        assert!(!commit.replayed);
        assert_eq!(backend.commits.load(Ordering::SeqCst), 1);
        // The old rows are out of memory and the next access loads the stored ones.
        let state = state.read().await;
        assert!(!state.registry.is_resident("__commons__"));
        assert!(state.registry.prepare_lazy_open("__commons__").is_some());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R879.3
    #[tokio::test]
    async fn a_staged_commit_reads_the_base_by_page_and_never_loads_it_whole() {
        let pages: Vec<Vec<String>> = (0..4)
            .map(|page| (0..3).map(|node| format!("old-{page}-{node}")).collect())
            .collect();
        let backend = StagedProbe::new(pages.clone());
        let state = serving_state();
        let staged = set(vec![staged_segment(0), staged_segment(1)]);

        assert!(state.read().await.registry.is_resident("staged-graph"));
        let commit = run(&backend, &state, &staged, true, false, u64::MAX)
            .await
            .unwrap();
        assert!(!commit.replayed);
        // The commit evicted the resident core itself, and its spill is gone.
        assert!(!state.read().await.registry.is_resident("staged-graph"));
        assert_eq!(spills(&backend), 0, "the spill file is removed on success");

        // The stored rows are read page by page: no page holds more than three of the twelve.
        assert_eq!(backend.page_reads.load(Ordering::SeqCst), 4);
        assert_eq!(backend.largest_page.load(Ordering::SeqCst), 3);

        // The commit received one removal segment per page, then the staged segments.
        let drained = backend.drained.lock().unwrap().clone();
        assert_eq!(drained.len(), 4 + 2);
        let removed: Vec<String> = drained[..4].iter().flat_map(|s| removed_ids(s)).collect();
        let expected: Vec<String> = pages.into_iter().flatten().collect();
        assert_eq!(
            removed, expected,
            "every stored node is removed, in page order"
        );
        assert_eq!(drained[4], staged_segment(0));
        assert_eq!(drained[5], staged_segment(1));

        // Without `replace` the base is never read.
        let append = StagedProbe::new(vec![vec!["untouched".to_string()]]);
        let state = serving_state();
        run(
            &append,
            &state,
            &set(vec![staged_segment(0)]),
            false,
            false,
            u64::MAX,
        )
        .await
        .unwrap();
        assert_eq!(append.page_reads.load(Ordering::SeqCst), 0);
        assert_eq!(append.drained.lock().unwrap().len(), 1);
    }

    fn governance_segment(node_id: &str, label: &str) -> Vec<u8> {
        let mut after = GraphCore::new().snapshot();
        after.nodes.push((
            node_id.to_string(),
            std::sync::Arc::new(
                rmp_serde::to_vec_named(&serde_json::json!({"type": label, "status": "ready"}))
                    .unwrap(),
            ),
        ));
        GraphRowDelta::between(&GraphCore::new().snapshot(), &after)
            .unwrap()
            .to_msgpack()
            .unwrap()
    }

    async fn run_as(
        backend: &Arc<StagedProbe>,
        state: &Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
        segments: &Segments,
        replace: bool,
        system: bool,
    ) -> Result<MutationBatchCommit, String> {
        let persistence: Arc<dyn PersistenceBackend> = backend.clone();
        let base = base(state, "staged-graph").await;
        commit_staged_graph_delta(StagedGraphCommitRequest {
            persistence: Some(&persistence),
            state,
            origin: super::super::CommitOrigin {
                request_id: 1,
                principal: Some("agent:staged-test"),
            },
            graph: "staged-graph",
            tenant: "tenant-staged",
            batch_id: "staged-batch-governance",
            result: &ResultPayload::Bool(true),
            segments: Box::new(segments),
            replace,
            clustered: false,
            max_total_bytes: u64::MAX,
            governance_system: system,
            base: &base,
            writer_now: &writer,
            judged_whole: false,
        })
        .await
        .map_err(|refusal| refusal.to_string())
    }

    /// The writer of these commits, a System identity.
    fn writer(
        state: &medulla_server_api::state::ServerState,
    ) -> Result<medulla_server_api_knob_config::caller_rows::StatementWriter, String> {
        use medulla_server_api_knob_config::{authority_context, caller_rows, carrier};
        let agent = "agent:staged-test";
        let context = authority_context::VerifiedRequestContext::verified_for_test(agent);
        Ok(caller_rows::StatementWriter {
            authority: carrier::GraphReadAuthority::from_verified(&context, &state.isolation)?,
            system: true,
        })
    }

    /// The answer of a commit whose copy was taken before `change`.
    async fn after_a_change(
        replace: bool,
        judged_whole: bool,
        change: impl FnOnce(&GraphCore),
        rights: Result<(), &'static str>,
    ) -> Result<MutationBatchCommit, String> {
        let (state, backend) = (serving_state(), StagedProbe::new(Vec::new()));
        let segments = set(vec![staged_segment(0)]);
        let persistence: Arc<dyn PersistenceBackend> = backend.clone();
        let base = base(&state, "staged-graph").await;
        {
            let state = state.read().await;
            change(&state.registry.get("staged-graph").unwrap().core);
        }
        let result = commit_staged_graph_delta(StagedGraphCommitRequest {
            persistence: Some(&persistence),
            state: &state,
            origin: super::super::CommitOrigin {
                request_id: 1,
                principal: Some("agent:staged-test"),
            },
            graph: "staged-graph",
            tenant: "tenant-staged",
            batch_id: "staged-batch-changed",
            result: &ResultPayload::Bool(true),
            segments: Box::new(&segments),
            replace,
            clustered: false,
            max_total_bytes: u64::MAX,
            governance_system: false,
            base: &base,
            writer_now: &move |state| {
                rights?;
                writer(state)
            },
            judged_whole,
        })
        .await
        .map_err(|refusal| refusal.to_string());
        assert_eq!(result.is_ok(), backend.commits.load(Ordering::SeqCst) == 1);
        result
    }

    // spec: MEDULLA-DURABLE-KERNEL-R879.7
    #[tokio::test]
    async fn a_staged_commit_stands_on_the_rows_and_rights_of_its_commit() {
        let write = |id: &'static str| {
            move |core: &GraphCore| {
                core.add_node(id.to_string(), rmp_serde::to_vec_named(&()).unwrap());
                core.mark_dirty();
            }
        };
        let id = {
            let delta = GraphRowDelta::from_msgpack(&staged_segment(0)).unwrap();
            let Some(Method::AddNode { node_id, .. }) = delta.operations().first() else {
                panic!("a staged segment writes a node");
            };
            &*Box::leak(node_id.clone().into_boxed_str())
        };
        // A version without a changed row, and a row the commit neither reads nor writes.
        after_a_change(true, false, GraphCore::mark_dirty, Ok(()))
            .await
            .unwrap();
        after_a_change(false, true, GraphCore::mark_dirty, Ok(()))
            .await
            .unwrap();
        after_a_change(false, false, write("other"), Ok(()))
            .await
            .unwrap();
        for (replace, judged_whole, changed) in [
            (false, false, id),
            (false, true, "other"),
            (true, false, "other"),
            (true, false, id),
        ] {
            let refusal = after_a_change(replace, judged_whole, write(changed), Ok(()))
                .await
                .unwrap_err();
            assert!(refusal.starts_with("WRITE_CONFLICT: "), "{refusal}");
        }
        // The rights of the writer are asked again once anything has changed.
        let refusal = after_a_change(false, false, write("other"), Err("ACCESS_DENIED: now"))
            .await
            .unwrap_err();
        assert_eq!(refusal, "ACCESS_DENIED: now");
    }

    // spec: MEDULLA-IDENTITY-R760.8
    #[tokio::test]
    async fn a_staged_commit_of_a_governance_record_is_refused_unless_system_writes_it() {
        let state = serving_state();
        let forged = set(vec![
            staged_segment(0),
            governance_segment("receipts:any-id", "ApprovalReceipt"),
        ]);
        let backend = StagedProbe::new(Vec::new());
        let error = run_as(&backend, &state, &forged, false, false)
            .await
            .unwrap_err();
        assert!(
            error.contains("POLICY_DENIED") && error.contains("ApprovalReceipt"),
            "{error}"
        );
        assert_eq!(
            backend.commits.load(Ordering::SeqCst),
            0,
            "nothing was written"
        );
        // By id alone, with no label at all.
        let by_id = set(vec![governance_segment("approval-rule:forged", "Note")]);
        let error = run_as(&backend, &state, &by_id, false, false)
            .await
            .unwrap_err();
        assert!(
            error.contains("POLICY_DENIED") && error.contains("ApprovalRule"),
            "{error}"
        );
        // The System identity commits the same segments.
        run_as(&backend, &state, &forged, false, true)
            .await
            .unwrap();
        assert_eq!(backend.commits.load(Ordering::SeqCst), 1);
    }

    // spec: MEDULLA-IDENTITY-R760.8
    #[tokio::test]
    async fn a_staged_replace_that_would_remove_a_governance_record_is_refused() {
        let state = serving_state();
        let ordinary = set(vec![staged_segment(0)]);
        let backend = StagedProbe::new(vec![vec!["approval-spent:lease-1".to_string()]]);
        let error = run_as(&backend, &state, &ordinary, true, false)
            .await
            .unwrap_err();
        assert!(
            error.contains("POLICY_DENIED") && error.contains("ApprovalSpend"),
            "{error}"
        );
        assert_eq!(backend.commits.load(Ordering::SeqCst), 0);
        assert_eq!(spills(&backend), 0, "a refusal leaves no spill file");
    }

    // spec: MEDULLA-DURABLE-KERNEL-R879.1
    #[tokio::test]
    async fn a_staged_commit_over_the_knob_refuses_before_any_write() {
        let backend = StagedProbe::new(Vec::new());
        let state = serving_state();
        let staged = set(vec![staged_segment(0), staged_segment(1)]);
        let total: u64 = staged.bytes.iter().map(|s| s.len() as u64).sum();
        let error = run(&backend, &state, &staged, false, false, total - 1)
            .await
            .unwrap_err();
        assert!(error.starts_with("STAGED_COMMIT_TOO_LARGE"), "{error}");
        assert_eq!(backend.commits.load(Ordering::SeqCst), 0);
        assert!(backend.stored.lock().unwrap().is_none());
        assert!(
            state.read().await.registry.is_resident("staged-graph"),
            "a refusal leaves the resident core in place"
        );
        run(&backend, &state, &staged, false, false, total)
            .await
            .unwrap();

        // A refusal after the base was spilled removes the spill too.
        let failing = StagedProbe::new(vec![vec!["old".to_string()]]);
        let state = serving_state();
        let error = run(&failing, &state, &staged, true, false, total - 1)
            .await
            .unwrap_err();
        assert!(error.starts_with("STAGED_COMMIT_TOO_LARGE"), "{error}");
        assert_eq!(spills(&failing), 0, "the spill file is removed on failure");
    }

    // spec: MEDULLA-DURABLE-KERNEL-R879.4
    #[tokio::test]
    async fn a_clustered_bulk_commit_refuses_before_any_write() {
        let budget = medulla_mutation_types::mutation_scope::MAX_MUTATION_WRITE_BYTES;
        // Two segments of 33 MiB: 66 MiB passes the 64 MiB single-write budget.
        let bulk = set(vec![
            bulk_segment(0, 33 * 1024 * 1024),
            bulk_segment(1, 33 * 1024 * 1024),
        ]);
        assert!(bulk.bytes.iter().map(Vec::len).sum::<usize>() > budget);
        let backend = StagedProbe::new(Vec::new());
        let state = serving_state();
        let error = run(&backend, &state, &bulk, false, true, u64::MAX)
            .await
            .unwrap_err();
        assert!(
            error.starts_with("RDF_BULK_COMMIT_CLUSTERED_UNSUPPORTED"),
            "{error}"
        );
        assert_eq!(backend.commits.load(Ordering::SeqCst), 0, "no write began");
        assert!(
            backend.stored.lock().unwrap().is_none(),
            "the store is untouched"
        );
        assert!(backend.drained.lock().unwrap().is_empty());
        assert!(state.read().await.registry.is_resident("staged-graph"));

        // A delta at or under the budget keeps the existing path in a clustered deployment.
        let small = set(vec![staged_segment(0)]);
        run(&backend, &state, &small, false, true, u64::MAX)
            .await
            .unwrap();
        assert_eq!(backend.commits.load(Ordering::SeqCst), 1);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R879.5
    #[tokio::test]
    async fn a_replayed_segmented_commit_answers_the_stored_commit() {
        let backend = StagedProbe::new(vec![vec!["old".to_string()]]);
        let state = serving_state();
        let staged = set(vec![staged_segment(0), staged_segment(1)]);
        let first = run(&backend, &state, &staged, true, false, u64::MAX)
            .await
            .unwrap();
        assert!(!first.replayed);
        let opens = staged.opens.load(Ordering::SeqCst);
        let pages = backend.page_reads.load(Ordering::SeqCst);
        let drained = backend.drained.lock().unwrap().len();

        let second = run(&backend, &state, &staged, true, false, u64::MAX)
            .await
            .unwrap();
        assert!(
            second.replayed,
            "the second submission is the stored commit"
        );
        assert_eq!(
            second.record.committed_version,
            first.record.committed_version
        );
        assert_eq!(
            staged.opens.load(Ordering::SeqCst),
            opens,
            "no segment is re-read"
        );
        assert_eq!(
            backend.page_reads.load(Ordering::SeqCst),
            pages,
            "the base is not re-read"
        );
        assert_eq!(backend.drained.lock().unwrap().len(), drained);
        assert_eq!(backend.commits.load(Ordering::SeqCst), 1);
    }
}
