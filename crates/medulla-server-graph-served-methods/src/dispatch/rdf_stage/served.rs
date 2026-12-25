//! The served handlers of a staged bulk RDF write: the router reaches them for
//! `RdfStageChunk` and `RdfStageCommit` (MEDULLA-FEDERATED-QUERY-R747.3).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use medulla_isolation::isolation::AccessLevel;
use medulla_protocol_types_result_contract::result_contract::transactions::SparqlUpdateReport;
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::caller_rows::{
    AccessKeys, CallerRows, StatementCaller, StatementWriter,
};
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_auth::access::check_graph_access;
use medulla_server_mutation::mutation_batch::{
    commit_staged_graph_delta, CommitOrigin, StagedBase, StagedCommitError,
    StagedGraphCommitRequest,
};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use super::segments::StagedGraphSegments;
use super::{
    append_chunk, expire_stale, finish_stage, read_batch, seal_stage, stage_root, ChunkInput,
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
    let batch_id = format!(
        "rdf-stage-{}",
        hex::encode(Sha256::digest(format!("{principal}|{}", commit.stage_id)))
    );
    let result = commit_sealed(
        state,
        req_id,
        context,
        &sealed,
        (batch_id.as_str(), replace),
    )
    .await;
    let landed = result.is_ok();
    let closed = {
        let (root, principal, stage_id) = (root, principal, commit.stage_id.clone());
        medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            finish_stage(&root, &principal, &stage_id, landed)
        })
        .await
    };
    match closed {
        Ok(Ok(_)) => {}
        Ok(Err(refusal)) => return refuse(req_id, refusal),
        Err(error) => return task_failed(req_id, error),
    }
    match result {
        Ok(payload) => {
            emit_commit_cdc(state, &commit).await;
            Response::ok(req_id, payload)
        }
        Err(message) => Response::err(req_id, message),
    }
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
    let (hub, core) = {
        let current = timed_read(state).await;
        (
            current.cdc_hub().cloned(),
            current
                .registry
                .get(&commit.graph)
                .map(|entry| entry.core.clone()),
        )
    };
    let (Some(hub), Some(core)) = (hub, core) else {
        return;
    };
    let method = medulla_protocol_types::protocol::Method::RdfStageCommit {
        stage_id: commit.stage_id.clone(),
        graph: commit.graph.clone(),
        mode: commit.mode.clone(),
        chunk_count: commit.chunk_count,
        sha256: commit.sha256.clone(),
    };
    medulla_server_cdc::cdc::emit_for_method(
        &hub,
        &core,
        &commit.graph,
        &method,
        medulla_server_cdc::cdc::CdcPre::Skip,
    );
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
    let attempts = if how.1 { 1 } else { MERGE_ATTEMPTS };
    for attempt in 1..=attempts {
        match prepare_and_commit(state, req_id, context, sealed, how).await {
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
            state.local_anonymous,
        ),
    })
}

/// Build the new content from a sealed stage, check it and persist its delta.
async fn prepare_and_commit(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    context: &VerifiedRequestContext,
    sealed: &SealedStage,
    how: (&str, bool),
) -> Result<ResultPayload, StagedCommitError> {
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
        let (batches, graph) = (sealed.batches.clone(), graph.to_string());
        let stamps = RowStamps {
            principal: context.agent_id().to_string(),
            tenant: context.tenant().to_string(),
            owner,
        };
        let max_bytes =
            medulla_server_api_knob_config::knob_config::knobs().graph_staged_commit_max_bytes;
        medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            let image_core = Arc::new(medulla_graph_core::graph::GraphCore::from_snapshot(
                (*image).clone(),
                version,
            )?);
            let target = StageTarget {
                stored: &image,
                graph: &graph,
                caller: writer.caller(&image_core, &graph, graph_owner.as_deref())?,
                replace,
            };
            build_rows(target, image_core, &batches, max_bytes, stamps)
        })
        .await
        .map_err(|error| error.to_string())??
    };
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
        max_total_bytes: medulla_server_api_knob_config::knob_config::knobs()
            .graph_staged_commit_max_bytes,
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
    stored: &'a medulla_graph_core::graph::GraphSnapshot,
    graph: &'a str,
    caller: StatementCaller<'a>,
    replace: bool,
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
/// graph holds: every row for a replace, the changed and new rows for a merge.
///
/// `image` holds the copied rows and takes the new ones. The second answer says whether the
/// integrity policy of the graph judged the content.
fn build_rows(
    target: StageTarget<'_>,
    image: Arc<medulla_graph_core::graph::GraphCore>,
    batches: &[PathBuf],
    max_total_bytes: u64,
    stamps: RowStamps,
) -> Result<(StagedGraphSegments, bool), String> {
    let StageTarget {
        stored,
        graph,
        caller,
        replace,
    } = target;
    let rows = CallerRows::open(caller, AccessKeys::Held, &image, Arc::clone(&image))?;
    // The segments of the commit carry rows only, so neither image keeps what it was.
    image.keep_no_records();
    rows.core().keep_no_records();
    if replace {
        rows.admit_clear()?;
    }
    let judged_whole = check_content(rows.core(), batches, graph, replace)?;
    if replace {
        rows.clear()?;
    }
    let mut iris = medulla_rdf::mapping::IriStore::default();
    for path in batches {
        medulla_rdf::mapping::load_triples(rows.core(), &mut iris, graph, read_batch(path)?)?;
    }
    let new_core = rows.settle()?;
    // MEDULLA-IDENTITY-R760.6, staged residual (RDF): the triples materialize nodes
    // without ever meeting the method stamp — stamp what the commit creates before the
    // image is serialized. The created set is `staged − base`, for a replace as for a merge:
    // an id the graph held keeps the ownership and access keys it had.
    let base_ids: std::collections::HashSet<String> =
        stored.nodes.iter().map(|(id, _)| id.clone()).collect();
    medulla_server_api_knob_config::mutation_batch::node_stamp::stamp_staged_nodes(
        &new_core,
        &base_ids,
        &medulla_server_api_knob_config::mutation_batch::node_stamp::NodeWriter {
            principal: Some(&stamps.principal),
            tenant: &stamps.tenant,
            owner: stamps.owner,
        },
    )?;
    let segments = StagedGraphSegments::new(
        (!replace).then_some(stored),
        new_core.snapshot(),
        max_total_bytes,
    );
    Ok((segments, judged_whole))
}

/// Run the graph's integrity policy over the content the commit leaves: the stored triples
/// plus the staged ones for a merge, the staged ones alone for a replace. The answer says whether
/// the content has a node the policy speaks of.
fn check_content(
    base: &Arc<medulla_graph_core::graph::GraphCore>,
    batches: &[PathBuf],
    graph: &str,
    replace: bool,
) -> Result<bool, String> {
    use medulla_rdf::guard::WriteGuard;
    let held = if replace {
        Vec::new()
    } else {
        medulla_rdf::mapping::export_triples(base, graph)?
    };
    // The chunks are read one at a time first: content without a focus node has no violation.
    if let Ok(Some(probe)) = medulla_server_api::icv_guard::ContentProbe::of(base) {
        let mut selected = held.iter().any(|triple| probe.selects(triple));
        for path in batches {
            if selected {
                break;
            }
            selected = read_batch(path)?.iter().any(|triple| probe.selects(triple));
        }
        if !selected {
            return Ok(false);
        }
    }
    let mut additions = Vec::new();
    for path in batches {
        additions.extend(read_batch(path)?);
    }
    let mut stored = medulla_rdf::oxrdf::Graph::new();
    for triple in &held {
        stored.insert(triple);
    }
    drop(held);
    medulla_server_api::icv_guard::CoreIcvGuard::single(base)
        .check_graph(Some(graph), &stored, &additions, &[])
        .map_err(|rejection| {
            medulla_server_api::icv_guard::shape_refusal("RdfStageCommit", &rejection)
        })?;
    Ok(true)
}
