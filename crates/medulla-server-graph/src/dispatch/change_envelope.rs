#[cfg(feature = "redb")]
use super::graph_pipeline::dispatch_graph_op;
use super::graph_pipeline::GraphOpRouting;
use crate::dispatch::*;
use medulla_protocol_types_result_contract::result_contract::transactions as txn_results;
use medulla_server_api_knob_config::caller_rows::{ReplacedEnds, RowWriter};
#[cfg(feature = "shacl")]
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
#[cfg(feature = "raft")]
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;
use medulla_server_mutation::mutation_batch::PreparedEnvelopes;

/// Batch envelope coordinator (CONCEPT:MEDULLA-KG.ingest.batched-change-envelopes). Validates
/// each envelope's context against the verified request authority, groups envelopes
/// by their `mutation.graph`, and routes each graph's envelopes to `dispatch_graph_op`
/// (which resolves that graph's Write ACL + placement and commits the group in ONE
/// coalesced transaction). Per-graph groups are independent (partial success across
/// graphs); within a graph the commit is atomic. Per-envelope results are reassembled
/// into REQUEST order under `{"results": [...]}` so a caller can advance a watermark
/// through the contiguous success prefix.
#[cfg(not(feature = "redb"))]
pub async fn dispatch_change_envelopes(
    _state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    _caller: Option<&str>,
    _verified_context: &VerifiedRequestContext,
    _envelopes: Vec<medulla_protocol_types::change_envelope::ChangeEnvelope>,
) -> Response {
    Response::err(
        req_id,
        "batch change-envelope commit requires a build with durable redb support",
    )
}

#[cfg(feature = "redb")]
pub async fn dispatch_change_envelopes(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    caller: Option<&str>,
    verified_context: &VerifiedRequestContext,
    envelopes: Vec<medulla_protocol_types::change_envelope::ChangeEnvelope>,
) -> Response {
    let total = envelopes.len();
    if total == 0 {
        return Response::ok(
            req_id,
            ResultPayload::of::<txn_results::ApplyChangeEnvelopes>(
                txn_results::ChangeEnvelopeBatch::default(),
            ),
        );
    }
    if total > medulla_protocol_types::change_envelope::MAX_ENVELOPES_PER_BATCH {
        return Response::err(
            req_id,
            format!(
                "CHANGE_BATCH_TOO_LARGE: {total} envelopes exceed the {} cap",
                medulla_protocol_types::change_envelope::MAX_ENVELOPES_PER_BATCH
            ),
        );
    }
    if let Some(response) =
        change_envelope_batch_authority_error(req_id, verified_context, &envelopes)
    {
        return response;
    }

    let mut per_index: Vec<Option<txn_results::ChangeEnvelopeOutcome>> = vec![None; total];
    let (groups, ungrouped) = group_change_envelopes_by_graph(envelopes);
    for index in ungrouped {
        // Unreachable in practice: `change_envelope_batch_authority_error` above
        // already rejects the whole request if any envelope's mutation scope has
        // no graph name. Kept as an explicit conflict entry, not a silent gap,
        // in case that invariant ever changes.
        per_index[index] = Some(change_envelope_conflict(
            None,
            "ApplyChangeEnvelopes requires a graph-scoped mutation",
        ));
    }
    for (graph, group) in groups {
        let indices: Vec<usize> = group.iter().map(|(index, _)| *index).collect();
        let group_envelopes: Vec<medulla_protocol_types::change_envelope::ChangeEnvelope> =
            group.into_iter().map(|(_, envelope)| envelope).collect();
        let resp = dispatch_graph_op(
            state,
            &graph,
            req_id,
            caller,
            verified_context,
            Method::ApplyChangeEnvelopes {
                envelopes: group_envelopes,
            },
        )
        .await;
        scatter_change_envelope_group_results(&mut per_index, &indices, resp);
    }

    let results = per_index
        .into_iter()
        .map(|entry| {
            entry.unwrap_or_else(|| {
                change_envelope_conflict(None, "missing per-envelope result in batch response")
            })
        })
        .collect();
    Response::ok(
        req_id,
        ResultPayload::of::<txn_results::ApplyChangeEnvelopes>(txn_results::ChangeEnvelopeBatch {
            results,
        }),
    )
}

/// Per-envelope authority binding — mirrors the single `ApplyChangeEnvelope`
/// arm, minus the two batch-varying fields: the idempotency_key (per envelope,
/// enforced by the mutation-store idempotency table) and the graph (per
/// envelope, ACL-checked per group by `dispatch_graph_op`).
#[cfg(feature = "redb")]
fn change_envelope_batch_authority_error(
    req_id: u64,
    verified_context: &VerifiedRequestContext,
    envelopes: &[medulla_protocol_types::change_envelope::ChangeEnvelope],
) -> Option<Response> {
    let claims = verified_context.claims();
    let principal = verified_context.principal_persistence_id();
    for envelope in envelopes {
        // `ApplyChangeEnvelopes` groups and routes every envelope by graph name
        // (`group_change_envelopes_by_graph` below, then `dispatch_graph_op`), so
        // a native (non-graph) mutation scope — which reports no graph name at
        // all — can never be routed and must fail closed here rather than being
        // silently dropped or grouped under a sentinel.
        if envelope.mutation.identity.scope().graph_name().is_none()
            || envelope.mutation.identity.tenant().as_str() != claims.tenant
            || medulla_protocol_types::mutation_batch::batch_request_number(&envelope.mutation)
                != Some(req_id)
            // The CALLER is the outbox `actor` header, never the batch's serving
            // principal: RF-RULING-004's application note makes the latter this
            // engine's own on every domain, so comparing it would compare the
            // engine against itself and pass for any caller. The policy
            // comparison is gone with `policy_fingerprint`, an always-`None`
            // `Option<String>` that could only ever have refused every
            // caller-supplied envelope; the real policy revision is inside the
            // stable replay identity, where a change conflicts.
            || medulla_server_api::batch_compile::batch_actor(&envelope.mutation)
                != Some(principal.as_str())
        {
            return Some(Response::err(
                req_id,
                "ApplyChangeEnvelopes context does not match the verified request authority",
            ));
        }
    }
    None
}

/// Per-graph envelope groups, each entry carrying its graph name and the
/// `(request_index, envelope)` pairs staged for that graph in request order,
/// paired with the request indices of envelopes that had no graph to group by.
#[cfg(feature = "redb")]
type GroupedChangeEnvelopes = (
    Vec<(
        String,
        Vec<(
            usize,
            medulla_protocol_types::change_envelope::ChangeEnvelope,
        )>,
    )>,
    Vec<usize>,
);

/// Group envelopes by graph, preserving first-seen graph order and the
/// per-graph envelope order, and carrying each envelope's REQUEST index so the
/// per-graph results can be scattered back into request order.
///
/// Every envelope reaching this function already passed
/// `change_envelope_batch_authority_error`, which rejects the whole batch if
/// any envelope's mutation scope has no graph name — so in practice a native
/// (non-graph) scope never appears here. It is still handled explicitly
/// (returned as `ungrouped`, never silently coerced into a "" / sentinel
/// group) so a future change to the authority check cannot turn this into a
/// silent misroute.
#[cfg(feature = "redb")]
fn group_change_envelopes_by_graph(
    envelopes: Vec<medulla_protocol_types::change_envelope::ChangeEnvelope>,
) -> GroupedChangeEnvelopes {
    let mut graph_order: Vec<String> = Vec::new();
    let mut groups: std::collections::HashMap<
        String,
        Vec<(
            usize,
            medulla_protocol_types::change_envelope::ChangeEnvelope,
        )>,
    > = std::collections::HashMap::new();
    let mut ungrouped: Vec<usize> = Vec::new();
    for (index, envelope) in envelopes.into_iter().enumerate() {
        let Some(graph) = envelope
            .mutation
            .identity
            .scope()
            .graph_name()
            .map(|name| name.as_str().to_string())
        else {
            ungrouped.push(index);
            continue;
        };
        groups
            .entry(graph.clone())
            .or_insert_with(|| {
                graph_order.push(graph.clone());
                Vec::new()
            })
            .push((index, envelope));
    }
    let grouped = graph_order
        .into_iter()
        .map(|graph| {
            let group = groups.remove(&graph).expect("grouped graph is present");
            (graph, group)
        })
        .collect();
    (grouped, ungrouped)
}

/// Scatter one graph group's response back into request-ordered slots.
#[cfg(feature = "redb")]
fn scatter_change_envelope_group_results(
    per_index: &mut [Option<txn_results::ChangeEnvelopeOutcome>],
    indices: &[usize],
    response: Response,
) {
    // A transport/ACL/placement failure for the whole group (distinct from the
    // per-envelope atomic-batch abort, which returns Ok with conflict entries).
    let mut group_results = match declared_json_response::<txn_results::ChangeEnvelopeBatch>(
        response,
        "invalid batch response",
        "empty batch response",
    ) {
        Ok(batch) => batch.results.into_iter(),
        Err(error) => {
            for index in indices {
                per_index[*index] = Some(change_envelope_conflict(None, error.clone()));
            }
            return;
        }
    };
    for index in indices {
        per_index[*index] = Some(group_results.next().unwrap_or_else(|| {
            change_envelope_conflict(None, "missing per-envelope result in batch response")
        }));
    }
}

/// A `conflict` outcome for one envelope of an `ApplyChangeEnvelopes` batch.
fn change_envelope_conflict(
    envelope_id: Option<String>,
    error: impl Into<String>,
) -> txn_results::ChangeEnvelopeOutcome {
    txn_results::ChangeEnvelopeOutcome::Conflict(txn_results::ChangeEnvelopeConflict {
        envelope_id,
        error: error.into(),
    })
}

mod multi_graph;
#[cfg(feature = "redb")]
use multi_graph::declared_json_response;
#[cfg(test)]
pub(in crate::dispatch) use multi_graph::decode_multi_graph_batches;
pub use multi_graph::multi_graph_batch_update;

fn change_envelope_result(
    committed: &medulla_protocol_types_result_contract::change_envelope::ChangeEnvelopeCommit,
    projection_pending: bool,
) -> txn_results::ChangeEnvelopeApplied {
    txn_results::ChangeEnvelopeApplied {
        commit: committed.clone(),
        projection_pending,
        replication: None,
        write_conflict: None,
    }
}

/// Derive the native authority epoch from the registry-published graph
/// incarnation.  The caller cannot provide either value; a delete/recreate
/// therefore fences every capability from the retired incarnation.
pub fn work_item_capability_authority_epoch(incarnation_id: &str) -> u64 {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(incarnation_id.as_bytes());
    u64::from_be_bytes(digest[..8].try_into().expect("fixed digest width")).max(1)
}

async fn check_change_envelope_placement_fence(
    req_id: u64,
    #[cfg(feature = "raft")] graph_name: &str,
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
    #[cfg(feature = "raft")] routed_raft: Option<&medulla_raft::raft::multi::RoutedRaftHandle>,
) -> Result<(), Box<Response>> {
    #[cfg(feature = "raft")]
    if let Some(routed) = routed_raft {
        let leader = routed.handle.current_leader().await;
        if leader != Some(routed.handle.node_id) {
            return Err(Box::new(Response::stale_route(
                req_id,
                graph_name,
                routed.group_id,
                routed.epoch,
                leader,
                "ChangeEnvelope commits require the current placement leader",
            )));
        }
        if envelope.mutation.placement_epoch != routed.epoch
            || envelope.mutation.fencing_token != Some(routed.group_id)
        {
            return Err(Box::new(Response::stale_route(
                req_id,
                graph_name,
                routed.group_id,
                routed.epoch,
                leader,
                "ChangeEnvelope placement epoch or fencing token is stale",
            )));
        }
    } else {
        if envelope.mutation.placement_epoch != 0 || envelope.mutation.fencing_token.is_some() {
            return Err(Box::new(Response::err(
                req_id,
                "ChangeEnvelope carries a placement fence but no routed placement is active",
            )));
        }
    }
    #[cfg(not(feature = "raft"))]
    if envelope.mutation.placement_epoch != 0 || envelope.mutation.fencing_token.is_some() {
        return Err(Box::new(Response::err(
            req_id,
            "ChangeEnvelope carries a placement fence in a single-node build",
        )));
    }
    Ok(())
}

/// The already-resolved graph/placement identity a replicated ChangeEnvelope
/// commit needs; the envelope and its leader-selected timestamp stay explicit
/// because they are what is actually being replicated.
#[cfg(feature = "raft")]
struct ChangeEnvelopeReplicaCtx<'a> {
    state: &'a Arc<RwLock<ServerState>>,
    req_id: u64,
    graph_name: &'a str,
    graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
    tenant_scope: &'a str,
    fname: &'a str,
    routed_raft: Option<&'a medulla_raft::raft::multi::RoutedRaftHandle>,
}

/// Attempt the clustered replication path for `ApplyChangeEnvelope`: one log
/// entry, one native transaction on every replica, leader-selected timestamp
/// for byte-stable replay/follower records. `Some(resp)` means the request
/// was fully handled (locally or via a stale-route redirect) by this path;
/// `None` means no routed placement is active and the caller should fall
/// through to the local `commit_change_envelope` path.
#[cfg(feature = "raft")]
async fn try_replicate_change_envelope(
    ctx: ChangeEnvelopeReplicaCtx<'_>,
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
    source_budget: Option<&medulla_store::redb_store::enrichment_budget::SourceBudgetAuthority>,
    committed_at_ms: u64,
) -> Option<Response> {
    let ChangeEnvelopeReplicaCtx {
        state,
        req_id,
        graph_name,
        graph_type,
        tenant_scope,
        fname,
        routed_raft,
    } = ctx;
    let routed = routed_raft?;
    let attempt_nonce = envelope
        .mutation
        .envelope
        .operation()
        .and_then(|operation| operation.nonce_replay_key().ok())
        .map(|key| key.nonce);
    let mutation = match medulla_server_api_knob_config::RaftMutationContext::from_verified_request(
        envelope.mutation.batch_id.clone(),
        // The dispatch request number the batch was compiled for, read back
        // through the one encoder rather than from a second field.
        medulla_protocol_types::mutation_batch::batch_request_number(&envelope.mutation)
            .unwrap_or(req_id),
        attempt_nonce,
        tenant_scope,
        // The CALLER, which under RF-RULING-004's application note is the outbox
        // `actor` header -- never the serving principal, which is this engine's
        // own and would compare equal for every caller.
        medulla_server_api::batch_compile::batch_actor(&envelope.mutation)
            .unwrap_or_default()
            .to_string(),
        false,
        medulla_server_api_knob_config::RaftMutationTiming {
            placement_epoch: envelope.mutation.placement_epoch,
            fencing_token: envelope.mutation.fencing_token,
            created_at_ms: envelope.mutation.created_at_ms,
        },
    ) {
        Ok(context) => context,
        Err(error) => return Some(Response::err(req_id, error)),
    };
    let server_secret = timed_read(state).await.auth_secret.clone();
    let command =
        match medulla_raft_command::command::ReplicatedMutation::change_envelope_with_budget(
            envelope,
            source_budget,
            &server_secret,
        ) {
            Ok(command) => command,
            Err(error) => return Some(Response::err(req_id, error)),
        };
    let request = medulla_raft_command::request::RaftRequest {
        graph_fname: fname.to_string(),
        graph_name: graph_name.to_string(),
        graph_type,
        command,
        committed_at_ms,
        // The proposer names the counted writer; every replica counts it when it applies.
        mutation: mutation
            .with_write_principal(medulla_server_api::request_scope::current_writer()),
    };
    Some(match routed.handle.client_write(request).await {
        Ok(response) if response.native_error.is_some() => {
            Response::err(req_id, response.native_error.unwrap_or_default())
        }
        Ok(response) => match response.change_envelope_commit {
            Some(committed) => {
                let mut result = change_envelope_result(&committed, response.projection_pending);
                result.replication = Some(txn_results::ChangeEnvelopeReplication {
                    replicated: true,
                    group: routed.group_id,
                    epoch: routed.epoch,
                    fencing_token: routed.fencing_token(),
                });
                Response::ok(
                    req_id,
                    ResultPayload::of::<txn_results::ApplyChangeEnvelope>(result),
                )
            }
            None => Response::err(
                req_id,
                "replicated ChangeEnvelope returned no commit receipt",
            ),
        },
        Err(error) => {
            let leader = routed.handle.current_leader().await;
            Response::stale_route(
                req_id,
                graph_name,
                routed.group_id,
                routed.epoch,
                leader,
                error,
            )
        }
    })
}

#[cfg(feature = "raft")]
async fn try_replicate_new_change_envelope(
    known_replay: bool,
    ctx: ChangeEnvelopeReplicaCtx<'_>,
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
    source_budget: Option<&medulla_store::redb_store::enrichment_budget::SourceBudgetAuthority>,
    committed_at_ms: u64,
) -> Option<Response> {
    if known_replay {
        return None;
    }
    try_replicate_change_envelope(ctx, envelope, source_budget, committed_at_ms).await
}

/// How many operations one commit has at least when its rows and index entries are prepared while
/// it is written. For fewer the second task costs more than it saves.
const PREPARED_FROM: usize = 256;

/// Run the durable `commit` of `envelopes`, whose graph lane the caller holds, and prepare their
/// publication beside it (MEDULLA-TYPED-PACKS-R106.36).
async fn commit_and_prepare<T>(
    core: &Arc<medulla_graph_core::graph::GraphCore>,
    envelopes: &Arc<Vec<medulla_protocol_types::change_envelope::ChangeEnvelope>>,
    commit: impl std::future::Future<Output = T>,
) -> (T, Option<PreparedEnvelopes>) {
    let operations: usize = envelopes
        .iter()
        .map(|envelope| envelope.mutation.operations.len())
        .sum();
    if operations < PREPARED_FROM {
        return (commit.await, None);
    }
    let (core, envelopes) = (Arc::clone(core), Arc::clone(envelopes));
    let work = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        let began = std::time::Instant::now();
        let envelopes: Vec<_> = envelopes.iter().collect();
        let prepared = PreparedEnvelopes::prepare(&core, &envelopes);
        (prepared, began.elapsed())
    });
    let (answer, prepared) = tokio::join!(commit, work);
    let prepared = match prepared {
        Ok((prepared, took)) => {
            medulla_kernel::commit_clock::note(medulla_kernel::commit_clock::Stage::Prepare, took);
            prepared
        }
        Err(error) => {
            tracing::warn!(error = %error, "a publication could not be prepared");
            None
        }
    };
    (answer, prepared)
}

/// Publish what a durable commit wrote of `envelopes` in one step. A replayed envelope is not
/// published again. The answer is the failure of the publication, if it failed.
fn publish_committed(
    core: &Arc<medulla_graph_core::graph::GraphCore>,
    envelopes: &[medulla_protocol_types::change_envelope::ChangeEnvelope],
    commits: &[medulla_protocol_types_result_contract::change_envelope::ChangeEnvelopeCommit],
    prepared: Option<PreparedEnvelopes>,
    shard: u32,
) -> Option<String> {
    let written: Vec<_> = envelopes
        .iter()
        .zip(commits)
        .filter(|(_, commit)| !commit.replayed)
        .map(|(envelope, _)| envelope)
        .collect();
    let prepared = if written.len() == envelopes.len() {
        prepared
    } else {
        // It holds the rows of the replayed ones too.
        if let Some(prepared) = prepared {
            prepared.discard(core);
        }
        None
    };
    if written.is_empty() {
        return None;
    }
    medulla_server_mutation::mutation_batch::publish_envelopes(core, &written, prepared, shard)
        .err()
}

/// Commit a `ApplyChangeEnvelopes` batch and translate the durable result
/// (all-or-nothing per `crate::persist::sanitize`d graph) into the per-envelope
/// JSON result array the caller returns as `{"results": [...]}` -- success
/// entries and the atomic-abort's per-envelope conflict entries are the same
/// shape either way, so callers never have to branch on which happened.
async fn commit_change_envelope_batch_results(
    backend: &Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>,
    core: &Arc<medulla_graph_core::graph::GraphCore>,
    fname: &str,
    (envelopes, ends): (
        &Arc<Vec<medulla_protocol_types::change_envelope::ChangeEnvelope>>,
        &ReplacedEnds,
    ),
    committed_at_ms: u64,
) -> Vec<txn_results::ChangeEnvelopeOutcome> {
    let commit = backend.commit_change_envelopes(fname, envelopes, committed_at_ms);
    match commit_and_prepare(core, envelopes, commit).await {
        (Ok(commits), prepared) => {
            let shard = backend.shard_of(fname) as u32;
            let failed = publish_committed(core, envelopes, &commits, prepared, shard);
            commits
                .iter()
                .map(|committed| {
                    let failed = failed.clone().filter(|_| !committed.replayed);
                    change_envelope_applied_entry(committed, failed)
                })
                .collect()
        }
        (Err((failing_index, error)), prepared) => {
            if let Some(prepared) = prepared {
                prepared.discard(core);
            }
            change_envelope_abort_entries(envelopes, failing_index, &ends.restore(&error))
        }
    }
}

/// One committed envelope's result entry. A replayed envelope is an idempotent
/// skip and does NOT republish its projection; a freshly applied one does, and
/// a projection failure is surfaced as `projection_pending` rather than
/// pretending the durable commit did not happen.
fn change_envelope_applied_entry(
    committed: &medulla_protocol_types_result_contract::change_envelope::ChangeEnvelopeCommit,
    projection_error: Option<String>,
) -> txn_results::ChangeEnvelopeOutcome {
    let entry = change_envelope_result(committed, projection_error.is_some());
    if committed.replayed {
        txn_results::ChangeEnvelopeOutcome::IdempotentSkip(entry)
    } else {
        txn_results::ChangeEnvelopeOutcome::Applied(entry)
    }
}

/// The whole graph-batch aborted atomically — nothing committed. Report the
/// batch outcome per envelope honestly: the offender carries its own error; the
/// siblings carry the abort cause.
fn change_envelope_abort_entries(
    envelopes: &[medulla_protocol_types::change_envelope::ChangeEnvelope],
    failing_index: usize,
    error: &str,
) -> Vec<txn_results::ChangeEnvelopeOutcome> {
    envelopes
        .iter()
        .enumerate()
        .map(|(index, envelope)| {
            let this_error = if index == failing_index {
                error.to_string()
            } else {
                format!(
                    "ABORTED_ATOMIC_GRAPH_BATCH: sibling envelope {failing_index} failed ({error})"
                )
            };
            change_envelope_conflict(Some(envelope.envelope_id.clone()), this_error)
        })
        .collect()
}

pub async fn route_change_envelope_ops(
    ctx: GraphOpRouting<'_>,
    method: Method,
) -> Result<Response, Box<Method>> {
    match method {
        Method::ApplyChangeEnvelope { envelope } => {
            Ok(apply_one_change_envelope(ctx, *envelope).await)
        }
        Method::ApplyChangeEnvelopes { envelopes } => {
            Ok(apply_change_envelope_batch(ctx, envelopes).await)
        }
        Method::GetChangeEnvelope {
            envelope_id,
            tenant,
        } => Ok(read_change_envelope(ctx, envelope_id, tenant).await),
        Method::GetContentVersion { object_id, tenant } => {
            Ok(read_content_version(ctx, object_id, tenant).await)
        }
        Method::GetChangeCursor {
            source,
            partition,
            tenant,
        } => Ok(read_change_cursor(ctx, source, partition, tenant).await),
        other => Err(Box::new(other)),
    }
}

/// MEDULLA-ORCH-VOCAB-R801.3 — the request-boundary check of one envelope's
/// harness-component writes against the live graph (see
/// `crate::harness_admission` for the rules). Runs under the graph
/// write lock, before the durable commit.
fn harness_boundary_envelope(
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
    core: &Arc<medulla_graph_core::graph::GraphCore>,
) -> Result<(), String> {
    let mut state = medulla_h_graph_ops::harness_admission::HarnessBoundaryState::default();
    state.check_envelope(envelope, core)
}

/// Who sends an envelope: its rows are judged for this writer.
struct EnvelopeWriter<'a> {
    caller: Option<&'a str>,
    /// The persistence id of the verified principal, which the records of a draft name.
    principal: &'a str,
    tenant: &'a str,
    scopes: &'a [String],
    in_agent_run: bool,
    reader: medulla_graph_core::rls::Reader,
}

impl<'a> EnvelopeWriter<'a> {
    fn of(ctx: &GraphOpRouting<'a>, principal: &'a str) -> Self {
        Self {
            caller: ctx.caller,
            principal,
            tenant: ctx.tenant_scope,
            scopes: scopes_of(ctx.read_authority),
            in_agent_run: ctx
                .read_authority
                .as_ref()
                .and_then(GraphReadAuthority::carrier)
                .is_some_and(|carrier| carrier.acting_run().is_some()),
            reader: ctx
                .read_authority
                .as_ref()
                .map_or(medulla_graph_core::rls::Reader::Unknown, |authority| {
                    authority.reader().clone()
                }),
        }
    }
}

/// Refuse an envelope whose mutation writes a governance record, unless a System identity
/// applies it (MEDULLA-IDENTITY-R760.8), or a node row its caller may not write
/// (MEDULLA-IDENTITY-R760.4, R760.5). The mutation is judged operation by operation
/// against the stored rows, exactly as a routed row write is. A replicated apply was judged
/// on the leader that accepted the request.
///
/// An end of an edge the caller may not read is replaced by a missing one, so the commit answers
/// as it does for a missing end (MEDULLA-IDENTITY-R760.9). The replaced ids are returned: a
/// refusal of the commit names the ids the caller sent.
async fn admit_envelope_rows(
    state: &Arc<RwLock<ServerState>>,
    from: EnvelopeWriter<'_>,
    state_machine_authorized: bool,
    core: &Arc<medulla_graph_core::graph::GraphCore>,
    envelopes: &mut [medulla_protocol_types::change_envelope::ChangeEnvelope],
    lowered: &LoweredEnvelopes,
) -> Result<ReplacedEnds, String> {
    let EnvelopeWriter {
        caller,
        principal,
        tenant,
        scopes,
        in_agent_run,
        ref reader,
    } = from;
    let mut ends = ReplacedEnds::default();
    if state_machine_authorized {
        return Ok(ends);
    }
    // The envelopes of one request are for one graph, the one of `core`.
    let graph = envelopes
        .first()
        .and_then(|envelope| envelope.mutation.identity.scope().graph_name())
        .map(|name| name.as_str().to_string())
        .unwrap_or_default();
    let (owner, anonymous, system, isolation) = {
        let current = state.read().await;
        (
            current
                .registry
                .get(&graph)
                .and_then(|entry| entry.owner.clone()),
            current.local_anonymous,
            medulla_server_mutation::mutation::writer_is_system(&current.isolation, caller),
            current.isolation.clone(),
        )
    };
    let writer = match caller {
        // The owner of an instance without sign-in writes every row.
        _ if anonymous && system => None,
        Some(agent) => Some(RowWriter {
            isolation: &isolation,
            agent,
            principal: Some(principal),
            tenant,
            scopes,
            in_agent_run,
            reader,
        }),
        None if system => None,
        None => {
            return Err("ACCESS_DENIED: a change envelope requires a verified caller".to_string())
        }
    };
    for (index, envelope) in envelopes.iter_mut().enumerate() {
        // The rows of an RDF envelope passed the rule when they were written.
        let judged = lowered.contains(&index);
        keep_envelope_markings(core, writer.as_ref(), envelope)?;
        if let (Some(writer), false) = (writer, judged) {
            replace_unreadable_ends(writer, core, envelope, &mut ends)?;
        }
        for operation in &envelope.mutation.operations {
            medulla_server_api_knob_config::media_rows::refuse_named_media_rows(&operation.method)?;
            medulla_row_guards::governance_guard::refuse_governance_write(
                &operation.method,
                core.as_ref(),
                system,
            )?;
            if let (Some(writer), false) = (writer, judged) {
                writer.refuse(core, &operation.method)?;
                if matches!(operation.method, Method::ClearGraph) {
                    writer.admit_clear(core, &graph, owner.as_deref())?;
                }
            }
        }
    }
    // Judged last and for every writer, so it tells nothing of a row the caller cannot see.
    let operations = envelopes
        .iter()
        .flat_map(|envelope| &envelope.mutation.operations);
    medulla_server_mutation::mutation::refuse_moved_states(
        core.as_ref(),
        core.as_ref(),
        operations.map(|operation| &operation.method),
    )?;
    Ok(ends)
}

/// The verified scopes of a request; none without a verified authority.
fn scopes_of(
    authority: &Option<medulla_server_api_knob_config::carrier::GraphReadAuthority>,
) -> &[String] {
    authority
        .as_ref()
        .and_then(|authority| authority.carrier())
        .map_or(&[], |carrier| carrier.scopes())
}

/// Keep the markings of every stored row `envelope` replaces (MEDULLA-IDENTITY-R944).
fn keep_envelope_markings(
    core: &medulla_graph_core::graph::GraphCore,
    writer: Option<&RowWriter<'_>>,
    envelope: &mut medulla_protocol_types::change_envelope::ChangeEnvelope,
) -> Result<(), String> {
    // Both markings keys end with it.
    const SUFFIX: &[u8] = b"_markings";
    let marked = envelope.mutation.operations.iter().any(|operation| {
        matches!(&operation.method, Method::AddNode { node_id, .. }
        if core.get_node_properties(node_id).is_some_and(|stored| {
            stored
                .windows(SUFFIX.len())
                .any(|part| part == SUFFIX)
        })) || matches!(&operation.method, Method::BatchUpdate { .. })
    });
    if !marked {
        return Ok(());
    }
    let methods = envelope
        .mutation
        .operations
        .iter()
        .map(|operation| {
            medulla_server_api_knob_config::caller_rows::keep_markings(
                core,
                writer,
                operation.method.clone(),
            )
        })
        .collect();
    medulla_server_api::batch_compile::replace_methods(&mut envelope.mutation, methods)
}

/// Put a missing id in the place of every end of an edge of `envelope` that `writer` cannot read.
fn replace_unreadable_ends(
    writer: RowWriter<'_>,
    core: &medulla_graph_core::graph::GraphCore,
    envelope: &mut medulla_protocol_types::change_envelope::ChangeEnvelope,
    ends: &mut ReplacedEnds,
) -> Result<(), String> {
    let methods = envelope
        .mutation
        .operations
        .iter()
        .map(|operation| writer.with_readable_envelope_ends(core, operation.method.clone(), ends))
        .collect::<Result<Vec<_>, _>>()?;
    if ends.is_empty() {
        return Ok(());
    }
    medulla_server_api::batch_compile::replace_methods(&mut envelope.mutation, methods)
}

pub async fn apply_one_change_envelope(
    ctx: GraphOpRouting<'_>,
    envelope: medulla_protocol_types::change_envelope::ChangeEnvelope,
) -> Response {
    #[cfg(feature = "redb")]
    {
        apply_one_change_envelope_inner(ctx, None, envelope, None).await
    }
    #[cfg(not(feature = "redb"))]
    {
        apply_one_change_envelope_inner(ctx, None, envelope).await
    }
}

#[cfg(feature = "redb")]
pub async fn apply_repository_change_envelope(
    ctx: GraphOpRouting<'_>,
    held: GraphWriteGuard,
    envelope: medulla_protocol_types::change_envelope::ChangeEnvelope,
    source_budget: Option<medulla_store::redb_store::enrichment_budget::SourceBudgetAuthority>,
) -> Response {
    apply_one_change_envelope_inner(ctx, Some(held), envelope, source_budget).await
}

/// The graph write lock an engine-lowered envelope is compiled under.
///
/// An engine-lowered envelope (a scoped `IndexRepository`) carries the graph
/// version its route read. Reading that version before the write lock lets a
/// concurrent commit (the batch's own follow-on enrichment, any other writer)
/// advance the graph in between, and the envelope then meets a
/// `WRITE_CONFLICT` the caller never chose and cannot correct. Its route takes
/// this guard first, reads the version under it, and hands it to the apply.
pub type GraphWriteGuard = medulla_server_api_knob_config::routed_write_coalescer::GraphLockGuard;

/// Take the write lock of `graph_name` for an engine-lowered envelope.
pub async fn lock_graph_for_lowering(graph_name: &str) -> GraphWriteGuard {
    medulla_server_api_knob_config::routed_write_coalescer::lock_graph(graph_name).await
}

/// Apply an engine-lowered envelope whose version was read under `held`.
pub async fn apply_lowered_change_envelope(
    ctx: GraphOpRouting<'_>,
    held: GraphWriteGuard,
    envelope: medulla_protocol_types::change_envelope::ChangeEnvelope,
) -> Response {
    #[cfg(feature = "redb")]
    {
        apply_one_change_envelope_inner(ctx, Some(held), envelope, None).await
    }
    #[cfg(not(feature = "redb"))]
    {
        apply_one_change_envelope_inner(ctx, Some(held), envelope).await
    }
}

async fn apply_one_change_envelope_inner(
    ctx: GraphOpRouting<'_>,
    held: Option<GraphWriteGuard>,
    envelope: medulla_protocol_types::change_envelope::ChangeEnvelope,
    #[cfg(feature = "redb")] source_budget: Option<
        medulla_store::redb_store::enrichment_budget::SourceBudgetAuthority,
    >,
) -> Response {
    let req_id = ctx.req_id;
    #[cfg(feature = "redb")]
    if let Err(error) = medulla_store::redb_store::enrichment_budget::validate_source_envelope(
        &envelope,
        source_budget.as_ref(),
    ) {
        return Response::err(req_id, error);
    }
    let graph_name = ctx.graph_name;
    let core = ctx.core;
    let persistence = ctx.persistence;
    // MEDULLA-DURABLE-KERNEL-R084.3: the capture already released the state
    // guard, so this short read cannot invert the lock order.
    let write_conflict_strategy = ctx.state.read().await.write_conflict_strategy;
    let mut envelope = envelope;
    #[cfg(feature = "raft")]
    let state = ctx.state;
    #[cfg(feature = "raft")]
    let tenant_scope = ctx.tenant_scope;
    #[cfg(feature = "raft")]
    let routed_raft = ctx.routed_raft;
    #[cfg(feature = "raft")]
    let graph_type = ctx.graph_type;

    if let Err(resp) = check_change_envelope_placement_fence(
        req_id,
        #[cfg(feature = "raft")]
        graph_name,
        &envelope,
        #[cfg(feature = "raft")]
        routed_raft.as_ref(),
    )
    .await
    {
        return *resp;
    }

    #[cfg(feature = "shacl")]
    let ahead = match &held {
        Some(_) => None,
        None => evaluate_rdf_envelopes(&ctx, std::slice::from_ref(&envelope)).await,
    };
    let _mutation_guard = match held {
        Some(guard) => guard,
        None => {
            use medulla_server_api_knob_config::routed_write_coalescer as lanes;
            if let Err(error) = lanes::ready_for_the_lane().await {
                return Response::err(req_id, error);
            }
            lanes::lock_graph(graph_name).await
        }
    };
    // An envelope whose version is stale keeps its RDF operations; the version check below
    // refuses it.
    #[cfg(feature = "shacl")]
    let lowered =
        match lower_rdf_envelopes(&ctx, std::slice::from_mut(&mut envelope), false, ahead).await {
            Ok(lowered) => lowered,
            Err((_, error)) => return Response::err(req_id, error),
        };
    #[cfg(not(feature = "shacl"))]
    let lowered = LoweredEnvelopes::new();
    // MEDULLA-ORCH-VOCAB-R801.3: the harness-component writes of this envelope are
    // graph-relative (a supersession must name the CURRENT version, a
    // published version must not mutate), so they are verified under the
    // write lock, before any durable work.
    if let Err(error) = harness_boundary_envelope(&envelope, core) {
        return Response::err(req_id, error);
    }
    // MEDULLA-IDENTITY-R760.8: the envelope's mutation is a client-supplied batch of row
    // writes, so it is judged as the writes it commits.
    let principal = ctx.verified_context.principal_persistence_id();
    let ends = match admit_envelope_rows(
        ctx.state,
        EnvelopeWriter::of(&ctx, &principal),
        ctx.state_machine_authorized,
        core,
        std::slice::from_mut(&mut envelope),
        &lowered,
    )
    .await
    {
        Ok(ends) => ends,
        Err(error) => return Response::err(req_id, error),
    };
    // MEDULLA-REPO-INGEST-R002.651.2: a supersession edge and its mark come as a
    // pair and name known facts; a refusal returns before any durable work.
    if let Err(error) =
        medulla_h_graph::supersession_admission::check_supersessions(&envelope, core)
    {
        return Response::err(req_id, error);
    }
    let fname = medulla_kernel::persist::sanitize(graph_name);
    let (backend, known_replay, write_conflict) = match prepare_change_envelope_commit(
        persistence.as_ref(),
        &fname,
        &mut envelope,
        EnvelopeVersionScope {
            graph_name,
            strategy: write_conflict_strategy,
            core,
        },
    )
    .await
    {
        Ok(prepared) => prepared,
        Err(error) => return Response::err(req_id, ends.restore(&error)),
    };
    #[cfg(not(feature = "raft"))]
    let _ = known_replay;
    let committed_at_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms()
        .max(envelope.mutation.created_at_ms);

    #[cfg(feature = "raft")]
    if let Some(resp) = try_replicate_new_change_envelope(
        known_replay,
        ChangeEnvelopeReplicaCtx {
            state,
            req_id,
            graph_name,
            graph_type,
            tenant_scope,
            fname: &fname,
            routed_raft: routed_raft.as_ref(),
        },
        &envelope,
        source_budget.as_ref(),
        committed_at_ms,
    )
    .await
    {
        return match resp.refusal_text() {
            Some(refusal) if !ends.is_empty() => Response::err(req_id, ends.restore(&refusal)),
            _ => resp,
        };
    }

    let envelopes = Arc::new(vec![envelope]);
    let envelope = &envelopes[0];
    let commit = async {
        #[cfg(feature = "redb")]
        {
            if let Some(authority) = source_budget {
                backend
                    .commit_repository_change_envelope(&fname, envelope, authority, committed_at_ms)
                    .await
            } else {
                backend
                    .commit_change_envelope(&fname, envelope, committed_at_ms)
                    .await
            }
        }
        #[cfg(not(feature = "redb"))]
        {
            backend
                .commit_change_envelope(&fname, envelope, committed_at_ms)
                .await
        }
    };
    let (committed_result, prepared) = commit_and_prepare(core, &envelopes, commit).await;
    let committed = match committed_result {
        Ok(committed) => committed,
        Err(error) => {
            if let Some(prepared) = prepared {
                prepared.discard(core);
            }
            // Keep a declared admission code (e.g. INVALID_ARGUMENT from
            // `ChangeEnvelope::validate`) first so `Response::err` keeps it and its
            // detail; an uncoded storage failure is reported as INTERNAL with its
            // detail, not as an unclassified refusal (spec: MEDULLA-DURABLE-KERNEL-R043.8).
            return Response::err(
                req_id,
                medulla_protocol_types_result_contract::error_registry::classify_refusal(
                    "INTERNAL",
                    "ApplyChangeEnvelope atomic commit failed: ",
                    &ends.restore(&error),
                ),
            );
        }
    };
    let commits = [committed];
    let failed = publish_committed(
        core,
        &envelopes,
        &commits,
        prepared,
        backend.shard_of(&fname) as u32,
    );
    let mut result = change_envelope_result(&commits[0], failed.is_some());
    result.write_conflict = write_conflict;
    Response::ok(
        req_id,
        ResultPayload::of::<txn_results::ApplyChangeEnvelope>(result),
    )
}

/// A writer that lost the native scope version to a concurrent commit is
/// refused `WRITE_CONFLICT` by the kernel before the stream's content-version
/// precondition runs. When the committed stream version no longer chains from
/// the envelope's previous digest, the writer is owed `STALE_CONTENT_VERSION`
/// instead: a retry of the same envelope cannot succeed.
pub(crate) async fn stale_content_or(
    backend: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    fname: &str,
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
    error: String,
) -> String {
    let object_id = envelope.content_version.object_id.as_str();
    let Ok(current) = backend
        .read_content_version(
            fname,
            envelope.mutation.identity.tenant().as_str(),
            object_id,
        )
        .await
    else {
        return error;
    };
    let previous = envelope.content_version.previous_digest.as_deref();
    match current {
        Some(current) if previous != Some(current.digest.as_str()) => format!(
            "STALE_CONTENT_VERSION: object '{object_id}' expected previous digest does not match"
        ),
        None if previous.is_some() => {
            format!("STALE_CONTENT_VERSION: object '{object_id}' has no prior version")
        }
        _ => error,
    }
}

/// What the served version check needs to resolve a stale expectation
/// (MEDULLA-DURABLE-KERNEL-R084.3).
struct EnvelopeVersionScope<'a> {
    graph_name: &'a str,
    strategy: medulla_mutation_types::write_conflict::MergeStrategy,
    core: &'a Arc<medulla_graph_core::graph::GraphCore>,
}

async fn prepare_change_envelope_commit(
    backend: Option<&Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    graph_fname: &str,
    envelope: &mut medulla_protocol_types::change_envelope::ChangeEnvelope,
    scope: EnvelopeVersionScope<'_>,
) -> Result<
    (
        Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>,
        bool,
        Option<medulla_mutation_types::write_conflict::WriteConflictEvidence>,
    ),
    String,
> {
    let backend = backend.cloned().ok_or_else(|| {
        "ApplyChangeEnvelope requires a configured persistence backend".to_string()
    })?;
    let known_replay = change_envelope_is_known_replay(&backend, graph_fname, envelope).await?;
    let Err(conflict) = validate_change_envelope_version(
        envelope,
        scope.core.version(),
        known_replay,
        scope.graph_name,
    )?
    else {
        return Ok((backend, known_replay, None));
    };
    match resolve_envelope_conflict(envelope, conflict, scope.strategy, scope.core) {
        Ok((resolved, evidence)) => {
            *envelope = resolved;
            Ok((backend, known_replay, Some(evidence)))
        }
        Err(refusal) => Err(refusal.to_string()),
    }
}

/// A retry may arrive after unrelated graph writes advanced the serving
/// version. Recover the exact durable envelope before applying the live
/// version fence; byte-identical content is a replay, while the same id with
/// different content remains a conflict in the backend ledger.
async fn change_envelope_is_known_replay(
    backend: &Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>,
    graph_fname: &str,
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
) -> Result<bool, String> {
    let record = backend
        .read_change_envelope(graph_fname, &envelope.envelope_id)
        .await
        .map_err(|error| format!("ApplyChangeEnvelope replay lookup failed: {error}"))?;
    let Some(record) = record else {
        return Ok(false);
    };
    // A retry is a new attempt: it carries its own nonce, so the comparison
    // takes the stored attempt's nonce before checking the content is identical.
    let mut submitted = envelope.clone();
    if let Some(stored_attempt) = record.envelope.mutation.envelope.operation() {
        if submitted.mutation.envelope.operation().is_some() {
            submitted
                .mutation
                .envelope
                .rebind_attempt(stored_attempt.authority.nonce)?;
        }
    }
    let stored = rmp_serde::to_vec_named(&record.envelope).ok();
    let submitted = rmp_serde::to_vec_named(&submitted).ok();
    Ok(stored.is_some() && stored == submitted)
}

/// The outer `Err` is a malformed envelope; the inner `Err` is a stale
/// expectation, typed with the graph name as its scope
/// (MEDULLA-DURABLE-KERNEL-R084.3). A known replay skips the check.
fn validate_change_envelope_version(
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
    current_version: u64,
    known_replay: bool,
    graph_name: &str,
) -> Result<Result<(), medulla_mutation_types::write_conflict::WriteConflict>, String> {
    let medulla_protocol_types::mutation_batch::VersionExpectation::Graph(expected) =
        envelope.mutation.version_expectation
    else {
        return Err("ApplyChangeEnvelope requires a graph version expectation".to_string());
    };
    if expected != current_version && !known_replay {
        return Ok(Err(medulla_mutation_types::write_conflict::WriteConflict {
            expected,
            actual: current_version,
            scope: graph_name.to_owned(),
        }));
    }
    Ok(Ok(()))
}

/// A stale envelope the strategy did not resolve (MEDULLA-DURABLE-KERNEL-R084.4).
/// `Display` is the served refusal: the declared code first, then the three
/// values and the evidence (MEDULLA-DURABLE-KERNEL-R084.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvelopeConflictRefusal {
    pub conflict: medulla_mutation_types::write_conflict::WriteConflict,
    pub evidence: medulla_mutation_types::write_conflict::WriteConflictEvidence,
    /// `true` under a merge strategy (`WRITE_CONFLICT_UNMERGEABLE`).
    pub unmergeable: bool,
}

impl std::fmt::Display for EnvelopeConflictRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let code = if self.unmergeable {
            "WRITE_CONFLICT_UNMERGEABLE"
        } else {
            "WRITE_CONFLICT"
        };
        let evidence = serde_json::to_string(&self.evidence).unwrap_or_default();
        write!(
            f,
            "{code}: expected {}, actual {}, scope {}; evidence {evidence}",
            self.conflict.expected, self.conflict.actual, self.conflict.scope
        )
    }
}

/// Resolve a stale envelope under `strategy` (MEDULLA-DURABLE-KERNEL-R084.3).
///
/// `Refuse` returns the conflict at once. A merge strategy needs every
/// operation to be `AddNode` on an existing node; each such operation's
/// properties are resolved against the current node with
/// `resolve_write_conflict`, the expectation is moved to the actual version
/// and the envelope is resealed. Every outcome carries its evidence and moves
/// `medulla_write_conflicts_total` (MEDULLA-DURABLE-KERNEL-R084.5). The kernel
/// `STALE_VERSION` check in `admit_fresh` stays the last guard.
pub fn resolve_envelope_conflict(
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
    conflict: medulla_mutation_types::write_conflict::WriteConflict,
    strategy: medulla_mutation_types::write_conflict::MergeStrategy,
    core: &medulla_graph_core::graph::GraphCore,
) -> Result<
    (
        medulla_protocol_types::change_envelope::ChangeEnvelope,
        medulla_mutation_types::write_conflict::WriteConflictEvidence,
    ),
    EnvelopeConflictRefusal,
> {
    use medulla_mutation_types::write_conflict::{
        ConflictWinner, MergeStrategy, WriteConflictEvidence,
    };
    let refuse = |conflict: medulla_mutation_types::write_conflict::WriteConflict| {
        let evidence = WriteConflictEvidence {
            conflict_scope: conflict.scope.clone(),
            strategy,
            winner: ConflictWinner::Existing,
        };
        medulla_kernel::metrics::process()
            .write_conflict(strategy.as_str(), evidence.winner.as_str());
        EnvelopeConflictRefusal {
            conflict,
            evidence,
            unmergeable: strategy != MergeStrategy::Refuse,
        }
    };
    if strategy == MergeStrategy::Refuse {
        return Err(refuse(conflict));
    }
    let mut resolved = envelope.clone();
    for operation in &mut resolved.mutation.operations {
        let Method::AddNode {
            node_id,
            properties_msgpack,
        } = &mut operation.method
        else {
            return Err(refuse(conflict));
        };
        let Some(current_blob) = core.get_node_properties(node_id) else {
            return Err(refuse(conflict));
        };
        let decode = |bytes: &[u8]| {
            rmp_serde::from_slice::<std::collections::BTreeMap<String, serde_json::Value>>(bytes)
        };
        let (Ok(current), Ok(incoming)) = (decode(&current_blob), decode(properties_msgpack))
        else {
            return Err(refuse(conflict));
        };
        let merged = match medulla_mutation_types::write_conflict::resolve_write_conflict(
            &conflict, strategy, &current, &incoming,
        ) {
            Ok(merged) => merged,
            Err(conflict) => return Err(refuse(conflict)),
        };
        let Ok(encoded) = rmp_serde::to_vec_named(&merged) else {
            return Err(refuse(conflict));
        };
        *properties_msgpack = encoded;
    }
    resolved.mutation.version_expectation =
        medulla_protocol_types::mutation_batch::VersionExpectation::Graph(conflict.actual);
    let digest = match &resolved.mutation.envelope {
        medulla_protocol_types::mutation_batch::MutationEnvelope::Operation(operation) => {
            operation.method_schema_digest
        }
        medulla_protocol_types::mutation_batch::MutationEnvelope::Maintenance(_) => {
            return Err(refuse(conflict));
        }
    };
    if resolved.mutation.reseal_envelope(digest).is_err() {
        return Err(refuse(conflict));
    }
    let winner = ConflictWinner::for_strategy(strategy);
    medulla_kernel::metrics::process().write_conflict(strategy.as_str(), winner.as_str());
    Ok((
        resolved,
        WriteConflictEvidence {
            conflict_scope: conflict.scope,
            strategy,
            winner,
        },
    ))
}

/// The positions of the envelopes that carry the rows of their RDF operations.
type LoweredEnvelopes = std::collections::HashSet<usize>;

/// Rewrite the RDF operations of `envelopes`, one commit in order, as rows. The caller holds
/// the graph lock and the access check has passed. A stale envelope is refused here when
/// `refuse_stale` is set and left to the caller's version check otherwise. A refusal names the
/// envelope it is for. `ahead` is what [`evaluate_rdf_envelopes`] found before the lock.
#[cfg(feature = "shacl")]
async fn lower_rdf_envelopes(
    ctx: &GraphOpRouting<'_>,
    envelopes: &mut [medulla_protocol_types::change_envelope::ChangeEnvelope],
    refuse_stale: bool,
    ahead: Option<medulla_h_sparql::rdf::Evaluated>,
) -> Result<LoweredEnvelopes, (usize, String)> {
    let Some(persistence) = ctx.persistence.as_ref() else {
        return Ok(LoweredEnvelopes::new());
    };
    let authority = present_authority(ctx).await.map_err(|error| (0, error))?;
    let Some(write) = rdf_write(ctx, authority.as_ref()) else {
        return Ok(LoweredEnvelopes::new());
    };
    let mut version = ctx.core.version();
    if medulla_server_api_knob_config::routed_write_coalescer::is_before_the_lane() {
        // The version these envelopes were compiled at was a guess: others may have written
        // before the lock was taken. They follow the version the graph has now, which is the
        // durable one (MEDULLA-DURABLE-KERNEL-R031.2).
        version = medulla_server_api::batch_compile::authoritative_graph_version(
            persistence,
            &medulla_kernel::persist::sanitize(ctx.graph_name),
            ctx.core,
        )
        .await
        .map_err(|error| (0, error))?;
        for (index, envelope) in envelopes.iter_mut().enumerate() {
            envelope.mutation.version_expectation =
                medulla_protocol_types::mutation_batch::VersionExpectation::Graph(
                    version.saturating_add(index as u64),
                );
        }
    }
    medulla_h_sparql::rdf::lower_envelopes(write, envelopes, version, refuse_stale, ahead).await
}

/// Evaluate the RDF operations of `envelopes` before the graph lock is taken, for a writer that
/// asked for it (`before_the_lane`), so that other writers of the graph wait for the commit only
/// (MEDULLA-TYPED-PACKS-R106.19).
#[cfg(feature = "shacl")]
async fn evaluate_rdf_envelopes(
    ctx: &GraphOpRouting<'_>,
    envelopes: &[medulla_protocol_types::change_envelope::ChangeEnvelope],
) -> Option<medulla_h_sparql::rdf::Evaluated> {
    if !medulla_server_api_knob_config::routed_write_coalescer::is_before_the_lane() {
        return None;
    }
    // The rights are read before any row.
    let authority = present_authority(ctx).await.ok()?;
    let write = rdf_write(ctx, authority.as_ref())?;
    let began = std::time::Instant::now();
    let found = medulla_h_sparql::rdf::evaluate_envelopes(write, envelopes).await;
    medulla_kernel::commit_clock::note(
        medulla_kernel::commit_clock::Stage::Evaluate,
        began.elapsed(),
    );
    found
}

/// The authority of the caller by the policy as it stands now. It may have changed since the
/// request was admitted, while the caller waited for the lock of the graph.
#[cfg(feature = "shacl")]
async fn present_authority(ctx: &GraphOpRouting<'_>) -> Result<Option<GraphReadAuthority>, String> {
    let Some(admitted) = ctx.read_authority else {
        return Ok(None);
    };
    let state = ctx.state.read().await;
    if admitted.stands_in(&state.isolation) {
        return Ok(Some(admitted.clone()));
    }
    GraphReadAuthority::from_verified(ctx.verified_context, &state.isolation).map(Some)
}

#[cfg(feature = "shacl")]
fn rdf_write<'a>(
    ctx: &'a GraphOpRouting<'_>,
    read_authority: Option<&'a GraphReadAuthority>,
) -> Option<medulla_h_sparql::rdf::EnvelopeRdfWrite<'a>> {
    Some(medulla_h_sparql::rdf::EnvelopeRdfWrite {
        state: ctx.state,
        graph: ctx.graph_name,
        core: ctx.core,
        read_authority,
        backend: ctx.persistence.as_ref()?.as_ref(),
    })
}

async fn apply_change_envelope_batch(
    ctx: GraphOpRouting<'_>,
    envelopes: Vec<medulla_protocol_types::change_envelope::ChangeEnvelope>,
) -> Response {
    let req_id = ctx.req_id;
    let graph_name = ctx.graph_name;
    let core = ctx.core.clone();
    let persistence = ctx.persistence.clone();
    #[cfg(feature = "raft")]
    let routed_raft = ctx.routed_raft.clone();

    #[cfg(feature = "raft")]
    if routed_raft.is_some() {
        return Response::err(
            req_id,
            "CHANGE_BATCH_UNAVAILABLE_UNDER_PLACEMENT: use per-envelope ApplyChangeEnvelope",
        );
    }
    #[cfg(feature = "shacl")]
    let ahead = evaluate_rdf_envelopes(&ctx, &envelopes).await;
    if let Err(error) =
        medulla_server_api_knob_config::routed_write_coalescer::ready_for_the_lane().await
    {
        return Response::err(req_id, error);
    }
    let _mutation_guard =
        medulla_server_api_knob_config::routed_write_coalescer::lock_graph(graph_name).await;
    for envelope in &envelopes {
        if envelope.mutation.placement_epoch != 0 || envelope.mutation.fencing_token.is_some() {
            return Response::err(
                req_id,
                "ChangeEnvelope carries a placement fence in a single-node build",
            );
        }
    }
    let mut envelopes = envelopes;
    #[cfg(feature = "shacl")]
    let lowered = match lower_rdf_envelopes(&ctx, &mut envelopes, true, ahead).await {
        Ok(lowered) => lowered,
        Err((index, error)) => {
            return Response::ok(
                req_id,
                ResultPayload::of::<txn_results::ApplyChangeEnvelopes>(
                    txn_results::ChangeEnvelopeBatch {
                        results: change_envelope_abort_entries(&envelopes, index, &error),
                    },
                ),
            );
        }
    };
    #[cfg(not(feature = "shacl"))]
    let lowered = LoweredEnvelopes::new();
    // MEDULLA-ORCH-VOCAB-R801.3: the harness-component writes of the batch are
    // graph-relative, so they are verified under the write lock, before the
    // atomic commit. ONE boundary state spans the batch, in envelope order,
    // so a supersession may name a version written by an earlier envelope of
    // the same write.
    let mut harness = medulla_h_graph_ops::harness_admission::HarnessBoundaryState::default();
    for (index, envelope) in envelopes.iter().enumerate() {
        if let Err(error) = harness.check_envelope(envelope, &core) {
            // The check error already carries its declared refusal code
            // first (`CODE: detail`); keep it there, so `Response::err`
            // serves the code verbatim instead of classifying the wrapped
            // message as an unclassified refusal. The batch context rides
            // in the detail.
            return Response::err(
                req_id,
                format!("{error} (envelope {index}: {})", envelope.envelope_id),
            );
        }
    }
    // MEDULLA-IDENTITY-R760.8: every envelope's row writes are judged before any commits.
    let principal = ctx.verified_context.principal_persistence_id();
    let ends = match admit_envelope_rows(
        ctx.state,
        EnvelopeWriter::of(&ctx, &principal),
        ctx.state_machine_authorized,
        &core,
        &mut envelopes,
        &lowered,
    )
    .await
    {
        Ok(ends) => ends,
        Err(error) => return Response::err(req_id, error),
    };
    let committed_at_ms = envelopes.iter().fold(
        medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
        |acc, e| acc.max(e.mutation.created_at_ms),
    );
    let Some(backend) = persistence.as_ref() else {
        return Response::err(
            req_id,
            "ApplyChangeEnvelopes requires a configured persistence backend",
        );
    };
    let fname = medulla_kernel::persist::sanitize(graph_name);
    let results = commit_change_envelope_batch_results(
        backend,
        &core,
        &fname,
        (&Arc::new(envelopes), &ends),
        committed_at_ms,
    )
    .await;
    Response::ok(
        req_id,
        ResultPayload::of::<txn_results::ApplyChangeEnvelopes>(txn_results::ChangeEnvelopeBatch {
            results,
        }),
    )
}

/// Read failures carry a stable code and a fixed, non-sensitive detail. The
/// persistence error itself may include paths, keys, or backend diagnostics.
fn change_read_failure(req_id: u64, detail: &'static str) -> Response {
    Response::err(req_id, format!("ENGINE_UNAVAILABLE: {detail}"))
}

async fn read_change_envelope(
    ctx: GraphOpRouting<'_>,
    envelope_id: String,
    tenant: String,
) -> Response {
    let req_id = ctx.req_id;
    let graph_name = ctx.graph_name;
    let Some(backend) = ctx.persistence.as_ref() else {
        return change_read_failure(req_id, "change-envelope persistence is unavailable");
    };
    let fname = medulla_kernel::persist::sanitize(graph_name);
    match backend.read_change_envelope(&fname, &envelope_id).await {
        Ok(Some(record))
            if record.envelope.mutation.identity.tenant().as_str() == tenant
                && record
                    .envelope
                    .mutation
                    .identity
                    .scope()
                    .graph_name()
                    .map(medulla_mutation_types::mutation_scope::LogicalName::as_str)
                    == Some(graph_name) =>
        {
            Response::ok(
                req_id,
                ResultPayload::of::<
                    medulla_protocol_types::result_contract::query::GetChangeEnvelope,
                >(Some(record)),
            )
        }
        Ok(Some(_)) => Response::err(req_id, "ACCESS_DENIED: envelope tenant mismatch"),
        Ok(None) => Response::ok(
            req_id,
            ResultPayload::of::<medulla_protocol_types::result_contract::query::GetChangeEnvelope>(
                None,
            ),
        ),
        Err(_) => change_read_failure(req_id, "change-envelope read failed"),
    }
}

async fn read_content_version(
    ctx: GraphOpRouting<'_>,
    object_id: String,
    tenant: String,
) -> Response {
    let req_id = ctx.req_id;
    let graph_name = ctx.graph_name;
    let Some(backend) = ctx.persistence.as_ref() else {
        return change_read_failure(req_id, "content-version persistence is unavailable");
    };
    let fname = medulla_kernel::persist::sanitize(graph_name);
    match backend
        .read_content_version(&fname, &tenant, &object_id)
        .await
    {
        Ok(version) => Response::ok(
            req_id,
            ResultPayload::of_ref::<
                medulla_protocol_types::result_contract::query::GetContentVersion,
            >(&version),
        ),
        Err(_) => change_read_failure(req_id, "content-version read failed"),
    }
}

async fn read_change_cursor(
    ctx: GraphOpRouting<'_>,
    source: String,
    partition: String,
    tenant: String,
) -> Response {
    let req_id = ctx.req_id;
    let graph_name = ctx.graph_name;
    let Some(backend) = ctx.persistence.as_ref() else {
        return change_read_failure(req_id, "change-cursor persistence is unavailable");
    };
    let fname = medulla_kernel::persist::sanitize(graph_name);
    match backend
        .read_change_cursor(&fname, &tenant, &source, &partition)
        .await
    {
        Ok(cursor) => Response::ok(
            req_id,
            ResultPayload::of_ref::<medulla_protocol_types::result_contract::query::GetChangeCursor>(
                &cursor,
            ),
        ),
        Err(_) => change_read_failure(req_id, "change-cursor read failed"),
    }
}

#[cfg(test)]
mod error_contract_tests {
    use super::change_read_failure;

    #[test]
    fn change_reads_serve_declared_code_with_opaque_backend_detail() {
        for (method, detail) in [
            ("GetChangeEnvelope", "change-envelope read failed"),
            ("GetContentVersion", "content-version read failed"),
            ("GetChangeCursor", "change-cursor read failed"),
        ] {
            let response = change_read_failure(29, detail);
            assert_eq!(response.error.as_deref(), Some("ENGINE_UNAVAILABLE"));
            assert_eq!(response.error_detail.as_deref(), Some(detail));
            assert!(medulla_capabilities::error_routing::method_allows_error(
                method,
                "ENGINE_UNAVAILABLE"
            ));
        }
    }
}
