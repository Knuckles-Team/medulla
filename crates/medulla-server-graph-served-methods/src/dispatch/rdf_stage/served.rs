//! The served handlers of a staged bulk RDF write: the router reaches them for
//! `RdfStageChunk` and `RdfStageCommit` (MEDULLA-FEDERATED-QUERY-R747.3).

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use medulla_isolation::isolation::AccessLevel;
use medulla_protocol_types_result_contract::result_contract::transactions::SparqlUpdateReport;
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::caller_rows::{
    CallerParts, PartRows, StatementCaller, StatementWriter,
};
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_auth::access::check_graph_access;
use medulla_server_mutation::mutation_batch::{
    commit_staged_graph_delta, CommitOrigin, StagedBase, StagedCommitError,
    StagedGraphCommitRequest,
};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use super::parts::{Part, StageParts};
use super::segments::StagedGraphSegments;
use super::{
    append_chunk, expire_stale, finish_stage, seal_stage, stage_root, take_interrupted, ChunkInput,
    RdfStageLimits, RdfStageRefusal, SealedStage,
};
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;

/// One `RdfStageChunk` call.
pub struct StageChunkCall {
    /// The caller-chosen stage name.
    pub stage_id: String,
    /// The position of the chunk.
    pub seq: u32,
    /// The media type of the stage.
    pub media_type: String,
    /// The chunk bytes.
    pub body: Vec<u8>,
}

/// One `RdfStageCommit` call.
pub struct StageCommitCall {
    /// The stage to commit.
    pub stage_id: String,
    /// The target graph.
    pub graph: String,
    /// `replace` or `merge`.
    pub mode: String,
    /// The count of chunks the caller sent.
    pub chunk_count: u32,
    /// The lower-case hex SHA-256 of the chunk bytes.
    pub sha256: String,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn refuse(req_id: u64, refusal: RdfStageRefusal) -> Response {
    Response::err(req_id, refusal.message())
}

fn task_failed(req_id: u64, error: impl std::fmt::Display) -> Response {
    Response::err(
        req_id,
        format!("RDF_STAGE_NOT_FOUND: the staging task failed: {error}"),
    )
}

/// Refuse an `actor` who may not write `graph`.
fn writer_admitted(state: &ServerState, actor: &str, graph: &str) -> Result<(), String> {
    let Some(entry) = state.registry.get(graph) else {
        return Ok(());
    };
    check_graph_access(
        &state.isolation,
        Some(actor),
        graph,
        entry.graph_type,
        entry.owner.as_deref(),
        entry.importing.as_deref(),
        AccessLevel::Write,
    )
    .map_err(|error| format!("SPARQL_UPDATE_FORBIDDEN: {error}"))
}

/// The caller's write access to the graph when it exists, and the staging root.
async fn staging_root_for_writer(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    actor: &str,
    graph: &str,
) -> Result<PathBuf, Box<Response>> {
    let _open = medulla_server_api::api::reentry::open_graphs(state, vec![graph.to_string()])
        .await
        .map_err(|refusal| Box::new(Response::err(req_id, refusal)))?;
    let current = timed_read(state).await;
    writer_admitted(&current, actor, graph)
        .map_err(|refusal| Box::new(Response::err(req_id, refusal)))?;
    let Some(dir) = current.persist_dir.as_deref() else {
        return Err(Box::new(Response::err(
            req_id,
            "RDF_STAGE_NOT_FOUND: staging requires durable persistence",
        )));
    };
    Ok(stage_root(Path::new(dir)))
}

/// Append one chunk, parsing it when it arrives (MEDULLA-FEDERATED-QUERY-R747.2).
pub async fn handle_rdf_stage_chunk(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    context: &VerifiedRequestContext,
    graph: &str,
    chunk: StageChunkCall,
) -> Response {
    let root = match staging_root_for_writer(state, req_id, context.agent_id().trim(), graph).await
    {
        Ok(root) => root,
        Err(response) => return *response,
    };
    let limits = RdfStageLimits::from_knobs();
    let principal = context.principal_persistence_id();
    let graph = graph.to_string();
    let graph_for_audit = graph.clone();
    let seq = chunk.seq;
    let outcome = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        let now = now_secs();
        expire_stale(&root, now, limits.ttl_secs);
        let held = append_chunk(
            &root,
            &principal,
            now,
            limits,
            ChunkInput {
                stage_id: &chunk.stage_id,
                seq: chunk.seq,
                graph: &graph,
                media_type: &chunk.media_type,
                body: &chunk.body,
            },
        )?;
        Ok::<_, RdfStageRefusal>((chunk.stage_id, held))
    })
    .await;
    match outcome {
        Ok(Ok((stage_id, held))) => {
            if let Err(error) = audit_chunk(state, context, &graph_for_audit, &stage_id, seq).await
            {
                return Response::err(req_id, error);
            }
            let ack = medulla_query_types::rdf_report::RdfStageAck {
                stage_id,
                chunks: held.chunks,
                bytes: held.bytes,
            };
            match ResultPayload::of::<
                medulla_protocol_types_result_contract::result_contract::graph::RdfStageChunk,
            >(ack)
            {
                Ok(payload) => Response::ok(req_id, payload),
                Err(error) => Response::err(req_id, error),
            }
        }
        Ok(Err(refusal)) => refuse(req_id, refusal),
        Err(error) => task_failed(req_id, error),
    }
}

/// Seal, verify and commit one stage (MEDULLA-FEDERATED-QUERY-R747.2): the graph content is
/// built from the staged batches, checked against the graph's integrity policy, and its row
/// delta persisted by one staged graph commit.
pub async fn handle_rdf_stage_commit(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    context: &VerifiedRequestContext,
    commit: StageCommitCall,
) -> Response {
    // A deadline or a lost connection drops this request, but not a commit that began: the
    // memory, the change event and the stage follow what the store wrote.
    let (state, context) = (Arc::clone(state), context.clone());
    let work = medulla_server_api::request_scope::task(async move {
        commit_stage(&state, req_id, &context, commit).await
    });
    match tokio::spawn(work).await {
        Ok(response) => response,
        Err(error) => task_failed(req_id, error),
    }
}

/// Seal the stage, commit it and close it.
async fn commit_stage(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    context: &VerifiedRequestContext,
    commit: StageCommitCall,
) -> Response {
    let root = match staging_root_for_writer(
        state,
        req_id,
        context.agent_id().trim(),
        &commit.graph,
    )
    .await
    {
        Ok(root) => root,
        Err(response) => return *response,
    };
    let replace = match commit.mode.as_str() {
        "replace" => true,
        "merge" => false,
        other => {
            return Response::err(
                req_id,
                format!(
                    "INVALID_ARGUMENT: the write mode `{other}` is neither `replace` nor `merge`"
                ),
            )
        }
    };
    let principal = context.principal_persistence_id();
    let limits = RdfStageLimits::from_knobs();
    let batch_id = format!(
        "rdf-stage-{}",
        hex::encode(Sha256::digest(format!("{principal}|{}", commit.stage_id)))
    );
    match resolve_interrupted(state, &root, &principal, &commit, &batch_id).await {
        Ok(None) => {}
        Ok(Some(payload)) => return Response::ok(req_id, payload),
        Err(refusal) => return Response::err(req_id, refusal),
    }
    let sealed = {
        let (root, principal) = (root.clone(), principal.clone());
        let (stage_id, graph, sha256) = (
            commit.stage_id.clone(),
            commit.graph.clone(),
            commit.sha256.clone(),
        );
        let chunk_count = commit.chunk_count;
        medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            seal_stage(
                &root,
                &principal,
                limits,
                &stage_id,
                (&graph, chunk_count, &sha256),
            )
        })
        .await
    };
    let sealed = match sealed {
        Ok(Ok(sealed)) => sealed,
        Ok(Err(refusal)) => return refuse(req_id, refusal),
        Err(error) => return task_failed(req_id, error),
    };
    let result = commit_sealed(
        state,
        req_id,
        context,
        &sealed,
        (batch_id.as_str(), replace),
    )
    .await;
    // A failure after the transaction is not a refusal: the ledger says what was written.
    let result = match result {
        Ok(payload) => Ok(payload),
        Err(refusal) => match recorded_report(state, &commit, &batch_id).await {
            Ok(Some(payload)) => {
                tracing::warn!(error = %refusal, "a staged commit landed and reported a failure");
                Ok(payload)
            }
            Ok(None) => Err(refusal),
            Err(error) => {
                tracing::error!(error = %error, "the end of a staged commit is not known");
                return Response::err(
                    req_id,
                    format!(
                        "{refusal}; whether the graph was written is not known, send this commit again to ask"
                    ),
                );
            }
        },
    };
    let landed = result.is_ok();
    let closed = {
        let (root, principal, stage_id) = (root, principal, commit.stage_id.clone());
        medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            finish_stage(&root, &principal, &stage_id, landed)
        })
        .await
        .map_err(|error| error.to_string())
        .and_then(|closed| closed.map_err(|refusal| refusal.message()))
    };
    // The stage stays sealed then, and the same commit asks the ledger.
    if let Err(error) = closed {
        tracing::error!(error = %error, landed, "a stage could not be closed after its commit");
    }
    match result {
        Ok(payload) => {
            emit_commit_cdc(state, &commit).await;
            Response::ok(req_id, payload)
        }
        Err(message) => Response::err(req_id, message),
    }
}

/// The report the mutation ledger holds for the commit of this stage; `None` when its graph was
/// not written.
async fn recorded_report(
    state: &Arc<RwLock<ServerState>>,
    commit: &StageCommitCall,
    batch_id: &str,
) -> Result<Option<ResultPayload>, String> {
    let persistence = timed_read(state).await.persistence.clone();
    let persistence = persistence.ok_or_else(|| "a staged commit needs its store".to_string())?;
    let name = medulla_kernel::persist::sanitize(&commit.graph);
    let Some(record) = persistence.read_mutation_batch(&name, batch_id).await? else {
        return Ok(None);
    };
    let result = record
        .result_msgpack
        .ok_or_else(|| "a staged commit receipt has no result".to_string())?;
    let payload: ResultPayload =
        rmp_serde::from_slice(&result).map_err(|error| error.to_string())?;
    // A stage id used again after its first stage expired names that first commit too.
    let same = matches!(&payload, ResultPayload::Json(report)
        if report["request_sha256"].as_str().is_some_and(|sha| sha.eq_ignore_ascii_case(&commit.sha256)));
    Ok(same.then_some(payload))
}

/// Close a stage that an earlier run of the engine left sealed (MEDULLA-FEDERATED-QUERY-R747.8):
/// the mutation ledger of its graph says whether the graph was written. The report of a written
/// one is the answer; a stage whose graph was not written is aborted and refused. `None` for a
/// stage that no stop cut off.
async fn resolve_interrupted(
    state: &Arc<RwLock<ServerState>>,
    root: &Path,
    principal: &str,
    commit: &StageCommitCall,
    batch_id: &str,
) -> Result<Option<ResultPayload>, String> {
    let Some(_closing) = take_interrupted(root, principal, &commit.stage_id, &commit.graph)
        .map_err(|refusal| refusal.message())?
    else {
        return Ok(None);
    };
    // When the ledger can not be read, nothing is known and the stage stays as it is.
    let answer = recorded_report(state, commit, batch_id).await?;
    finish_stage(root, principal, &commit.stage_id, answer.is_some())
        .map_err(|refusal| refusal.message())?;
    answer.map(Some).ok_or_else(|| {
        "RDF_STAGE_STATE_ILLEGAL: the engine stopped during the commit of this stage and its graph \
         was not written; the stage is aborted, send the body as a new stage"
            .to_string()
    })
}

/// One write-audit event for an accepted chunk (MEDULLA-FEDERATED-QUERY-R747.3): the chunk
/// writes only staging, so it takes the write-audit chain of the graph and never the
/// graph's mutation scope.
#[cfg(all(feature = "security", feature = "redb"))]
async fn audit_chunk(
    state: &Arc<RwLock<ServerState>>,
    context: &VerifiedRequestContext,
    graph: &str,
    stage_id: &str,
    seq: u32,
) -> Result<(), String> {
    use medulla_persistence::AsRedb;
    use medulla_store::redb_store::audit_machine::AuditEvent;
    use medulla_store::redb_store::audit_status::AuditStatus;
    let line = medulla_kernel::audit::audit_line(
        &medulla_protocol_types::protocol::Method::RdfStageChunk {
            stage_id: stage_id.to_string(),
            seq,
            media_type: String::new(),
            body: Vec::new(),
        },
    );
    let Some(line) = line else { return Ok(()) };
    let digest = hex::encode(Sha256::digest(line.as_bytes()));
    let event = medulla_store::redb_store::OperationAuditEvent {
        tenant: context.tenant().to_string(),
        principal: context.principal_persistence_id(),
        op: "rdf_stage_chunk".to_string(),
        surface: "write".to_string(),
        request_id: format!("rdf-stage-chunk-{}", &digest[..32]),
        params_sha256: digest,
        status: AuditStatus::settled(AuditEvent::Succeed),
        audit_class: "event".to_string(),
        subject_iri: None,
        policy_iri: None,
        evidence: Default::default(),
    };
    let chain = medulla_store::redb_store::read_audit_chain_scope(
        &event.tenant,
        &medulla_kernel::persist::sanitize(graph),
    );
    let persistence = timed_read(state).await.persistence.clone();
    let Some(redb) = persistence.as_ref().and_then(|backend| backend.as_redb()) else {
        return Ok(());
    };
    // The operation audit is two-phase: an outcome links to the reservation it closes.
    let reservation = medulla_store::redb_store::OperationAuditEvent {
        status: medulla_store::redb_store::audit_machine::AUDIT_MACHINE.initial,
        ..event.clone()
    };
    redb.audit_append(&chain, reservation).await?;
    redb.audit_append(&chain, event).await.map(|_| ())
}

#[cfg(not(all(feature = "security", feature = "redb")))]
async fn audit_chunk(
    _state: &Arc<RwLock<ServerState>>,
    _context: &VerifiedRequestContext,
    _graph: &str,
    _stage_id: &str,
    _seq: u32,
) -> Result<(), String> {
    Ok(())
}

/// The CDC event of a landed staged commit (MEDULLA-FEDERATED-QUERY-R747.3): the marker
/// event every whole-graph write emits, once the commit has landed.
#[cfg(feature = "streaming")]
async fn emit_commit_cdc(state: &Arc<RwLock<ServerState>>, commit: &StageCommitCall) {
    use medulla_server_cdc::cdc::CdcStateExt;
    let Some(hub) = timed_read(state).await.cdc_hub().cloned() else {
        return;
    };
    let method = medulla_protocol_types::protocol::Method::RdfStageCommit {
        stage_id: commit.stage_id.clone(),
        graph: commit.graph.clone(),
        mode: commit.mode.clone(),
        chunk_count: commit.chunk_count,
        sha256: commit.sha256.clone(),
    };
    // The commit put the graph out of memory, and its marker needs no row of it.
    medulla_server_cdc::cdc::emit_marker(&hub, &commit.graph, &method);
}

#[cfg(not(feature = "streaming"))]
async fn emit_commit_cdc(_state: &Arc<RwLock<ServerState>>, _commit: &StageCommitCall) {}

/// How often a merge is prepared at most while the graph changes beside it.
const MERGE_ATTEMPTS: usize = 3;

/// Commit a sealed stage. A merge that meets a changed row is prepared again from the graph as it
/// is then, a bounded number of times. A replace is not: the caller did not see the new row, so
/// the refusal leaves the decision to it.
async fn commit_sealed(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    context: &VerifiedRequestContext,
    sealed: &SealedStage,
    how: (&str, bool),
) -> Result<ResultPayload, String> {
    let max_triples = usize::try_from(
        medulla_server_api_knob_config::knob_config::knobs().rdf_commit_max_triples,
    )
    .unwrap_or(usize::MAX);
    if sealed.triples as usize > max_triples {
        return Err(format!(
            "RDF_BODY_TOO_LARGE: a staged commit may hold {max_triples} triples (knob rdf_commit_max_triples)"
        ));
    }
    let began = std::time::Instant::now();
    let limits = RowLimits::now(RdfStageLimits::from_knobs()).await?;
    let stage = {
        let (directory, batches, bytes) = (
            sealed.directory.clone(),
            sealed.batches.clone(),
            sealed.bytes,
        );
        medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            // A stage without triples has no directory.
            if !batches.is_empty() {
                admit_disk(&directory, bytes)?;
            }
            StageParts::split(&directory, &batches, bytes).map(Arc::new)
        })
        .await
        .map_err(|error| error.to_string())??
    };
    tracing::info!(
        parts = stage.len(),
        bytes = sealed.bytes,
        ms = began.elapsed().as_millis() as u64,
        "rdf stage split by subject"
    );
    let attempts = if how.1 { 1 } else { MERGE_ATTEMPTS };
    for attempt in 1..=attempts {
        match prepare_and_commit(state, req_id, context, sealed, (&stage, limits), how).await {
            Err(StagedCommitError::GraphChanged) => {
                medulla_kernel::metrics::process().staged_commit_changed(how.1, attempt == attempts)
            }
            Err(StagedCommitError::Refused(refusal)) => return Err(refusal),
            Ok(payload) => return Ok(payload),
        }
    }
    Err(StagedCommitError::GraphChanged.to_string())
}

/// The writer of a staged commit by the rights `state` holds; refused when it may not write
/// `graph`.
fn writer_now(
    state: &ServerState,
    context: &VerifiedRequestContext,
    graph: &str,
) -> Result<StatementWriter, String> {
    writer_admitted(state, context.agent_id().trim(), graph)?;
    // MEDULLA-IDENTITY-R760.8: a governance record is committed by a System identity only;
    // the staged commit judges every segment it writes by this answer.
    Ok(StatementWriter {
        authority: GraphReadAuthority::from_verified(context, &state.isolation)?,
        system: medulla_server_mutation::mutation::writer_is_system(
            &state.isolation,
            Some(context.agent_id()),
        ),
    })
}

/// Build the new content from a sealed stage, check it and persist its delta.
async fn prepare_and_commit(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    context: &VerifiedRequestContext,
    sealed: &SealedStage,
    (stage, limits): (&Arc<StageParts>, RowLimits),
    how: (&str, bool),
) -> Result<ResultPayload, StagedCommitError> {
    let began = std::time::Instant::now();
    let (batch_id, replace) = how;
    let graph = sealed.graph.as_str();
    let _open =
        medulla_server_api::api::reentry::open_graphs(state, vec![graph.to_string()]).await?;
    let persistence = timed_read(state).await.persistence.clone();
    let base = StagedBase::copy(state, persistence.as_ref(), graph).await?;
    let (graph_owner, clustered, writer, owner) = {
        let current = timed_read(state).await;
        let entry = current
            .registry
            .get(graph)
            .ok_or_else(|| format!("GRAPH_NOT_FOUND: graph '{graph}' does not exist"))?;
        // MEDULLA-IDENTITY-R760.6: the staged RDF commit's writer is the verified request
        // — the owner rule the serving gateway applies to the writes it routes: a `System`
        // writer is not a per-agent owner.
        #[cfg(feature = "security")]
        let owner = if current.isolation.is_system(context.agent_id()) {
            medulla_server_api_knob_config::mutation_batch::node_stamp::OwnerStamp::Never
        } else {
            medulla_server_api_knob_config::mutation_batch::node_stamp::OwnerStamp::Always
        };
        #[cfg(not(feature = "security"))]
        let owner = medulla_server_api_knob_config::mutation_batch::node_stamp::OwnerStamp::Always;
        (
            entry.owner.clone(),
            is_clustered(&current),
            writer_now(&current, context, graph)?,
            owner,
        )
    };
    let governance_system = writer.system;
    let (rows, judged_whole) = {
        let (image, version) = (Arc::clone(base.image()), base.version());
        let (stage, directory, graph) = (
            Arc::clone(stage),
            sealed.directory.clone(),
            graph.to_string(),
        );
        let stamps = RowStamps {
            principal: context.agent_id().to_string(),
            tenant: context.tenant().to_string(),
            owner,
        };
        medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            let image_core = Arc::new(medulla_graph_core::graph::GraphCore::from_snapshot(
                (*image).clone(),
                version,
            )?);
            let target = StageTarget {
                image: Arc::clone(&image_core),
                graph: &graph,
                caller: writer.caller(&image_core, &graph, graph_owner.as_deref())?,
                replace,
                directory: &directory,
            };
            build_rows(target, &stage, limits, stamps)
        })
        .await
        .map_err(|error| error.to_string())??
    };
    tracing::info!(
        bytes = rows.bytes(),
        judged_whole,
        ms = began.elapsed().as_millis() as u64,
        "rdf stage rows built"
    );
    let report = SparqlUpdateReport {
        operations: 1,
        inserted: sealed.triples,
        updated_graphs: 1,
        request_sha256: sealed.sha256.clone(),
        batch_id: batch_id.to_string(),
        ..SparqlUpdateReport::default()
    };
    let payload = ResultPayload::of::<
        medulla_protocol_types_result_contract::result_contract::graph::RdfStageCommit,
    >(report)?;
    commit_staged_graph_delta(StagedGraphCommitRequest {
        persistence: persistence.as_ref(),
        state,
        origin: CommitOrigin {
            request_id: req_id,
            principal: Some(context.principal()),
        },
        graph,
        tenant: context.tenant(),
        batch_id,
        result: &payload,
        segments: Box::new(rows),
        replace,
        clustered,
        max_total_bytes: limits.commit_bytes,
        governance_system,
        base: &base,
        writer_now: &|state| writer_now(state, context, graph),
        judged_whole,
    })
    .await?;
    Ok(payload)
}

/// True in a deployment with a Raft group or a placement catalog.
fn is_clustered(state: &ServerState) -> bool {
    #[cfg(feature = "raft")]
    {
        state.raft.is_some() || state.multi_raft.is_some()
    }
    #[cfg(not(feature = "raft"))]
    {
        let _ = state;
        false
    }
}

/// The graph a staged commit writes, and for whom.
struct StageTarget<'a> {
    /// The rows as they were copied.
    image: Arc<medulla_graph_core::graph::GraphCore>,
    graph: &'a str,
    caller: StatementCaller<'a>,
    replace: bool,
    /// Where the commit keeps its files.
    directory: &'a Path,
}

/// Bytes of memory one staged byte takes while an integrity policy judges the content: the parsed
/// triples of the stage once in a list and once in the indexes of the judged graph.
const JUDGED_BYTES_PER_STAGED_BYTE: u64 = 12;
/// The same for one triple the graph already holds, once it is read.
const JUDGED_BYTES_PER_HELD_TRIPLE: u64 = 512;
/// Bytes of free disk a commit asks for per staged byte: its rows in the files of the commit and
/// in the store, which writes the new pages of a transaction beside the old ones.
const DISK_BYTES_PER_STAGED_BYTE: u64 = 6;

/// What the rows of one commit may take.
#[derive(Clone, Copy)]
struct RowLimits {
    /// The knob `graph.staged_commit_max_bytes`.
    commit_bytes: u64,
    /// The knob `rdf_stage.total_max_bytes`, for all files of the stage together.
    stage_bytes: u64,
    /// What the memory budget of the engine leaves.
    memory_bytes: u64,
}

impl RowLimits {
    async fn now(stage: RdfStageLimits) -> Result<Self, String> {
        let budget = medulla_persistence_auxiliary_stores::cost::CostConfig::from_env()?
            .global_ceiling_bytes;
        let used = medulla_persistence_auxiliary_stores::cost::process_rss_bytes().await;
        Ok(Self {
            commit_bytes: medulla_server_api_knob_config::knob_config::knobs()
                .graph_staged_commit_max_bytes,
            stage_bytes: stage.total_max_bytes,
            memory_bytes: budget.saturating_sub(used),
        })
    }

    /// Refuse when the commit has `rows` bytes of rows beside `parts` bytes of its stage.
    fn admit(&self, rows: u64, parts: u64) -> Result<(), String> {
        if rows > self.commit_bytes {
            return Err(format!(
                "STAGED_COMMIT_TOO_LARGE: a staged commit may hold {} bytes (knob graph.staged_commit_max_bytes)",
                self.commit_bytes
            ));
        }
        if rows + parts > self.stage_bytes {
            return Err(format!(
                "RDF_BODY_TOO_LARGE: a stage with the rows of its commit may hold {} bytes (knob rdf_stage_total_max_bytes)",
                self.stage_bytes
            ));
        }
        Ok(())
    }
}

/// Refuse a stage of `bytes` bytes when the disk of `directory` has no room for its commit.
fn admit_disk(directory: &Path, bytes: u64) -> Result<(), String> {
    let needed = bytes.saturating_mul(DISK_BYTES_PER_STAGED_BYTE);
    let free = fs4::available_space(directory).map_err(|error| error.to_string())?;
    if free < needed {
        return Err(format!(
            "RDF_STAGE_NO_SPACE: the commit needs about {needed} bytes of free disk and {free} are free; nothing was written"
        ));
    }
    Ok(())
}

/// The writer identity the staged rows are stamped with (MEDULLA-IDENTITY-R760.6,
/// staged residual): the verified principal and tenant of the commit, and when the
/// writer becomes the owner of the nodes it creates.
struct RowStamps {
    principal: String,
    tenant: String,
    owner: medulla_server_api_knob_config::mutation_batch::node_stamp::OwnerStamp,
}

/// The integrity-constraint check over the new content, then the rows it adds to what the
/// graph holds: every row for a replace, the changed and new rows for a merge. The rows are
/// built one part of the stage at a time and go to a file (MEDULLA-FEDERATED-QUERY-R747.6).
///
/// The second answer says whether the integrity policy of the graph judged the content.
fn build_rows(
    target: StageTarget<'_>,
    stage: &StageParts,
    limits: RowLimits,
    stamps: RowStamps,
) -> Result<(StagedGraphSegments, bool), String> {
    let StageTarget {
        image,
        graph,
        caller,
        replace,
        directory,
    } = target;
    // The segments of the commit carry rows only, so the image keeps no record of changes.
    image.keep_no_records();
    let rows = CallerParts::open(caller, Arc::clone(&image), replace)?;
    let mut segments = StagedGraphSegments::create(directory, limits.commit_bytes)?;
    let judged = check_content(&rows, &image, stage, graph, replace, limits.memory_bytes)?;
    if let Some(judged) = &judged {
        segments.push(rows.records(judged)?)?;
    }
    let writer = medulla_server_api_knob_config::mutation_batch::node_stamp::NodeWriter {
        principal: Some(&stamps.principal),
        tenant: &stamps.tenant,
        owner: stamps.owner,
    };
    let build = |index| part_rows(&rows, &image, stage, (graph, index), &writer);
    in_order(stage.len(), PART_WORKERS, &build, |part| {
        segments.push(part)?;
        limits.admit(segments.bytes(), stage.bytes())
    })?;
    segments.finish()?;
    Ok((segments, judged.is_some()))
}

/// Parts whose rows are built at the same time; each holds one part in memory.
const PART_WORKERS: usize = 4;

/// Run `build` for `0..count` on up to `workers` threads and hand the results to `take` in order.
/// Each thread holds one result at most. The first error in order ends the work.
fn in_order<T: Send>(
    count: usize,
    workers: usize,
    build: &(dyn Fn(usize) -> Result<T, String> + Sync),
    mut take: impl FnMut(T) -> Result<(), String>,
) -> Result<(), String> {
    let workers = workers.min(count).max(1);
    std::thread::scope(|scope| {
        let results: Vec<_> = (0..workers)
            .map(|first| {
                let (give, result) = std::sync::mpsc::sync_channel(0);
                scope.spawn(
                    medulla_kernel::kernel::dispatch_support::carry_engine_clock(move || {
                        for index in (first..count).step_by(workers) {
                            // A closed channel means that an earlier part ended the work.
                            if give.send(build(index)).is_err() {
                                break;
                            }
                        }
                    }),
                );
                result
            })
            .collect();
        for index in 0..count {
            let built = results[index % workers]
                .recv()
                .map_err(|_| "the build of a part of the stage ended early".to_string())?;
            take(built?)?;
        }
        Ok(())
    })
}

/// The rows the part `index` of the stage leaves in `graph`.
fn part_rows(
    rows: &CallerParts<'_>,
    image: &medulla_graph_core::graph::GraphCore,
    stage: &StageParts,
    (graph, index): (&str, usize),
    writer: &medulla_server_api_knob_config::mutation_batch::node_stamp::NodeWriter<'_>,
) -> Result<PartRows, String> {
    let Part { triples, named } = stage.read(index)?;
    let mut ids = named.clone();
    let mut links = BTreeSet::new();
    for triple in &triples {
        let subject = medulla_rdf::mapping::subject_id(&triple.subject);
        if let Some(object) = medulla_rdf::mapping::term_node_id(&triple.object) {
            ids.insert(object.clone());
            links.insert((subject.clone(), object));
        }
        ids.insert(subject);
    }
    // MEDULLA-IDENTITY-R760.6, staged residual (RDF): the triples materialize nodes without ever
    // meeting the method stamp, so what the commit creates is stamped here. An id the graph held
    // keeps the ownership and access keys it had, for a replace as for a merge.
    let held: HashSet<String> = ids
        .iter()
        .filter(|id| image.has_node(id))
        .cloned()
        .collect();
    rows.settle_part(
        &ids,
        &links,
        &|id| stage.part_of(id) == index,
        &|id| stage.names(id),
        |core| {
            let mut iris = medulla_rdf::mapping::IriStore::default();
            medulla_rdf::mapping::load_triples(core, &mut iris, graph, triples)?;
            medulla_rdf::mapping::name_nodes(core, named)
        },
        |core| {
            medulla_server_api_knob_config::mutation_batch::node_stamp::stamp_staged_nodes(
                core, &held, writer,
            )
        },
    )
}

/// Run the graph's integrity policy over the content the commit leaves: the stored triples
/// plus the staged ones for a merge, the staged ones alone for a replace. The answer is the graph
/// the policy judged and wrote its records to, or nothing when the content has no node the policy
/// speaks of.
///
/// The policy judges all of the content together. When that does not fit in `memory_bytes`, the
/// commit is refused before anything is read for it.
fn check_content(
    rows: &CallerParts<'_>,
    image: &medulla_graph_core::graph::GraphCore,
    stage: &StageParts,
    graph: &str,
    replace: bool,
    memory_bytes: u64,
) -> Result<Option<Arc<medulla_graph_core::graph::GraphCore>>, String> {
    use medulla_rdf::guard::WriteGuard;
    let probe = medulla_server_api::icv_guard::ContentProbe::of(image);
    if let Ok(Some(probe)) = &probe {
        if probe.selects_nothing() {
            return Ok(None);
        }
    }
    let seen = rows.seen()?;
    let held = if replace {
        Vec::new()
    } else {
        medulla_rdf::mapping::export_triples(&seen, graph)?
    };
    // The parts are read one at a time first: content without a focus node has no violation.
    if let Ok(Some(probe)) = probe {
        let mut selected = held.iter().any(|triple| probe.selects(triple));
        for index in 0..stage.len() {
            if selected {
                break;
            }
            let part = stage.read(index)?;
            selected = part.triples.iter().any(|triple| probe.selects(triple));
        }
        if !selected {
            return Ok(None);
        }
    }
    let needed = stage
        .bytes()
        .saturating_mul(JUDGED_BYTES_PER_STAGED_BYTE)
        .saturating_add(held.len() as u64 * JUDGED_BYTES_PER_HELD_TRIPLE);
    if needed > memory_bytes {
        return Err(format!(
            "RDF_BODY_TOO_LARGE: the integrity policy of the graph judges the content as a whole, \
             which needs about {needed} bytes of memory, and the memory budget leaves \
             {memory_bytes}; nothing was written"
        ));
    }
    let mut additions = Vec::new();
    for index in 0..stage.len() {
        additions.extend(stage.read(index)?.triples);
    }
    let mut stored = medulla_rdf::oxrdf::Graph::new();
    for triple in &held {
        stored.insert(triple);
    }
    drop(held);
    medulla_server_api::icv_guard::CoreIcvGuard::single(&seen)
        .check_graph(Some(graph), &stored, &additions, &[])
        .map_err(|rejection| {
            medulla_server_api::icv_guard::shape_refusal("RdfStageCommit", &rejection)
        })?;
    Ok(Some(seen))
}

#[cfg(all(test, feature = "security"))]
mod tests {
    use super::*;
    use medulla_graph_core::graph::GraphCore;
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
    use medulla_isolation::isolation::IsolationLayer;
    use medulla_kernel::graph_delta::GraphRowDelta;
    use medulla_server_api_knob_config::caller_rows::{AccessKeys, CallerRows};
    use medulla_server_api_knob_config::mutation_batch::node_stamp::{
        stamp_staged_nodes, NodeWriter, OwnerStamp,
    };
    use medulla_server_mutation::mutation_batch::StagedSegmentSet;
    use serde_json::json;
    use std::collections::BTreeMap;

    type Rows = (
        BTreeMap<String, Vec<u8>>,
        BTreeMap<(String, String), Vec<Vec<u8>>>,
    );

    fn rows_of(core: &GraphCore) -> Rows {
        let snapshot = core.snapshot();
        let mut edges = BTreeMap::<_, Vec<_>>::new();
        for (source, target, row) in snapshot.edges {
            edges
                .entry((source, target))
                .or_default()
                .push(row.to_vec());
        }
        let nodes = snapshot.nodes.into_iter();
        (nodes.map(|(id, row)| (id, row.to_vec())).collect(), edges)
    }

    fn authority(agent: &str) -> GraphReadAuthority {
        let mut isolation = IsolationLayer::new();
        for agent_id in ["alice", "bob"] {
            isolation.register_agent(AgentIdentity {
                agent_id: agent_id.to_string(),
                role: AgentRole::Agent,
                teams: Vec::new(),
                roles: Vec::new(),
            });
        }
        GraphReadAuthority::from_verified(
            &VerifiedRequestContext::verified_for_test(agent),
            &isolation,
        )
        .unwrap()
    }

    /// Rows of alice; `private` is read by her alone.
    fn stored() -> Arc<GraphCore> {
        let core = GraphCore::new();
        let row = |value: serde_json::Value| rmp_serde::to_vec_named(&value).unwrap();
        for (id, value) in [
            (
                "<http://x/private>",
                json!({"_owner_id": "alice", "_shared_scope": "private", "http://x/p": "kept"}),
            ),
            (
                "<http://x/shared>",
                json!({"_owner_id": "alice", "http://x/p": "old"}),
            ),
            ("<http://x/0>", json!({"_owner_id": "alice"})),
            ("<http://x/away>", json!({"_owner_id": "alice"})),
        ] {
            core.add_node(id.to_string(), row(value));
        }
        core.txn()
            .add_edge(
                "<http://x/shared>".into(),
                "<http://x/0>".into(),
                row(json!({"relationship": "http://x/q"})),
            )
            .unwrap();
        Arc::new(core)
    }

    /// The rows as one image of the whole graph gives them: the reference for the parts.
    fn whole(
        image: Arc<GraphCore>,
        caller: StatementCaller<'_>,
        document: &str,
        replace: bool,
        writer: &NodeWriter<'_>,
    ) -> Result<Rows, String> {
        let held: HashSet<String> = image.node_ids().into_iter().collect();
        let rows = CallerRows::open(caller, AccessKeys::Held, &image, Arc::clone(&image))?;
        if replace {
            rows.clear()?;
        }
        let mut iris = medulla_rdf::mapping::IriStore::default();
        let lines: Vec<&str> = document.lines().collect();
        for batch in lines.chunks(7) {
            let triples = medulla_rdf::mapping::parse_ntriples(&(batch.join("\n") + "\n"))?;
            medulla_rdf::mapping::load_triples(rows.core(), &mut iris, "g", triples)?;
        }
        let new = rows.settle()?;
        stamp_staged_nodes(&new, &held, writer)?;
        Ok(rows_of(&new))
    }

    /// The rows after the segments of the parts are applied to what the commit leaves of `image`.
    fn in_parts(
        (name, count): (&str, usize),
        image: Arc<GraphCore>,
        caller: StatementCaller<'_>,
        document: &str,
        replace: bool,
        agent: &str,
    ) -> Result<Rows, String> {
        let (directory, stage) = super::super::parts::tests::split(name, document, 7, count);
        let left = if replace {
            GraphCore::new()
        } else {
            GraphCore::from_snapshot(image.snapshot(), 0)?
        };
        let before = rows_of(&image);
        let target = StageTarget {
            image: Arc::clone(&image),
            graph: "g",
            caller,
            replace,
            directory: &directory,
        };
        let limits = RowLimits {
            commit_bytes: u64::MAX,
            stage_bytes: u64::MAX,
            memory_bytes: u64::MAX,
        };
        let stamps = RowStamps {
            principal: agent.to_string(),
            tenant: "tenant-test".to_string(),
            owner: OwnerStamp::Always,
        };
        let built = build_rows(target, &stage, limits, stamps);
        assert_eq!(
            rows_of(&image),
            before,
            "the copy of the graph is not written"
        );
        let answer = built.map(|(segments, judged)| {
            assert!(!judged);
            let mut segments = segments.open().unwrap();
            while let Some(segment) = segments.next_segment().unwrap() {
                let delta = GraphRowDelta::from_msgpack(&segment).unwrap();
                delta.apply_to(&left).unwrap();
            }
            rows_of(&left)
        });
        drop(stage);
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 0);
        std::fs::remove_dir_all(directory).unwrap();
        answer
    }

    /// Resources that link to each other, blank nodes, repeated triples and values, each spread
    /// over many batches.
    fn document() -> String {
        let mut lines = Vec::new();
        for round in 0..3 {
            for i in 0..40 {
                let next = (i * 7 + round) % 40;
                lines.push(format!("<http://x/{i}> <http://x/q> <http://x/{next}> ."));
                lines.push(format!("<http://x/{i}> <http://x/q> _:b{} .", i % 5));
                lines.push(format!("_:b{} <http://x/r> <http://x/{i}> .", i % 5));
                lines.push(format!("<http://x/{i}> <http://x/p> \"{}\" .", round % 2));
                lines.push(format!("<http://x/{i}> <http://x/q> <http://x/end{i}> ."));
            }
            lines.push(format!(
                "<http://x/1> <http://www.w3.org/1999/02/22-rdf-syntax-ns#type> <http://x/T{round}> ."
            ));
        }
        lines.push("<http://x/3> <http://x/q> <http://x/shared> .".into());
        lines.push("<http://x/shared> <http://x/q> <http://x/0> .".into());
        lines.join("\n") + "\n"
    }

    /// Parts give the graph, or the refusal, that the whole gives: the same rows, byte by byte.
    // spec: MEDULLA-FEDERATED-QUERY-R747.6
    #[test]
    fn the_rows_of_the_parts_are_the_rows_of_the_whole() {
        let plain = document();
        // Only a link to the hidden row: allowed. Content for it: the whole commit is refused,
        // though every other part could be written.
        let links = plain.clone() + "<http://x/2> <http://x/q> <http://x/private> .\n";
        let writes = plain.clone() + "<http://x/private> <http://x/p> \"mine\" .\n";
        let mut refused = 0;
        for (kind, document) in [("plain", &plain), ("links", &links), ("writes", &writes)] {
            for agent in ["system", "alice", "bob"] {
                for replace in [false, true] {
                    let authority = authority(if agent == "system" { "alice" } else { agent });
                    let owner = replace.then_some(agent);
                    let caller = |core: &Arc<GraphCore>| match agent {
                        "system" => StatementCaller::System,
                        _ => StatementCaller::of(Some(&authority), core, "g", owner).unwrap(),
                    };
                    let image = stored();
                    let writer = NodeWriter {
                        principal: Some(agent),
                        tenant: "tenant-test",
                        owner: OwnerStamp::Always,
                    };
                    let expected = {
                        let image = stored();
                        whole(
                            Arc::clone(&image),
                            caller(&image),
                            document,
                            replace,
                            &writer,
                        )
                    };
                    refused += usize::from(expected.is_err());
                    for count in [1, 2, 13] {
                        let name = format!("whole-{kind}-{agent}-{replace}-{count}");
                        let got = in_parts(
                            (&name, count),
                            Arc::clone(&image),
                            caller(&image),
                            document,
                            replace,
                            agent,
                        );
                        assert_eq!(got, expected, "{name}");
                    }
                }
            }
        }
        // bob, who writes to a row he can not see beside the rows of alice.
        assert!(refused > 0);
    }

    /// Each limit of a commit is refused by its name.
    // spec: MEDULLA-FEDERATED-QUERY-R747.6
    #[test]
    fn parts_built_at_the_same_time_are_taken_in_order_up_to_the_first_error() {
        for (count, workers) in [(0, 4), (1, 4), (9, 1), (9, 4)] {
            let mut taken = Vec::new();
            in_order(count, workers, &Ok, |index| {
                taken.push(index);
                Ok(())
            })
            .unwrap();
            assert_eq!(taken, (0..count).collect::<Vec<_>>());
        }
        let build = |index: usize| match index {
            3 | 5 => Err(format!("part {index}")),
            _ => Ok(index),
        };
        let mut taken = Vec::new();
        let refused = in_order(20, 4, &build, |index| {
            taken.push(index);
            Ok(())
        });
        assert_eq!((refused, taken), (Err("part 3".to_string()), vec![0, 1, 2]));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R747.6
    #[test]
    fn a_commit_beyond_its_disk_or_its_files_is_refused_by_name() {
        let limits = RowLimits {
            commit_bytes: 10,
            stage_bytes: 15,
            memory_bytes: 0,
        };
        assert_eq!(limits.admit(10, 5), Ok(()));
        let named = |refusal: Result<(), String>, name: &str| {
            assert!(refusal.unwrap_err().starts_with(name), "{name}");
        };
        named(limits.admit(11, 0), "STAGED_COMMIT_TOO_LARGE");
        named(limits.admit(10, 6), "RDF_BODY_TOO_LARGE");
        named(
            admit_disk(&std::env::temp_dir(), u64::MAX),
            "RDF_STAGE_NO_SPACE",
        );
        assert_eq!(admit_disk(&std::env::temp_dir(), 1), Ok(()));
    }
}
