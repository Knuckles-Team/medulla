use super::*;
#[cfg(feature = "redb")]
use medulla_persistence::AsRedb;
#[cfg(feature = "redb")]
use medulla_protocol_types_result_contract::fanout::{ShardFanoutOutcome, ShardFanoutReport};
#[cfg(feature = "redb")]
use medulla_protocol_types_result_contract::result_contract::transactions as txn_results;
#[cfg(feature = "redb")]
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;
#[cfg(any(feature = "redb", test))]
use medulla_server_graph_request_boundary::dispatch::shared::MAX_NESTED_MSGPACK_BYTES;
#[cfg(any(feature = "redb", test))]
use medulla_server_graph_request_boundary::dispatch::shared::MAX_NESTED_MSGPACK_ITEMS;

/// Apply a batched cross-graph write (CONCEPT:MEDULLA-KG.storage.multi-graph-batch-write).
///
/// `batches_msgpack` decodes to `Vec<(graph_name, operations_msgpack)>` where each
/// inner blob is exactly a [`Method::BatchUpdate`] payload. Every sub-batch is
/// dispatched through the ordinary per-graph write path
/// ([`dispatch_graph_op`]) CONCURRENTLY on the async runtime, so distinct graphs
/// take DISTINCT per-graph write locks and commit across the K redb shard writers
/// in parallel — the client pays ONE round-trip instead of N that each re-acquire
/// a lock. Reuses the existing `BatchUpdate` primitive, so persistence /
/// Raft / CDC / access-control all apply per sub-batch exactly as a normal batch.
///
/// The reply is `{"results": {graph: <batch_result>}, "errors": {graph: msg}}`;
/// one graph's failure never aborts the others (partial-success contract).
#[cfg(feature = "redb")]
pub async fn multi_graph_batch_update(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    caller: Option<&str>,
    verified_context: &VerifiedRequestContext,
    batches_msgpack: &[u8],
) -> Response {
    let batches = match decode_multi_graph_batches(batches_msgpack) {
        Ok(batches) => batches,
        Err(error) => {
            return Response::err(
                req_id,
                format!(
                    "{}: {error}",
                    medulla_types_contract::contract::EngineErrorCode::InvalidArgument.as_str()
                ),
            )
        }
    };
    let backend = {
        let s = timed_read(state).await;
        s.persistence.clone()
    };
    let Some(backend) = backend else {
        return Response::err(req_id, "multi-graph batch requires durable persistence");
    };
    let Some(redb) = backend.as_redb() else {
        return Response::err(req_id, "multi-graph batch requires durable redb");
    };
    #[cfg(feature = "raft")]
    let clustered = timed_read(state).await.multi_raft.is_some();
    #[cfg(not(feature = "raft"))]
    let clustered = false;
    let saga =
        match begin_multi_graph_saga(redb, req_id, verified_context, batches_msgpack, clustered) {
            Ok(saga) => saga,
            Err(response) => return *response,
        };
    let report = if batches.is_empty() {
        txn_results::MultiGraphBatchReport::default()
    } else {
        run_multi_graph_batches(
            state,
            backend.as_ref(),
            req_id,
            caller,
            verified_context,
            batches,
        )
        .await
    };
    finish_multi_graph_report(redb, req_id, saga, report)
}

/// Encode the assembled partial-success report as the declared result and close the
/// saga (when there is one) over it.
#[cfg(feature = "redb")]
fn finish_multi_graph_report(
    redb: &medulla_persistence::redb_backend::RedbBackend,
    req_id: u64,
    saga: Option<medulla_server_ops::api::admin::saga::AdminSaga>,
    report: txn_results::MultiGraphBatchReport,
) -> Response {
    match ResultPayload::of::<txn_results::MultiGraphBatchUpdate>(report) {
        Ok(result) => finish_multi_graph_batch(redb, req_id, saga, result),
        Err(error) => Response::err(req_id, error),
    }
}

/// The declared JSON body of a successful in-process response; its error, or the
/// named refusal when it answered an invalid or no body.
#[cfg(feature = "redb")]
pub fn declared_json_response<T: serde::de::DeserializeOwned>(
    response: Response,
    invalid: &str,
    absent: &str,
) -> Result<T, String> {
    if let Some(refusal) = response.refusal_text() {
        return Err(refusal);
    }
    match response.result {
        Some(ResultPayload::Json(value)) => {
            serde_json::from_value(value).map_err(|error| format!("{invalid}: {error}"))
        }
        _ => Err(absent.to_string()),
    }
}

/// Open the durable admin saga that makes a single-node multi-graph batch
/// idempotent. A clustered node has no saga (raft already orders each
/// sub-batch). `Err` is this request's final response — a begin failure, or the
/// replayed result of an attempt that already committed.
#[cfg(feature = "redb")]
fn begin_multi_graph_saga(
    redb: &medulla_persistence::redb_backend::RedbBackend,
    req_id: u64,
    verified_context: &VerifiedRequestContext,
    batches_msgpack: &[u8],
    clustered: bool,
) -> Result<Option<medulla_server_ops::api::admin::saga::AdminSaga>, Box<Response>> {
    if clustered {
        return Ok(None);
    }
    let method = Method::MultiGraphBatchUpdate {
        batches_msgpack: batches_msgpack.to_vec(),
    };
    let saga = begin_multi_graph_authorized_saga(redb, req_id, verified_context, &method)?;
    finish_multi_graph_saga_begin(req_id, saga)
}

#[cfg(feature = "redb")]
fn begin_multi_graph_authorized_saga(
    redb: &medulla_persistence::redb_backend::RedbBackend,
    req_id: u64,
    verified_context: &VerifiedRequestContext,
    method: &Method,
) -> Result<medulla_server_ops::api::admin::saga::AdminSaga, Box<Response>> {
    let authority = CarrierAuthority::from_verified(verified_context)
        .map_err(|error| Box::new(Response::err(req_id, error)))?;
    medulla_server_ops::api::admin::saga::begin_authenticated_admin_saga(
        redb,
        req_id,
        &authority,
        method,
        medulla_mutation_types::mutation_scope::DurabilityDomain::MultiGraph,
        authority.attempt_nonce(),
    )
    .map_err(|error| Box::new(Response::err(req_id, error)))
}

/// The refusal for a retry that meets its own saga still Prepared: the attempt may have written
/// part of its graphs, so the engine does not run it a second time. It carries its wire code and
/// the saga id (MEDULLA-DURABLE-KERNEL-R068.1).
#[cfg(any(feature = "redb", test))]
fn prepared_saga_refusal(saga_id: &str) -> String {
    format!(
        "SAGA_PREPARED_REQUIRES_RESOLUTION: multi-graph saga {saga_id} is Prepared; \
         the engine refuses to re-execute it and the saga needs resolution"
    )
}

#[cfg(feature = "redb")]
fn finish_multi_graph_saga_begin(
    req_id: u64,
    saga: medulla_server_ops::api::admin::saga::AdminSaga,
) -> Result<Option<medulla_server_ops::api::admin::saga::AdminSaga>, Box<Response>> {
    if saga.prepared {
        return Err(Box::new(Response::err(
            req_id,
            prepared_saga_refusal(&saga.batch.batch_id),
        )));
    }
    if let Some(result) = saga.replayed.clone() {
        return Err(Box::new(Response::ok(req_id, result)));
    }
    Ok(Some(saga))
}

/// Close the saga (when there is one) over the assembled partial-success reply.
#[cfg(feature = "redb")]
fn finish_multi_graph_batch(
    redb: &medulla_persistence::redb_backend::RedbBackend,
    req_id: u64,
    saga: Option<medulla_server_ops::api::admin::saga::AdminSaga>,
    result: ResultPayload,
) -> Response {
    let Some(saga) = saga else {
        return Response::ok(req_id, result);
    };
    match medulla_server_ops::api::admin::saga::finish_admin_saga(
        redb,
        saga.batch,
        saga.created_at_ms,
        result,
    ) {
        Ok(result) => Response::ok(req_id, result),
        Err(error) => Response::err(req_id, error),
    }
}

/// The failed outcome of one sub-batch: the registered code in front of the
/// refusal text, or the internal code when the answer carried none.
#[cfg(feature = "redb")]
fn failed_outcome(error: &str) -> ShardFanoutOutcome {
    match error.split_once(": ") {
        Some((code, message))
            if !code.is_empty()
                && code
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') =>
        {
            ShardFanoutOutcome::Failed {
                code: code.to_string(),
                message: message.to_string(),
            }
        }
        _ => ShardFanoutOutcome::Failed {
            code: medulla_types_contract::contract::ServerErrorCode::Internal
                .as_str()
                .to_string(),
            message: error.to_string(),
        },
    }
}

/// Record one sub-batch's outcome. A graph lands in `results` with its
/// `BatchUpdate` report, or in `errors` -- its own failure, or a success that
/// answered no valid report -- so the reply names every graph exactly once.
/// The returned outcome is the sub-batch's `ShardFanoutReport` outcome.
#[cfg(feature = "redb")]
fn record_multi_graph_result(
    report: &mut txn_results::MultiGraphBatchReport,
    graph: String,
    response: Response,
) -> ShardFanoutOutcome {
    match declared_json_response::<txn_results::BatchUpdateReport>(
        response,
        "sub-batch answered an invalid BatchUpdate report",
        "sub-batch answered no BatchUpdate report",
    ) {
        Ok(batch) => {
            report.results.insert(graph, batch);
            ShardFanoutOutcome::Committed
        }
        Err(error) => {
            let outcome = failed_outcome(&error);
            report.errors.insert(graph, error);
            outcome
        }
    }
}

/// One sub-batch's dispatch with the evidence its report carries.
#[cfg(feature = "redb")]
struct Dispatched {
    graph: String,
    index: usize,
    shard: usize,
    queued_us: u64,
    commit_us: u64,
    response: Response,
}

/// Group sub-batches by the shard writer that owns their graph
/// (MEDULLA-DURABLE-KERNEL-R099.2). Request order is kept inside each group;
/// routing costs one `shard_of` call per sub-batch.
#[cfg(any(feature = "redb", test))]
fn group_by_shard<T>(
    batches: Vec<(String, T)>,
    shard_of: impl Fn(&str) -> usize,
) -> std::collections::BTreeMap<usize, Vec<(String, T)>> {
    let mut groups: std::collections::BTreeMap<usize, Vec<(String, T)>> =
        std::collections::BTreeMap::new();
    for (graph, ops) in batches {
        let shard = shard_of(&medulla_kernel::persist::sanitize(&graph));
        groups.entry(shard).or_default().push((graph, ops));
    }
    groups
}

/// Fan the sub-batches onto one task per shard writer so distinct shards commit
/// concurrently (MEDULLA-DURABLE-KERNEL-R099.2). Inside a task the group's
/// sub-batches run one after another in request order through
/// `dispatch_graph_op`; sub-batches on one shard would serialize on its single
/// writer anyway.
#[cfg(feature = "redb")]
async fn run_multi_graph_batches(
    state: &Arc<RwLock<ServerState>>,
    backend: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    req_id: u64,
    caller: Option<&str>,
    verified_context: &VerifiedRequestContext,
    batches: Vec<(String, serde_bytes::ByteBuf)>,
) -> txn_results::MultiGraphBatchReport {
    let mut report = txn_results::MultiGraphBatchReport::default();
    let caller_owned = caller.map(str::to_string);
    let started = std::time::Instant::now();
    let indexed: Vec<(String, (usize, serde_bytes::ByteBuf))> = batches
        .into_iter()
        .enumerate()
        .map(|(index, (graph, ops))| (graph, (index, ops)))
        .collect();
    let mut set = tokio::task::JoinSet::new();
    for (shard, group) in group_by_shard(indexed, |fname| backend.shard_of(fname)) {
        let state = Arc::clone(state);
        let caller_owned = caller_owned.clone();
        let verified_context = VerifiedRequestContext::clone(verified_context);
        set.spawn(medulla_server_api::request_scope::task(async move {
            let metrics = medulla_kernel::metrics::process();
            let queued_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            let mut out = Vec::with_capacity(group.len());
            for (graph, (index, ops)) in group {
                metrics.shard_writer_begin(shard);
                let dispatched_at = std::time::Instant::now();
                let response = dispatch_graph_op(
                    &state,
                    &graph,
                    req_id,
                    caller_owned.as_deref(),
                    &verified_context,
                    Method::BatchUpdate {
                        operations_msgpack: ops.into_vec(),
                    },
                )
                .await;
                let elapsed = dispatched_at.elapsed();
                metrics.shard_writer_end(shard, elapsed.as_secs_f64());
                out.push(Dispatched {
                    graph,
                    index,
                    shard,
                    queued_us,
                    commit_us: u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX),
                    response,
                });
            }
            out
        }));
    }

    let mut fanout: Vec<(usize, ShardFanoutReport)> = Vec::new();
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok(results) => {
                for done in results {
                    let graph = done.graph.clone();
                    let outcome = record_multi_graph_result(&mut report, done.graph, done.response);
                    fanout.push((
                        done.index,
                        ShardFanoutReport {
                            graph,
                            shard_index: u32::try_from(done.shard).unwrap_or(u32::MAX),
                            queued_us: done.queued_us,
                            commit_us: done.commit_us,
                            outcome,
                        },
                    ));
                }
            }
            Err(join_err) => {
                // A panicked/cancelled shard task — surface it, don't abort.
                let _ = join_err;
                let key = format!("__join_error_{}", report.errors.len());
                report
                    .errors
                    .insert(key, "sub-batch execution failed".to_string());
            }
        }
    }
    fanout.sort_by_key(|(index, _)| *index);
    report.fanout = fanout.into_iter().map(|(_, entry)| entry).collect();
    report
}

#[cfg(not(feature = "redb"))]
pub async fn multi_graph_batch_update(
    _state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    _caller: Option<&str>,
    _verified_context: &VerifiedRequestContext,
    _batches_msgpack: &[u8],
) -> Response {
    Response::err(
        req_id,
        "multi-graph batch requires a build with durable redb support",
    )
}

#[cfg(any(any(feature = "redb", test), test))]
const MAX_MULTI_GRAPH_BATCHES: usize =
    medulla_protocol_types_result_contract::fanout::MAX_FANOUT_SUB_BATCHES;
#[cfg(any(feature = "redb", test))]
const MAX_MULTI_GRAPH_NAME_BYTES: usize = 512;
#[cfg(any(feature = "redb", test))]
const MAX_MULTI_GRAPH_OPERATIONS_BYTES: usize = 32 * 1024 * 1024;
#[cfg(any(feature = "redb", test))]
const MAX_MULTI_GRAPH_TOTAL_OPERATIONS_BYTES: usize = 64 * 1024 * 1024;
#[cfg(any(feature = "redb", test))]
const MAX_MULTI_GRAPH_OPERATION_ITEMS: usize = 500_000;

#[cfg(any(feature = "redb", test))]
pub fn decode_multi_graph_batches(
    batches_msgpack: &[u8],
) -> Result<Vec<(String, serde_bytes::ByteBuf)>, String> {
    // The outer request preflight protects this decoder on the served path. Keep
    // the check local as well so direct unit/library callers cannot bypass it.
    let batches: Vec<(String, serde_bytes::ByteBuf)> = medulla_types::msgpack::decode_bounded(
        batches_msgpack,
        medulla_types::msgpack::MsgpackLimits::new(
            MAX_NESTED_MSGPACK_BYTES,
            MAX_NESTED_MSGPACK_ITEMS,
            64,
        ),
    )
    .map_err(|_| "invalid multi-graph batch payload".to_string())?;
    if batches.len() > MAX_MULTI_GRAPH_BATCHES {
        return Err("multi-graph batch count exceeds the resource limit".to_string());
    }
    let mut names = std::collections::HashSet::with_capacity(batches.len());
    let mut total_operations_bytes = 0usize;
    for (graph, operations) in &batches {
        if graph.trim().is_empty()
            || graph.len() > MAX_MULTI_GRAPH_NAME_BYTES
            || graph.chars().any(char::is_control)
        {
            return Err("multi-graph batch contains an invalid graph identifier".to_string());
        }
        if !names.insert(graph.as_str()) {
            return Err("multi-graph batch contains a duplicate graph identifier".to_string());
        }
        total_operations_bytes = total_operations_bytes
            .checked_add(operations.len())
            .ok_or_else(|| "multi-graph batch exceeds the resource limit".to_string())?;
        if total_operations_bytes > MAX_MULTI_GRAPH_TOTAL_OPERATIONS_BYTES {
            return Err("multi-graph batch exceeds the resource limit".to_string());
        }
        medulla_server_graph_request_boundary::dispatch::request_boundary::preflight::validate_nested_msgpack(
            operations,
            MAX_MULTI_GRAPH_OPERATIONS_BYTES,
            MAX_MULTI_GRAPH_OPERATION_ITEMS,
        )
        .map_err(str::to_string)?;
    }
    Ok(batches)
}

#[cfg(test)]
mod fanout_cap_tests {
    use super::*;

    fn encoded(count: usize) -> Vec<u8> {
        let batches: Vec<(String, serde_bytes::ByteBuf)> = (0..count)
            .map(|i| (format!("g{i}"), serde_bytes::ByteBuf::new()))
            .collect();
        rmp_serde::to_vec(&batches).unwrap()
    }

    // spec: MEDULLA-DURABLE-KERNEL-R099.1
    #[test]
    fn sub_batch_cap_is_the_fanout_limit() {
        assert_eq!(MAX_MULTI_GRAPH_BATCHES, 256);
        let over = decode_multi_graph_batches(&encoded(257)).unwrap_err();
        assert!(over.contains("batch count exceeds"), "{over}");
        let at_cap = decode_multi_graph_batches(&encoded(256));
        assert!(
            !at_cap
                .err()
                .is_some_and(|e| e.contains("batch count exceeds")),
            "256 sub-batches must pass the count check"
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R099.2
    #[cfg(feature = "redb")]
    #[test]
    fn groups_keep_request_order_within_a_shard() {
        let k = 4;
        let names: Vec<String> = (0..8).map(|i| format!("graph-{i}")).collect();
        let batches: Vec<(String, usize)> = names
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, g)| (g, i))
            .collect();
        let shard = |fname: &str| medulla_persistence_shardops::shard_layout::shard_index(fname, k);
        let groups = group_by_shard(batches, shard);
        let mut seen = 0;
        for (idx, group) in &groups {
            assert!(*idx < k);
            for (graph, _) in group {
                assert_eq!(shard(&medulla_kernel::persist::sanitize(graph)), *idx);
            }
            let order: Vec<usize> = group.iter().map(|(_, i)| *i).collect();
            let mut sorted = order.clone();
            sorted.sort_unstable();
            assert_eq!(order, sorted, "request order is kept within shard {idx}");
            seen += group.len();
        }
        assert_eq!(seen, 8, "every sub-batch lands in exactly one group");
    }
}

#[cfg(test)]
mod prepared_saga_refusal_tests {
    use super::prepared_saga_refusal;

    // spec: MEDULLA-DURABLE-KERNEL-R068.1
    #[test]
    fn a_prepared_saga_refusal_leads_with_its_code_and_names_the_saga() {
        let text = prepared_saga_refusal("saga-7");
        assert!(text.starts_with("SAGA_PREPARED_REQUIRES_RESOLUTION: "));
        assert!(text.contains("saga-7"));
    }
}
