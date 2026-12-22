//! Private transaction commit_multi_graph implementation.

use super::*;
#[cfg(feature = "redb")]
#[cfg(feature = "raft")]
use medulla_persistence::AsRedb;
#[cfg(feature = "raft")]
use medulla_raft::raft::RaftStateExt;
use medulla_server_mutation::mutation_batch::RowOwner;

pub(super) struct CommitSlice {
    graph_name: String,
    // read only by the raft commit path, like `graph_type`
    #[cfg_attr(not(feature = "raft"), allow(dead_code))]
    graph_fname: String,
    #[cfg_attr(not(feature = "raft"), allow(dead_code))]
    graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
    methods: Vec<Method>,
    /// The graph version the write-set was planned on; the commit refuses when the graph has
    /// moved (MEDULLA-FEDERATED-QUERY-R749.1). `None` commits on whatever version is current.
    expected_version: Option<u64>,
    /// The verified tenant scope that owns the child commit. Ownership is never inferred from
    /// the graph name, which an absolute-IRI graph name cannot be (MEDULLA-FEDERATED-QUERY-R750).
    tenant: String,
    /// Whether the slice is an image whose rows already carry their stamps.
    stamped: bool,
}

/// One graph's write-set of a coordinated commit, with the version it was planned on.
pub struct CoordinatedGraphWrite {
    pub graph_name: String,
    pub graph_type: medulla_protocol_types_result_contract::support_04::GraphType,
    pub methods: Vec<Method>,
    /// `Some(version)` refuses `SPARQL_UPDATE_BASE_STALE` when the graph is no longer at it.
    pub expected_version: Option<u64>,
}

/// Commit a MULTI-GRAPH staged transaction (CONCEPT:MEDULLA-KG.txn.routes-cross-shard-txn — Lane N wire). Builds a
/// per-graph slice from the default-graph write-set + each `extra_writes` graph
/// (validating existence + Write access on each), then:
///
///   * **Cross-shard (≥2 Raft groups) + active cluster** → route the staged write-set
///     through [`crate::raft::cross_shard_txn::CrossShardCoordinator::commit_cross_shard`]:
///     the 2PC coordinator prepares each participant group durably (commit-before-vote),
///     logs ONE durable decision (the atomic commit point), then applies every slice
///     through its group's Raft `client_write`. All-or-nothing across groups,
///     recovery-resolvable. `Bool(true)` on COMMIT, `Bool(false)` on ABORT.
///   * **Single-group collapse, OR no active cluster (incl. a non-raft build)** →
///     commit each graph slice as a deterministic child MutationBatch under a durable
///     multi-graph coordinator saga. Re-entry resumes idempotent children and records
///     one terminal parent receipt, so no staged graph is silently dropped. What the
///     transaction read is checked before the first graph is written, under the lanes of
///     all graphs; a conflict answers `Bool(false)` and writes nothing.
pub(super) async fn commit_multi_graph(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    caller: Option<&str>,
    coordinator_id: &str,
    txn: GraphTxnState,
    attempt_nonce: Option<Nonce>,
) -> Response {
    // Build the per-graph slices: the default graph (its write_set) + every extra
    // graph. Each graph must exist + the caller must hold Write on it.
    let mut slices: Vec<CommitSlice> = Vec::new();
    let read_core = {
        let s = state.read().await;
        let Some(read) = s.registry.get(&txn.graph) else {
            return Response::err(req_id, format!("Graph '{}' not found", txn.graph));
        };
        let read_core = Arc::clone(&read.core);
        let mut per_graph: Vec<(String, Vec<Method>)> =
            vec![(txn.graph.clone(), txn.write_set.clone())];
        for (g, ops) in &txn.extra_writes {
            per_graph.push((g.clone(), ops.clone()));
        }
        per_graph.sort_by(|left, right| left.0.cmp(&right.0));
        for (graph_name, methods) in per_graph {
            let entry = match s.registry.get(&graph_name) {
                Some(e) => e,
                None => return Response::err(req_id, format!("Graph '{}' not found", graph_name)),
            };
            if !consensus_apply_is_authorized() {
                if let Err(denied) = check_graph_access(
                    &s.isolation,
                    caller,
                    &graph_name,
                    entry.graph_type,
                    entry.owner.as_deref(),
                    entry.importing.as_deref(),
                    AccessLevel::Write,
                ) {
                    return Response::err(req_id, denied);
                }
            }
            slices.push(CommitSlice {
                graph_fname: medulla_kernel::persist::sanitize(&graph_name),
                graph_type: entry.graph_type,
                graph_name,
                methods,
                expected_version: None,
                tenant: txn.tenant_scope.clone(),
                stamped: false,
            });
        }
        read_core
    };

    let admit = || {
        let _barrier = read_core.txn();
        txn.validate(&read_core)
    };
    commit_recoverable_slices(
        state,
        req_id,
        caller,
        coordinator_id,
        slices,
        admit,
        attempt_nonce,
    )
    .await
}

pub async fn commit_coordinated_graph_methods_with_nonce(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    caller: Option<&str>,
    coordinator_id: &str,
    graph_methods: Vec<CoordinatedGraphWrite>,
    tenant_scope: &str,
    attempt_nonce: Option<Nonce>,
) -> Response {
    let mut slices = Vec::with_capacity(graph_methods.len());
    let named = graph_methods
        .iter()
        .map(|write| write.graph_name.clone())
        .collect();
    let _open = match medulla_server_api::api::reentry::open_graphs(state, named).await {
        Ok(open) => open,
        Err(refusal) => return Response::err(req_id, refusal),
    };
    {
        let current = state.read().await;
        for write in graph_methods {
            let CoordinatedGraphWrite {
                graph_name,
                graph_type,
                methods,
                expected_version,
            } = write;
            let Some(entry) = current.registry.get(&graph_name) else {
                return Response::err(req_id, format!("Graph '{graph_name}' not found"));
            };
            if entry.graph_type != graph_type {
                return Response::err(
                    req_id,
                    format!("Graph '{graph_name}' changed type during coordination"),
                );
            }
            if !consensus_apply_is_authorized() {
                if let Err(denied) = check_graph_access(
                    &current.isolation,
                    caller,
                    &graph_name,
                    entry.graph_type,
                    entry.owner.as_deref(),
                    entry.importing.as_deref(),
                    AccessLevel::Write,
                ) {
                    return Response::err(req_id, denied);
                }
            }
            slices.push(CommitSlice {
                graph_fname: medulla_kernel::persist::sanitize(&graph_name),
                graph_type,
                graph_name,
                methods,
                expected_version,
                tenant: tenant_scope.to_string(),
                stamped: true,
            });
        }
    }
    // Every graph is checked before the first one is written, so a plan whose graph moved
    // aborts with nothing to restore. The per-graph check under the commit lane (below) closes
    // the window between this read and the write.
    for slice in &slices {
        let Some(expected) = slice.expected_version else {
            continue;
        };
        let current = state.read().await;
        let entry = match current.registry.loaded(&slice.graph_name) {
            Ok(entry) => entry,
            Err(refusal) => return Response::err(req_id, refusal),
        };
        let Some(entry) = entry else {
            continue;
        };
        let actual = entry.core.version();
        if actual != expected {
            return Response::err(
                req_id,
                format!(
                    "SPARQL_UPDATE_BASE_STALE: graph '{}' was planned at version {expected} and is now at {actual}",
                    slice.graph_name
                ),
            );
        }
    }
    slices.sort_by(|left, right| left.graph_name.cmp(&right.graph_name));
    commit_recoverable_slices(
        state,
        req_id,
        caller,
        coordinator_id,
        slices,
        || true,
        attempt_nonce,
    )
    .await
}

/// `admit` decides on the local route, under the lanes of all graphs, whether the plan may be
/// written; see [`medulla_server_mutation::mutation_batch::commit_internal_graphs`].
pub(super) async fn commit_recoverable_slices(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    caller: Option<&str>,
    coordinator_id: &str,
    slices: Vec<CommitSlice>,
    admit: impl FnOnce() -> bool + Send,
    attempt_nonce: Option<Nonce>,
) -> Response {
    // MEDULLA-IDENTITY-R760.8: the one judgement of every multi-graph plan, whether a
    // transaction or a coordinated SPARQL update staged it, before any slice is written
    // by the single-group or the cross-shard route. A replicated apply was judged by the
    // coordinator that proposed it.
    if !consensus_apply_is_authorized() {
        let s = state.read().await;
        let writes = slices.iter().map(|slice| {
            (
                slice.graph_name.as_str(),
                slice.methods.iter().collect::<Vec<_>>(),
            )
        });
        if let Err(refused) = super::receipts::refuse_governance_plan(&s, caller, writes) {
            return Response::err(req_id, refused);
        }
    }
    // ── CROSS-SHARD: a multi-graph span over ≥2 Raft groups routes through 2PC ──
    #[cfg(feature = "raft")]
    {
        let (multi, backend) = {
            let s = state.read().await;
            (s.multi_raft(), s.persistence.clone())
        };
        let recoverable_in_flight = backend
            .as_ref()
            .and_then(|value| value.as_redb())
            .map(|redb| {
                let id = cross_shard_transaction_id(coordinator_id);
                redb.xshard_decision_retain_get(&id)
            })
            .transpose();
        let recoverable_in_flight = match recoverable_in_flight {
            Ok(value) => value.unwrap_or(false),
            Err(error) => {
                return Response::err(
                    req_id,
                    format!("cross-shard recovery lookup failed: {error}"),
                );
            }
        };
        if let Some(multi) = multi {
            if recoverable_in_flight
                || multi
                    .router()
                    .is_cross_shard(slices.iter().map(|slice| slice.graph_name.as_str()))
            {
                return commit_cross_shard(state, req_id, caller, coordinator_id, multi, slices)
                    .await;
            }
        } else if recoverable_in_flight {
            return Response::err(
                req_id,
                "cross-shard transaction recovery is waiting for the Raft groups",
            );
        }
    }

    // ── Single-group collapse OR no cluster: apply each slice locally ──
    apply_slices_locally(
        state,
        req_id,
        caller,
        coordinator_id,
        &slices,
        admit,
        attempt_nonce,
    )
    .await
}

/// Route a cross-shard multi-graph txn through the 2PC coordinator (CONCEPT:MEDULLA-KG.txn.routes-cross-shard-txn).
#[cfg(feature = "raft")]
pub(super) async fn commit_cross_shard(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    _caller: Option<&str>,
    coordinator_id: &str,
    multi: std::sync::Arc<medulla_raft::raft::multi::MultiRaft>,
    slices: Vec<CommitSlice>,
) -> Response {
    use medulla_raft_xshard::cross_shard_txn::CrossShardCoordinator;
    use medulla_raft_xshard::cross_shard_txn::CrossShardTxn;
    use medulla_raft_xshard::cross_shard_txn::GraphSlice;
    use medulla_raft_xshard::cross_shard_txn::TxnOutcome;

    let backend = {
        let s = state.read().await;
        s.persistence.clone()
    };
    let Some(backend) = backend else {
        return Response::err(req_id, "cross-shard txn requires a persistence backend");
    };
    // GOC-13 fencing: capture each participant's CURRENT placement route (the same
    // `(group, epoch, fencing_token)` triple `execute_consensus_transaction`'s
    // `build_consensus_transaction_fanout` already captures for its own participant
    // fanout) alongside the slice, so `CrossShardCoordinator::prepare_participant`
    // can reject a participant whose placement moved between when this slice was
    // built and when it durably prepares (CONCEPT:MEDULLA-KG.txn.harness-crash "stale/
    // fenced participant" gap).
    let mut x_slices: Vec<GraphSlice> = Vec::with_capacity(slices.len());
    for s in slices {
        let route = multi.route_graph(&s.graph_name).await;
        x_slices.push(GraphSlice {
            graph_name: s.graph_name,
            graph_fname: s.graph_fname,
            graph_type: s.graph_type,
            methods: s.methods,
            placement_epoch: route.epoch,
            fencing_token: route.placed.then_some(route.fencing_token()),
            admits_records: Some(
                medulla_kernel::kernel::dispatch_support::record_writes().admitted(),
            ),
        });
    }
    let coord = CrossShardCoordinator::new(multi, backend.clone());
    let xtxn = CrossShardTxn {
        txn_id: cross_shard_transaction_id(coordinator_id),
        slices: x_slices,
        owners: Vec::new(),
        certificate: None,
    };
    let result = match coord.commit_cross_shard_recoverable(&xtxn).await {
        Ok(TxnOutcome::Committed) => ResultPayload::Bool(true),
        Ok(TxnOutcome::Aborted) => ResultPayload::Bool(false),
        Err(e) => return Response::err(req_id, format!("cross-shard commit failed: {e}")),
    };
    Response::ok(req_id, result)
}

/// Apply each graph's slice locally through a deterministic child MutationBatch
/// (CONCEPT:MEDULLA-KG.txn.routes-cross-shard-txn — the single-group / single-node
/// multi-graph path), subordinate to the prepared/committed transaction receipt opened
/// by [`commit`]. Used when the span collapses to one Raft group or no cluster is
/// active. Returns `Bool(true)`, or `Bool(false)` when `admit` declines.
pub(super) async fn apply_slices_locally(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    caller: Option<&str>,
    coordinator_id: &str,
    slices: &[CommitSlice],
    admit: impl FnOnce() -> bool + Send,
    attempt_nonce: Option<Nonce>,
) -> Response {
    use medulla_server_mutation::mutation_batch::{
        commit_internal_graphs, CommitOrigin, CommitScope, InternalGraphCommitRequest,
    };
    let principal = match txn_receipt_principal(caller) {
        Ok(principal) => principal,
        Err(error) => return Response::err(req_id, error),
    };
    let (backend, cores) = {
        let s = state.read().await;
        let mut cores = Vec::with_capacity(slices.len());
        for slice in slices {
            let Some(entry) = s.registry.get(&slice.graph_name) else {
                return Response::err(req_id, format!("Graph '{}' not found", slice.graph_name));
            };
            cores.push(Arc::clone(&entry.core));
        }
        (s.persistence.clone(), cores)
    };
    let Some(backend) = backend else {
        return Response::err(req_id, "multi-graph commit requires durable persistence");
    };
    let records = medulla_kernel::kernel::dispatch_support::record_writes().admitted();
    let child_ids: Vec<String> = slices
        .iter()
        .map(|slice| child_batch_id(coordinator_id, &slice.graph_name))
        .collect();
    let requests = slices
        .iter()
        .zip(&cores)
        .zip(&child_ids)
        .map(|((slice, core), child_id)| {
            InternalGraphCommitRequest::new(
                Some(&backend),
                core,
                CommitOrigin {
                    request_id: req_id,
                    principal: Some(&principal),
                },
                CommitScope {
                    tenant: slice.tenant.as_str(),
                    graph: &slice.graph_name,
                },
                child_id,
                slice.methods.clone(),
                &ResultPayload::Bool(true),
            )
            .with_attempt_nonce(attempt_nonce)
            .with_expected_source_version(slice.expected_version)
            .with_row_owner(match caller {
                _ if slice.stamped => RowOwner::Stamped,
                Some(agent) => RowOwner::Agent(agent),
                None => RowOwner::Principal,
            })
            .with_governance_writer(records)
        })
        .collect();
    match commit_internal_graphs(requests, admit).await {
        Ok(committed) => Response::ok(req_id, ResultPayload::Bool(committed)),
        Err(stopped) if stopped.error.starts_with("SPARQL_UPDATE_BASE_STALE") => {
            Response::err(req_id, stopped.error)
        }
        Err(stopped) => Response::err(req_id, stopped_commit_refusal(req_id, &stopped)),
    }
}

/// What the caller of a commit that stopped is told. The refusal of the graph itself takes the form
/// it has on the wire, so a text without a declared code stays in the operator log.
fn stopped_commit_refusal(
    req_id: u64,
    stopped: &medulla_server_mutation::mutation_batch::GraphsCommitStopped,
) -> String {
    if stopped.written.is_empty() {
        return format!("multi-graph child commit failed: {}", stopped.error);
    }
    let cause = Response::err(req_id, stopped.error.as_str())
        .refusal_text()
        .unwrap_or_default();
    let written: Vec<String> = stopped
        .written
        .iter()
        .map(|graph| format!("'{graph}'"))
        .collect();
    format!(
        "TRANSACTION_PARTIALLY_COMMITTED: written: {}; graph '{}' refused ({cause}); repeat Commit \
         with the same transaction id and idempotency key to write the graphs that are missing",
        written.join(", "),
        stopped.graph,
    )
}

/// The batch id of the child that writes `graph` for the transaction `coordinator_id`.
pub fn child_batch_id(coordinator_id: &str, graph: &str) -> String {
    medulla_server_api::batch_compile::opaque_coordinator_key(
        "multi-graph-child",
        graph,
        coordinator_id,
    )
}
