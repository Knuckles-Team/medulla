#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
use crate::dispatch::*;
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
use medulla_persistence::AsRedb;
#[cfg(all(feature = "redb", feature = "security", feature = "sparql-http"))]
use medulla_server_graph_request_boundary::dispatch::shared::timed_read;

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
const MAX_PRIVATE_COORDINATOR_PLAN_BYTES: usize = 256 * 1024 * 1024;

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn seal_private_coordinator_plan<T: serde::Serialize>(
    backend: &medulla_persistence::redb_backend::RedbBackend,
    plan: &T,
) -> Result<(String, Vec<u8>), String> {
    let cipher = backend.transaction_recovery_cipher().ok_or_else(|| {
        format!(
            "coordinator recovery requires {} to be configured",
            medulla_kernel::crypto::ENCRYPTION_KEY_ENV
        )
    })?;
    seal_private_coordinator_plan_with_cipher(&cipher, plan)
}

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn seal_private_coordinator_plan_with_cipher<T: serde::Serialize>(
    cipher: &medulla_kernel::crypto::ValueCipher,
    plan: &T,
) -> Result<(String, Vec<u8>), String> {
    use sha2::{Digest, Sha256};
    let plaintext = rmp_serde::to_vec_named(plan).map_err(|error| error.to_string())?;
    if plaintext.is_empty() || plaintext.len() > MAX_PRIVATE_COORDINATOR_PLAN_BYTES {
        return Err("coordinator recovery plan exceeds resource limits".to_string());
    }
    let digest = hex::encode(Sha256::digest(&plaintext));
    Ok((digest, cipher.seal(&plaintext)))
}

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn private_coordinator_plan_digest(
    batch: &medulla_protocol_types::mutation_batch::MutationBatch,
    event_type: &str,
) -> Result<String, String> {
    let [operation] = batch.operations.as_slice() else {
        return Err("coordinator parent has an invalid operation inventory".to_string());
    };
    let Method::ApplyMutation {
        event_type: observed,
        query,
        ..
    } = &operation.method
    else {
        return Err("coordinator parent has an invalid operation".to_string());
    };
    let digest = query
        .strip_prefix("sha256:")
        .filter(|digest| digest.len() == 64)
        .ok_or_else(|| "coordinator parent has an invalid plan digest".to_string())?;
    if observed != event_type
        || !digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    {
        return Err("coordinator parent has an invalid plan binding".to_string());
    }
    Ok(digest.to_string())
}

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn open_private_coordinator_plan<T: serde::de::DeserializeOwned>(
    backend: &medulla_persistence::redb_backend::RedbBackend,
    batch: &medulla_protocol_types::mutation_batch::MutationBatch,
    event_type: &str,
    encrypted: &[u8],
) -> Result<T, String> {
    let cipher = backend.transaction_recovery_cipher().ok_or_else(|| {
        format!(
            "coordinator recovery requires {} to be configured",
            medulla_kernel::crypto::ENCRYPTION_KEY_ENV
        )
    })?;
    open_private_coordinator_plan_with_cipher(&cipher, batch, event_type, encrypted)
}

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn open_private_coordinator_plan_with_cipher<T: serde::de::DeserializeOwned>(
    cipher: &medulla_kernel::crypto::ValueCipher,
    batch: &medulla_protocol_types::mutation_batch::MutationBatch,
    event_type: &str,
    encrypted: &[u8],
) -> Result<T, String> {
    use sha2::{Digest, Sha256};
    if !medulla_kernel::crypto::is_sealed(encrypted) {
        return Err("coordinator recovery plan is not authenticated ciphertext".to_string());
    }
    let plaintext = cipher
        .unseal(encrypted)
        .map_err(|_| "coordinator recovery plan authentication failed".to_string())?;
    if plaintext.is_empty() || plaintext.len() > MAX_PRIVATE_COORDINATOR_PLAN_BYTES {
        return Err("coordinator recovery plan exceeds resource limits".to_string());
    }
    let observed = hex::encode(Sha256::digest(&plaintext));
    if observed != private_coordinator_plan_digest(batch, event_type)? {
        return Err("coordinator recovery plan digest mismatch".to_string());
    }
    medulla_types::msgpack::decode_bounded(
        &plaintext,
        medulla_types::msgpack::MsgpackLimits::new(
            MAX_PRIVATE_COORDINATOR_PLAN_BYTES,
            4_000_000,
            medulla_types::msgpack::DEFAULT_MAX_DEPTH,
        ),
    )
    .map_err(|_| "coordinator recovery plan is invalid".to_string())
}

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
const SPARQL_RECOVERY_EVENT: &str = "sparql_http_recovery_plan_v1";
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
const SPARQL_COMPENSATION_EVENT: &str = "sparql_http_compensation_v1";

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SparqlRecoveryPlan {
    schema_version: u8,
    graphs: Vec<medulla_server_blob::sparql_http::PlannedGraphUpdate>,
    /// The planner's operation counts, sealed with the plan so a resumed saga answers
    /// the same `ApplyMutation` report as the attempt that planned it. A plan sealed
    /// before this field existed decodes with zero counts.
    #[serde(default)]
    counts: medulla_query_types::rdf_report::UpdateReport,
    /// SHA-256 of the request text the plan answers (MEDULLA-FEDERATED-QUERY-R707.5), sealed
    /// with the plan so a resumed saga reports the same digest. Empty on a plan sealed before
    /// the field existed and on a compensation marker.
    #[serde(default)]
    request_sha256: String,
    /// For whom, and with which default graph, the engine finishes the plan
    /// (MEDULLA-DURABLE-KERNEL-R034.2). A compensation marker has none: its parent has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sealed_for: Option<SealedFor>,
}

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SealedFor {
    caller: medulla_server_api::sealed_write::SealedCaller,
    default_graph: String,
}

#[cfg(all(feature = "redb", feature = "security", feature = "sparql-http"))]
fn coordinator_result_is_compensated(result: &ResultPayload) -> bool {
    matches!(result, ResultPayload::Json(value)
        if value.get("outcome").and_then(serde_json::Value::as_str) == Some("compensated"))
}

/// The refusal text of a saga that closed because a planned graph moved
/// (MEDULLA-FEDERATED-QUERY-R749.1), or `None` for any other outcome.
#[cfg(all(feature = "redb", feature = "security", feature = "sparql-http"))]
fn coordinator_result_base_stale(result: &ResultPayload) -> Option<String> {
    if let Some(refusal) = medulla_server_ops::api::admin::saga::given_up_refusal(result) {
        return Some(refusal.to_string());
    }
    let ResultPayload::Json(value) = result else {
        return None;
    };
    if value.get("outcome").and_then(serde_json::Value::as_str) != Some("base_stale") {
        return None;
    }
    value
        .get("message")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

#[cfg(all(
    feature = "sparql-http",
    feature = "redb",
    feature = "security",
    feature = "raft"
))]
async fn clear_coordinated_graph_decision(
    backend: &medulla_persistence::redb_backend::RedbBackend,
    coordinator_id: &str,
) -> Result<(), String> {
    backend.xshard_decision_clear(coordinator_id).await
}

#[cfg(all(
    feature = "sparql-http",
    feature = "redb",
    feature = "security",
    not(feature = "raft")
))]
async fn clear_coordinated_graph_decision(
    _backend: &medulla_persistence::redb_backend::RedbBackend,
    _coordinator_id: &str,
) -> Result<(), String> {
    Ok(())
}

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
/// Longest accepted idempotency key, in bytes.
const MAX_IDEMPOTENCY_KEY_BYTES: usize = 256;
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
/// The most expired generations of one key the lookup walks past.
const MAX_KEY_GENERATIONS: u32 = 1_024;

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
/// The refusal of a key that cannot name a replay (MEDULLA-CONTRACT-R072.1).
const IDEMPOTENCY_KEY_INVALID: &str = "IDEMPOTENCY_KEY_INVALID";
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
/// The refusal of a key already used by a different update text.
const IDEMPOTENCY_KEY_REUSED: &str = "IDEMPOTENCY_KEY_REUSED";

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
/// A supplied key is non-blank, at most [`MAX_IDEMPOTENCY_KEY_BYTES`] and free of control
/// characters; an absent key stays absent (no replay identity).
fn validated_idempotency_key(key: Option<&str>) -> Result<Option<&str>, String> {
    let Some(key) = key else { return Ok(None) };
    if key.trim().is_empty()
        || key.len() > MAX_IDEMPOTENCY_KEY_BYTES
        || key.chars().any(char::is_control)
    {
        return Err(format!(
            "{IDEMPOTENCY_KEY_INVALID}: the key must be non-blank text of at most \
             {MAX_IDEMPOTENCY_KEY_BYTES} bytes without control characters"
        ));
    }
    Ok(Some(key))
}

/// The retention window of an idempotency key (`sparql_update.idempotency_retention_ms`).
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn idempotency_retention_ms() -> u64 {
    medulla_server_api_knob_config::knob_config::knobs().sparql_update_idempotency_retention_ms
}

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
/// The saga id of one key generation. The id is a digest over the verified tenant, the
/// verified principal, the key and the generation, so two principals (or tenants) that
/// use the same key never share a record.
fn keyed_parent_id(tenant: &str, principal: &str, key: &str, generation: u32) -> String {
    medulla_server_api::batch_compile::opaque_idempotency_key_for_context(
        "sparql-http-key-parent",
        tenant,
        &format!("generation:{generation}"),
        Some(principal),
        key,
    )
}

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
/// Whether a recorded key still answers for its update: a prepared saga always does (it must
/// finish), a committed one only inside the retention window.
fn key_is_current(committed: bool, recorded_at_ms: u64, now_ms: u64, retention_ms: u64) -> bool {
    !committed || now_ms.saturating_sub(recorded_at_ms) <= retention_ms
}

/// The saga id that answers for `key` now: the first generation whose record is absent or
/// still current. An expired record is skipped, so the key names a new update after its
/// window, and the ledger's archive pass retires the old row.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn resolve_keyed_parent_id(
    redb: &medulla_persistence::redb_backend::RedbBackend,
    tenant: &str,
    principal: &str,
    key: &str,
    retention_ms: u64,
    now_ms: u64,
) -> Result<String, String> {
    let read = redb.admin_mutations_read()?;
    for generation in 0..MAX_KEY_GENERATIONS {
        let id = keyed_parent_id(tenant, principal, key, generation);
        let Some(record) = medulla_transaction::read_ledger(&read, &id)? else {
            return Ok(id);
        };
        let committed =
            record.status == medulla_protocol_types::mutation_batch::MutationBatchStatus::Committed;
        if key_is_current(committed, record.committed_at_ms, now_ms, retention_ms) {
            return Ok(id);
        }
    }
    Err(format!(
        "{IDEMPOTENCY_KEY_INVALID}: the key has no free generation inside its retention window"
    ))
}

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
/// A repeated key over other update text refuses before any write.
fn check_keyed_text(recorded_sha256: &str, request_sha256: &str) -> Result<(), String> {
    if !recorded_sha256.is_empty() && recorded_sha256 != request_sha256 {
        return Err(format!(
            "{IDEMPOTENCY_KEY_REUSED}: the key was already used by a different update"
        ));
    }
    Ok(())
}

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
/// Judge the first result of a key against this request: the same text answers the first
/// report marked `replayed`, other text refuses. A compensated outcome carries no digest and
/// replays unchanged.
fn judge_keyed_replay(
    result: ResultPayload,
    request_sha256: &str,
) -> Result<ResultPayload, String> {
    let ResultPayload::Json(mut value) = result else {
        return Ok(result);
    };
    let recorded = value
        .get("request_sha256")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string);
    if let Some(recorded) = recorded {
        check_keyed_text(&recorded, request_sha256)?;
        if let Some(object) = value.as_object_mut() {
            object.insert("replayed".to_string(), serde_json::Value::Bool(true));
        }
    }
    Ok(ResultPayload::Json(value))
}

/// Everything the SPARQL-HTTP update coordinator's phases share: the verified
/// caller, the durable redb backend, and the two saga ids (the parent that
/// carries the sealed plan and the compensation marker that makes a restart
/// choose one direction forever). Bundled so each phase helper stays inside the
/// parameter cap.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
struct SparqlUpdateCoordination<'a> {
    state: &'a Arc<RwLock<ServerState>>,
    req_id: u64,
    verified_context: &'a VerifiedRequestContext,
    verified_actor: &'a str,
    redb: &'a medulla_persistence::redb_backend::RedbBackend,
    parent_id: &'a str,
    compensation_id: &'a str,
    /// SHA-256 of this request's update text.
    request_sha256: &'a str,
    /// Whether the caller supplied an idempotency key (MEDULLA-CONTRACT-R072.1): a repeated
    /// key answers the first report, and the same key over other text refuses.
    keyed: bool,
}

/// A resumed saga that already carries its committed result: clear BOTH
/// retained decisions, then replay the recorded outcome verbatim — a compensated
/// outcome still answers as the compensation error, never as success.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn replay_sparql_update(
    coord: &SparqlUpdateCoordination<'_>,
    result: ResultPayload,
) -> Response {
    let result = if coord.keyed {
        match judge_keyed_replay(result, coord.request_sha256) {
            Ok(result) => result,
            Err(refusal) => return Response::err(coord.req_id, refusal),
        }
    } else {
        result
    };
    if let Err(error) = clear_coordinated_graph_decision(coord.redb, coord.parent_id).await {
        return Response::err(coord.req_id, error);
    }
    if let Err(error) = clear_coordinated_graph_decision(coord.redb, coord.compensation_id).await {
        return Response::err(coord.req_id, error);
    }
    if let Some(message) = coordinator_result_base_stale(&result) {
        Response::err(coord.req_id, message)
    } else if coordinator_result_is_compensated(&result) {
        Response::err(coord.req_id, "SPARQL update was durably compensated")
    } else {
        Response::ok(coord.req_id, result)
    }
}

/// Recover the sealed plan of a saga that was already begun by an earlier
/// attempt. `Err` is this request's final response — either the replayed
/// outcome or a recovery failure.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn resume_sparql_update_plan(
    coord: &SparqlUpdateCoordination<'_>,
    saga: medulla_server_ops::api::admin::saga::AdminSaga,
) -> Result<
    (
        medulla_server_ops::api::admin::saga::AdminSaga,
        SparqlRecoveryPlan,
    ),
    Box<Response>,
> {
    if let Some(result) = saga.replayed.clone() {
        return Err(Box::new(replay_sparql_update(coord, result).await));
    }
    let read = match coord.redb.admin_mutations_read() {
        Ok(read) => read,
        Err(error) => return Err(Box::new(Response::err(coord.req_id, error))),
    };
    let encrypted = match medulla_transaction::read_private_payload(&read, coord.parent_id) {
        Ok(Some(value)) => value,
        Ok(None) => {
            return Err(Box::new(Response::err(
                coord.req_id,
                "SPARQL recovery plan is missing",
            )))
        }
        Err(error) => return Err(Box::new(Response::err(coord.req_id, error))),
    };
    let plan: SparqlRecoveryPlan = match open_private_coordinator_plan(
        coord.redb,
        &saga.batch,
        SPARQL_RECOVERY_EVENT,
        &encrypted,
    ) {
        Ok(value) => value,
        Err(error) => return Err(Box::new(Response::err(coord.req_id, error))),
    };
    if coord.keyed {
        // An earlier attempt crashed after it prepared: the same update completes it once,
        // any other text under the key refuses before anything is written.
        check_keyed_text(&plan.request_sha256, coord.request_sha256)
            .map_err(|refusal| Box::new(Response::err(coord.req_id, refusal)))?;
    }
    Ok((saga, plan))
}

/// The complete graph set this update may address. An update whose graph is a
/// variable can reach every resident graph, so the registry is folded in and the
/// set deduplicated.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn resolve_sparql_update_graphs(
    coord: &SparqlUpdateCoordination<'_>,
    query: &str,
    default_graph: &str,
) -> Result<Vec<String>, Box<Response>> {
    let refused = |refusal: &str| {
        let refusal = format!("SPARQL_UPDATE_FORBIDDEN: {refusal}");
        Box::new(Response::err(coord.req_id, refusal))
    };
    let mut graphs = match medulla_server_blob::sparql_http::update_graphs(query, default_graph) {
        Ok(graphs) => graphs,
        Err(error) => return Err(Box::new(Response::err(coord.req_id, error))),
    };
    let current = timed_read(coord.state).await;
    // MEDULLA-IDENTITY-R779.3: the right comes before a graph is opened.
    if let Some(refusal) = medulla_server_auth::access::write_targets_refusal(
        &current,
        coord.verified_context,
        &graphs,
    ) {
        return Err(refused(&refusal));
    }
    if medulla_server_blob::sparql_http::update_uses_variable_graph(query) {
        let every: Vec<String> = current
            .registry
            .list()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        // The refusal names no graph: the caller has not named it either.
        if medulla_server_auth::access::write_targets_refusal(
            &current,
            coord.verified_context,
            &every,
        )
        .is_some()
        {
            return Err(refused(
                "ACCESS_DENIED: a graph variable needs the write right to every graph",
            ));
        }
        graphs.extend(every);
        graphs.sort();
        graphs.dedup();
    }
    Ok(graphs)
}

/// Write access is checked against every graph that ALREADY exists, under one
/// read lock; the names that do not yet exist are returned so the caller can
/// gate creation separately.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn check_sparql_update_graph_access(
    coord: &SparqlUpdateCoordination<'_>,
    graphs: &[String],
) -> Result<Vec<String>, Box<Response>> {
    let current = timed_read(coord.state).await;
    for graph in graphs {
        let entry = current
            .registry
            .loaded(graph)
            .map_err(|refusal| Box::new(Response::err(coord.req_id, refusal)))?;
        let Some(entry) = entry else {
            continue;
        };
        if let Err(error) = check_graph_access(
            &current.isolation,
            Some(coord.verified_actor),
            graph,
            entry.graph_type,
            entry.owner.as_deref(),
            entry.importing.as_deref(),
            AccessLevel::Write,
        ) {
            return Err(Box::new(Response::err(coord.req_id, forbidden(error))));
        }
    }
    Ok(graphs
        .iter()
        .filter(|graph| !current.registry.exists(graph))
        .cloned()
        .collect::<Vec<_>>())
}

/// Bring every existing graph's serving projection up to its durable version, so the version a
/// plan records is the one the commit compares (MEDULLA-FEDERATED-QUERY-R749.1). A durable
/// commit the projection did not account would otherwise make a plan look stale on its own.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn sync_projection_to_authority(
    coord: &SparqlUpdateCoordination<'_>,
    graphs: &[String],
) -> Result<(), Box<Response>> {
    let (persistence, cores) = {
        let current = timed_read(coord.state).await;
        let cores = graphs
            .iter()
            .filter_map(|graph| {
                current
                    .registry
                    .get(graph)
                    .map(|entry| (graph.clone(), entry.core.clone()))
            })
            .collect::<Vec<_>>();
        (current.persistence.clone(), cores)
    };
    let Some(persistence) = persistence else {
        return Ok(());
    };
    for (graph, core) in cores {
        medulla_server_api::batch_compile::read_authoritative_graph_version(
            &persistence,
            &medulla_kernel::persist::sanitize(&graph),
            &core,
        )
        .await
        .map_err(|error| Box::new(Response::err(coord.req_id, error)))?;
    }
    Ok(())
}

/// Seal a plan as authenticated ciphertext and open the named saga that binds
/// only its digest. Shared by the parent plan and the compensation marker.
/// `attempt_nonce` is the saga's own attempt identity: the parent plan binds
/// the caller's nonce, while the compensation marker mints its own — the
/// parent's PREPARE already consumed the caller's nonce, so a marker that
/// reused it would be refused as nonce replay and a forward failure could
/// never be compensated.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn begin_sealed_sparql_saga(
    coord: &SparqlUpdateCoordination<'_>,
    plan: &SparqlRecoveryPlan,
    batch_id: &str,
    event_type: &str,
    attempt_nonce: Option<medulla_types_contract::contract::Nonce>,
) -> Result<medulla_server_ops::api::admin::saga::AdminSaga, Box<Response>> {
    let (digest, encrypted) = match seal_private_coordinator_plan(coord.redb, plan) {
        Ok(value) => value,
        Err(error) => return Err(Box::new(Response::err(coord.req_id, error))),
    };
    medulla_server_ops::api::admin::saga::begin_named_admin_saga_with_private_payload_and_nonce(
        coord.redb,
        coord.req_id,
        Some(coord.verified_actor),
        attempt_nonce,
        medulla_server_ops::api::admin::saga::AdminSagaPayload {
            domain: medulla_mutation_types::mutation_scope::DurabilityDomain::MultiGraph,
            batch_id,
            event_type,
            payload_digest: &digest,
            encrypted_payload: &encrypted,
        },
    )
    .map_err(|error| Box::new(Response::err(coord.req_id, error)))
}

/// Refuse a graph the update would make when its caller could not write it afterwards, with the
/// answer of a graph that exists (MEDULLA-FEDERATED-QUERY-R749.4).
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn admit_planned_graph(
    coord: &SparqlUpdateCoordination<'_>,
    current: &medulla_server_api::state::ServerState,
    update: &medulla_server_blob::sparql_http::PlannedGraphUpdate,
) -> Result<(), String> {
    medulla_server_auth::access::admit_graph_made_by_name(
        current,
        coord.verified_context,
        &update.graph,
        update.graph_type,
    )
    .map_err(forbidden)
}

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn forbidden(denied: String) -> String {
    format!("SPARQL_UPDATE_FORBIDDEN: {denied}")
}

/// Refuse a plan that writes a governance record (MEDULLA-IDENTITY-R760.8), moves the state of
/// a record past its machine (MEDULLA-IDENTITY-R760.24) or makes a graph under a kept name before the saga
/// begins: nothing is written, so there is nothing to compensate and the refusal keeps its code.
/// The commit judges the rows again.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn refuse_planned_records(
    coord: &SparqlUpdateCoordination<'_>,
    planned: &[medulla_server_blob::sparql_http::PlannedGraphUpdate],
    system: bool,
) -> Result<(), String> {
    let current = timed_read(coord.state).await;
    let absent = medulla_graph_core::graph::GraphCore::new();
    for update in planned {
        let entry = current.registry.loaded(&update.graph)?;
        if entry.is_none() {
            // MEDULLA-IDENTITY-R765.13: the creation refuses the name too, but only after the
            // graphs before it are there.
            medulla_server_auth::access::admit_new_graph(
                &current,
                coord.verified_context,
                &update.graph,
                update.graph_type,
            )?;
            admit_planned_graph(coord, &current, update)?;
        }
        let stored = entry.as_ref().map_or(&absent, |entry| entry.core.as_ref());
        let after = medulla_graph_core::graph::GraphCore::new();
        after.from_msgpack(&update.after_msgpack)?;
        let base = stored.snapshot();
        let delta = medulla_kernel::graph_delta::GraphRowDelta::between(&base, &after.snapshot())?;
        medulla_row_guards::governance_guard::refuse_governance_delta(
            &base,
            delta.operations(),
            system,
        )?;
        medulla_server_mutation::mutation::refuse_moved_states(stored, stored, delta.operations())?;
    }
    Ok(())
}

/// First attempt: resolve the graph set, gate access, plan the before/after
/// images, and seal them into a fresh parent saga.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn build_sparql_update_plan(
    coord: &SparqlUpdateCoordination<'_>,
    query: &str,
    default_graph: &str,
) -> Result<
    (
        medulla_server_ops::api::admin::saga::AdminSaga,
        SparqlRecoveryPlan,
    ),
    Box<Response>,
> {
    let graphs = resolve_sparql_update_graphs(coord, query, default_graph).await?;
    let _open = medulla_server_api::api::reentry::open_graphs(coord.state, graphs.clone())
        .await
        .map_err(|refusal| Box::new(Response::err(coord.req_id, refusal)))?;
    let missing = check_sparql_update_graph_access(coord, &graphs).await?;
    // A `LOAD` is refused with its own code before anything is planned, and before any name is
    // looked up (MEDULLA-FEDERATED-QUERY-R707.7).
    medulla_server_blob::sparql_http::check_load_sources(query)
        .map_err(|error| Box::new(Response::err(coord.req_id, error)))?;
    if !missing.is_empty() && !coord.verified_context.allows_method("graph:admin", true) {
        return Err(Box::new(Response::err(
            coord.req_id,
            "ACCESS_DENIED: SPARQL graph creation requires graph:admin",
        )));
    }
    sync_projection_to_authority(coord, &graphs).await?;
    let writer = {
        let current = timed_read(coord.state).await;
        medulla_server_api_knob_config::caller_rows::StatementWriter {
            authority: medulla_server_api_knob_config::carrier::GraphReadAuthority::from_verified(
                coord.verified_context,
                &current.isolation,
            )
            .map_err(|error| Box::new(Response::err(coord.req_id, error)))?,
            system: medulla_server_mutation::mutation::writer_is_system(
                &current.isolation,
                Some(coord.verified_actor),
            ),
        }
    };
    let (planned, counts) = match medulla_server_blob::sparql_http::plan_update(
        coord.state,
        &writer,
        query,
        default_graph,
        &graphs,
    )
    .await
    {
        Ok(planned) => planned,
        Err(error) => return Err(Box::new(Response::err(coord.req_id, error))),
    };
    refuse_planned_records(coord, &planned, writer.system)
        .await
        .map_err(|refusal| Box::new(Response::err(coord.req_id, refusal)))?;
    let caller = medulla_server_api_knob_config::carrier::CarrierAuthority::from_verified(
        coord.verified_context,
    )
    .map(|authority| medulla_server_api::sealed_write::SealedCaller::of(&authority))
    .map_err(|error| Box::new(Response::err(coord.req_id, error)))?;
    let plan = SparqlRecoveryPlan {
        schema_version: 1,
        graphs: planned,
        counts,
        request_sha256: sparql_request_sha256(query),
        sealed_for: Some(SealedFor {
            caller,
            default_graph: default_graph.to_string(),
        }),
    };
    let saga = begin_sealed_sparql_saga(
        coord,
        &plan,
        coord.parent_id,
        SPARQL_RECOVERY_EVENT,
        coord.verified_context.attempt_nonce(),
    )?;
    if coord.keyed {
        if let Some(result) = saga.replayed.clone() {
            // A concurrent request with the same key committed between the lookup and the begin.
            return Err(Box::new(replay_sparql_update(coord, result).await));
        }
    }
    Ok((saga, plan))
}

/// Resolve this request's parent saga and its sealed plan: resume the one an
/// earlier attempt began, or build a new one.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn stage_sparql_update(
    coord: &SparqlUpdateCoordination<'_>,
    query: &str,
    default_graph: &str,
) -> Result<
    (
        medulla_server_ops::api::admin::saga::AdminSaga,
        SparqlRecoveryPlan,
    ),
    Box<Response>,
> {
    let resumed = match medulla_server_ops::api::admin::saga::resume_named_admin_saga(
        coord.redb,
        coord.parent_id,
        Some(coord.verified_actor),
    ) {
        Ok(value) => value,
        Err(error) => return Err(Box::new(Response::err(coord.req_id, error))),
    };
    let (saga, plan) = match resumed {
        Some(saga) => resume_sparql_update_plan(coord, saga).await?,
        None => build_sparql_update_plan(coord, query, default_graph).await?,
    };
    if plan.schema_version != 1 {
        return Err(Box::new(Response::err(
            coord.req_id,
            "unsupported SPARQL recovery plan",
        )));
    }
    Ok((saga, plan))
}

/// Create every graph the plan introduces that is not already resident, through
/// the ordinary dispatch path so lifecycle stays durable and authorized.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn create_missing_sparql_graphs(
    coord: &SparqlUpdateCoordination<'_>,
    plan: &SparqlRecoveryPlan,
) -> Result<Vec<String>, Box<Response>> {
    let mut created = Vec::new();
    {
        // A plan that a crash left behind is resumed on the rights of now.
        let current = timed_read(coord.state).await;
        for update in plan.graphs.iter().filter(|update| !update.existed_before) {
            if !current.registry.exists(&update.graph) {
                admit_planned_graph(coord, &current, update)
                    .map_err(|refusal| Box::new(Response::err(coord.req_id, refusal)))?;
            }
        }
    }
    for update in plan.graphs.iter().filter(|update| !update.existed_before) {
        if timed_read(coord.state).await.registry.exists(&update.graph) {
            continue;
        }
        let request = Request {
            id: coord.req_id,
            graph: "__commons__".to_string(),
            auth_token: String::new(),
            agent_id: Some(coord.verified_actor.to_string()),
            method: Method::CreateGraph {
                graph_name: update.graph.clone(),
                graph_type: update.graph_type,
            },
            trace_id: None,
        };
        // The creation is an engine-internal durable step, separate from this request's
        // coordinated child commit: it derives its own attempt identity, so the lifecycle
        // commit never consumes the caller's nonce. Re-entering with the caller's full
        // verified context made the lifecycle commit spend that nonce, and the coordinated
        // child commit for the same graph was then refused as nonce replay.
        let response = Box::pin(medulla_server_api::api::reentry::dispatch_verified_request(
            coord.state,
            request,
            coord
                .verified_context
                .with_derived_attempt("sparql-update-create-graph"),
        ))
        .await;
        if let Some(refusal) = response.refusal_text() {
            return Err(Box::new(Response::err(coord.req_id, refusal)));
        }
        created.push(update.graph.clone());
    }
    Ok(created)
}

/// The verified tenant scope that owns the child commits of one coordinated update: an
/// absolute-IRI graph name is not a tenant identifier (MEDULLA-FEDERATED-QUERY-R750).
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn sparql_tenant_scope(coord: &SparqlUpdateCoordination<'_>) -> Result<String, Box<Response>> {
    medulla_server_api_knob_config::carrier::CarrierAuthority::from_verified(coord.verified_context)
        .map(|carrier| carrier.tenant_scope().to_string())
        .map_err(|error| Box::new(Response::err(coord.req_id, error)))
}

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn sparql_forward_methods(
    plan: &SparqlRecoveryPlan,
) -> Vec<medulla_h_txn::txn::CoordinatedGraphWrite> {
    plan.graphs
        .iter()
        .map(|update| medulla_h_txn::txn::CoordinatedGraphWrite {
            graph_name: update.graph.clone(),
            graph_type: update.graph_type,
            methods: vec![Method::FromMsgpack {
                msgpack: update.after_msgpack.clone(),
            }],
            // The sealed base version travels with the plan, so a resumed saga checks the
            // version the first attempt planned on (MEDULLA-FEDERATED-QUERY-R749.1).
            expected_version: Some(update.base_version),
        })
        .collect()
}

#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn sparql_rollback_methods(
    plan: &SparqlRecoveryPlan,
    expected_version: Option<u64>,
) -> Vec<medulla_h_txn::txn::CoordinatedGraphWrite> {
    plan.graphs
        .iter()
        .filter(|update| update.existed_before)
        .map(|update| medulla_h_txn::txn::CoordinatedGraphWrite {
            graph_name: update.graph.clone(),
            graph_type: update.graph_type,
            methods: vec![Method::FromMsgpack {
                msgpack: update.before_msgpack.clone(),
            }],
            expected_version,
        })
        .collect::<Vec<_>>()
}

/// SHA-256 of the update request text, 64 lowercase hex characters (MEDULLA-FEDERATED-QUERY-R707.5).
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn sparql_request_sha256(query: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(query.as_bytes()))
}

/// Close the parent saga on the roll-forward path and clear its retained
/// decision.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn finish_sparql_commit(
    coord: &SparqlUpdateCoordination<'_>,
    saga: medulla_server_ops::api::admin::saga::AdminSaga,
    plan: &SparqlRecoveryPlan,
) -> Response {
    let committed = match finish_sparql_parent_saga(coord.redb, saga, plan) {
        Ok(committed) => committed,
        Err(error) => return Response::err(coord.req_id, error),
    };
    match clear_coordinated_graph_decision(coord.redb, coord.parent_id).await {
        Ok(_) => Response::ok(coord.req_id, committed),
        Err(error) => Response::err(coord.req_id, error),
    }
}

/// Close the parent saga over the committed update's declared `ApplyMutation` report.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn finish_sparql_parent_saga(
    redb: &medulla_persistence::redb_backend::RedbBackend,
    saga: medulla_server_ops::api::admin::saga::AdminSaga,
    plan: &SparqlRecoveryPlan,
) -> Result<ResultPayload, String> {
    let report =
        medulla_protocol_types_result_contract::result_contract::transactions::SparqlUpdateReport {
            operations: plan.counts.operations as u64,
            inserted: plan.counts.inserted as u64,
            deleted: plan.counts.deleted as u64,
            updated_graphs: plan.graphs.len() as u64,
            created_graphs: plan
                .graphs
                .iter()
                .filter(|graph| !graph.existed_before)
                .count() as u64,
            request_sha256: plan.request_sha256.clone(),
            batch_id: saga.batch.batch_id.clone(),
            replayed: false,
        };
    let result = ResultPayload::of::<
        medulla_protocol_types_result_contract::result_contract::graph::ApplyMutation,
    >(report)?;
    medulla_server_ops::api::admin::saga::finish_admin_saga(
        redb,
        saga.batch,
        saga.created_at_ms,
        result,
    )
}

/// What the roll-forward attempt decided.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
enum SparqlForwardOutcome {
    /// This request is finished; the response is final.
    Settled(Box<Response>),
    /// The forward commit did not take. Compensate, carrying the parent saga
    /// and the durable compensation marker that pins the direction.
    Compensate(
        Box<(
            medulla_server_ops::api::admin::saga::AdminSaga,
            medulla_server_ops::api::admin::saga::AdminSaga,
        )>,
    ),
}

/// The plan with each graph THIS request created based on the version its own creation left it
/// at (MEDULLA-FEDERATED-QUERY-R749.1). The plan sealed `0` for a graph that did not exist,
/// but creating a graph is itself a durable commit that advances its scope, so a forward
/// commit checking `0` refused its own creation as `SPARQL_UPDATE_BASE_STALE`. A graph a
/// concurrent request created first keeps base `0`: two updates that both planned on its
/// absence still conflict, and exactly one commits.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn rebase_created_graphs(
    coord: &SparqlUpdateCoordination<'_>,
    plan: &SparqlRecoveryPlan,
    created: &[String],
) -> Result<SparqlRecoveryPlan, Box<Response>> {
    if created.is_empty() {
        return Ok(plan.clone());
    }
    sync_projection_to_authority(coord, created).await?;
    let current = timed_read(coord.state).await;
    let mut rebased = plan.clone();
    for update in rebased
        .graphs
        .iter_mut()
        .filter(|update| created.contains(&update.graph))
    {
        if let Some(entry) = current.registry.get(&update.graph) {
            update.base_version = entry.core.version();
        }
    }
    Ok(rebased)
}

/// The graphs that an earlier attempt of this same update has moved, so their version is no
/// longer the planned one: a graph with the receipt of this update, whose commit is replayed, and
/// an empty graph that the caller itself created and the plan was to create. In a graph of
/// somebody else, and in one that somebody has written, the planned version stands.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn moved_by_this_update(
    coord: &SparqlUpdateCoordination<'_>,
    plan: &SparqlRecoveryPlan,
    created: &[String],
) -> Result<Vec<String>, Box<Response>> {
    let mut moved = Vec::new();
    for update in &plan.graphs {
        if created.contains(&update.graph) {
            continue;
        }
        let written = written_version(coord, coord.parent_id, &update.graph).await?;
        if written.is_some() || !update.existed_before && left_empty(coord, &update.graph).await? {
            moved.push(update.graph.clone());
        }
    }
    Ok(moved)
}

/// Whether the caller of this update created `graph` and nobody has written a row to it.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn left_empty(
    coord: &SparqlUpdateCoordination<'_>,
    graph: &str,
) -> Result<bool, Box<Response>> {
    use medulla_server_api_knob_config::{carrier, mutation_batch::identity_metadata};
    let refused = |error: String| Box::new(Response::err(coord.req_id, error));
    let empty = {
        let current = timed_read(coord.state).await;
        current
            .registry
            .get(graph)
            .is_some_and(|entry| entry.core.node_count() == 0 && entry.core.edge_count() == 0)
    };
    if !empty {
        return Ok(false);
    }
    let caller =
        carrier::CarrierAuthority::from_verified(coord.verified_context).map_err(refused)?;
    let created_by = coord
        .redb
        .graph_creator(&medulla_kernel::persist::sanitize(graph))
        .await
        .map_err(refused)?;
    // A plan that the engine finishes names its caller by the id of the ledgers only.
    Ok(created_by.is_some_and(|creator| {
        creator == caller.actor_scope()
            || identity_metadata::principal_persistence_id(&creator) == caller.actor_scope()
    }))
}

/// Roll forward: create the plan's new graphs, commit every after-image, and on
/// success close the parent saga. Anything else opens the compensation marker.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn try_sparql_forward_commit(
    coord: &SparqlUpdateCoordination<'_>,
    plan: &SparqlRecoveryPlan,
    saga: medulla_server_ops::api::admin::saga::AdminSaga,
) -> SparqlForwardOutcome {
    let mut created = match create_missing_sparql_graphs(coord, plan).await {
        Ok(created) => created,
        Err(response) => return SparqlForwardOutcome::Settled(response),
    };
    let named = plan.graphs.iter().map(|update| update.graph.clone());
    let _open = match medulla_server_api::api::reentry::open_graphs(coord.state, named.collect())
        .await
    {
        Ok(open) => open,
        Err(refusal) => {
            return SparqlForwardOutcome::Settled(Box::new(Response::err(coord.req_id, refusal)))
        }
    };
    match moved_by_this_update(coord, plan, &created).await {
        Ok(moved) => created.extend(moved),
        Err(response) => return SparqlForwardOutcome::Settled(response),
    }
    let forward_plan = match rebase_created_graphs(coord, plan, &created).await {
        Ok(rebased) => rebased,
        Err(response) => return SparqlForwardOutcome::Settled(response),
    };
    let tenant_scope = match sparql_tenant_scope(coord) {
        Ok(scope) => scope,
        Err(response) => return SparqlForwardOutcome::Settled(response),
    };
    let forward = medulla_h_txn::txn::commit_coordinated_graph_methods_with_nonce(
        coord.state,
        coord.req_id,
        Some(coord.verified_actor),
        coord.parent_id,
        sparql_forward_methods(&forward_plan),
        tenant_scope.as_str(),
        coord.verified_context.attempt_nonce(),
    )
    .await;
    if forward.error.is_none() && !matches!(forward.result, Some(ResultPayload::Bool(false))) {
        return SparqlForwardOutcome::Settled(Box::new(
            finish_sparql_commit(coord, saga, plan).await,
        ));
    }
    // The wire carries the code in `error` and the graph and versions in `error_detail`; the
    // refusal text joins them.
    if let Some(message) = forward
        .refusal_text()
        .filter(|text| text.starts_with("SPARQL_UPDATE_BASE_STALE"))
    {
        return SparqlForwardOutcome::Settled(Box::new(
            settle_base_stale_update(coord, plan, saga, &message).await,
        ));
    }
    tracing::warn!(
        refusal = forward.refusal_text(),
        "a SPARQL update is taken back: its commit was refused"
    );
    let marker_plan = SparqlRecoveryPlan {
        schema_version: 1,
        graphs: Vec::new(),
        counts: medulla_query_types::rdf_report::UpdateReport::default(),
        request_sha256: String::new(),
        sealed_for: None,
    };
    match begin_sealed_sparql_saga(
        coord,
        &marker_plan,
        coord.compensation_id,
        SPARQL_COMPENSATION_EVENT,
        Some(medulla_types_contract::contract::Nonce::minted()),
    ) {
        Ok(marker) => SparqlForwardOutcome::Compensate(Box::new((saga, marker))),
        Err(response) => SparqlForwardOutcome::Settled(response),
    }
}

/// A planned graph moved before the commit reached it (MEDULLA-FEDERATED-QUERY-R749.1). What this
/// update has written is taken back. The parent saga closes with the refusal so a restart can never
/// roll the stale plan forward; a retry plans again on the new state.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn settle_base_stale_update(
    coord: &SparqlUpdateCoordination<'_>,
    plan: &SparqlRecoveryPlan,
    saga: medulla_server_ops::api::admin::saga::AdminSaga,
    message: &str,
) -> Response {
    // The refusal text names the graph and the versions on both sides.
    tracing::warn!(
        refusal = message,
        "guarded SPARQL update refused: its graph moved"
    );
    let never_touched = |core: &medulla_graph_core::graph::GraphCore| core.version() == 0;
    let kept = match take_back_written_graphs(coord, plan, never_touched).await {
        Ok(kept) => kept,
        Err(response) => return *response,
    };
    let refusal = match kept.is_empty() {
        true => message.to_string(),
        false => kept_graphs_refusal(&kept),
    };
    let result = ResultPayload::Json(serde_json::json!({
        "outcome": "base_stale",
        "message": refusal,
    }));
    if let Err(error) = medulla_server_ops::api::admin::saga::finish_admin_saga(
        coord.redb,
        saga.batch,
        saga.created_at_ms,
        result,
    ) {
        return Response::err(coord.req_id, error);
    }
    if let Err(error) = clear_coordinated_graph_decision(coord.redb, coord.parent_id).await {
        return Response::err(coord.req_id, error);
    }
    Response::err(coord.req_id, refusal)
}

/// The refusal of an update that could not be taken back in the graphs `kept`.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
fn kept_graphs_refusal(kept: &[String]) -> String {
    let named: Vec<String> = kept.iter().map(|graph| format!("'{graph}'")).collect();
    format!(
        "TRANSACTION_PARTIALLY_COMMITTED: the SPARQL update was refused after it had written: {}; \
         another writer has changed these graphs since, so they were not restored and hold both \
         changes; every other graph is as it was before the update",
        named.join(", ")
    )
}

/// The version at which the coordination `coordinator_id` has written `graph`.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn written_version(
    coord: &SparqlUpdateCoordination<'_>,
    coordinator_id: &str,
    graph: &str,
) -> Result<Option<u64>, Box<Response>> {
    medulla_server_api::api::persistence::PersistenceBackend::read_mutation_batch(
        coord.redb,
        &medulla_kernel::persist::sanitize(graph),
        &medulla_h_txn::txn::child_batch_id(coordinator_id, graph),
    )
    .await
    .map(|record| record.and_then(|record| record.committed_version.graph_target()))
    .map_err(|error| Box::new(Response::err(coord.req_id, error)))
}

/// Take back what this update has written and answer the graphs that keep it.
///
/// Only a graph with a receipt of this update is restored, and only while it is at the version of
/// that receipt: a later content belongs to its last writer. A graph the update created and has not
/// written is dropped when `unused` says so.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn take_back_written_graphs(
    coord: &SparqlUpdateCoordination<'_>,
    plan: &SparqlRecoveryPlan,
    unused: impl Fn(&medulla_graph_core::graph::GraphCore) -> bool + Send,
) -> Result<Vec<String>, Box<Response>> {
    let names: Vec<String> = plan
        .graphs
        .iter()
        .map(|update| update.graph.clone())
        .collect();
    let _open = medulla_server_api::api::reentry::open_graphs(coord.state, names.clone())
        .await
        .map_err(|refusal| Box::new(Response::err(coord.req_id, refusal)))?;
    sync_projection_to_authority(coord, &names).await?;
    let mut kept = Vec::new();
    for update in &plan.graphs {
        let written = written_version(coord, coord.parent_id, &update.graph).await?;
        let core = timed_read(coord.state)
            .await
            .registry
            .get(&update.graph)
            .map(|entry| entry.core.clone());
        let Some(core) = core else { continue };
        let single = SparqlRecoveryPlan {
            schema_version: 1,
            graphs: vec![update.clone()],
            counts: medulla_query_types::rdf_report::UpdateReport::default(),
            request_sha256: String::new(),
            sealed_for: None,
        };
        let Some(version) = written else {
            // The version is read first: a write after it keeps the graph.
            let version = core.version();
            if !update.existed_before && unused(&core) {
                delete_created_sparql_graphs(coord, &single, Some(version)).await?;
            }
            continue;
        };
        // An earlier attempt has restored it.
        if written_version(coord, coord.compensation_id, &update.graph)
            .await?
            .is_some()
        {
            continue;
        }
        if core.version() != version {
            kept.push(update.graph.clone());
        } else if !update.existed_before {
            if !delete_created_sparql_graphs(coord, &single, Some(version)).await? {
                kept.push(update.graph.clone());
            }
        } else if !apply_sparql_rollback(coord, &single, Some(version)).await? {
            kept.push(update.graph.clone());
        }
    }
    Ok(kept)
}

/// Whether a cross-shard decision of this update is retained. Its participants hold no receipt of
/// their own, so the whole plan is compensated.
#[cfg(all(
    feature = "sparql-http",
    feature = "redb",
    feature = "security",
    feature = "raft"
))]
fn cross_shard_decision_retained(coord: &SparqlUpdateCoordination<'_>) -> Result<bool, String> {
    Ok(coord.redb.xshard_decision_retain_get(coord.parent_id)?
        || coord
            .redb
            .xshard_decision_retain_get(coord.compensation_id)?)
}

#[cfg(all(
    feature = "sparql-http",
    feature = "redb",
    feature = "security",
    not(feature = "raft")
))]
fn cross_shard_decision_retained(_coord: &SparqlUpdateCoordination<'_>) -> Result<bool, String> {
    Ok(false)
}

/// Compensate the update after a forward commit that failed; the graphs that keep its part.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn compensate_sparql_update(
    coord: &SparqlUpdateCoordination<'_>,
    plan: &SparqlRecoveryPlan,
) -> Result<Vec<String>, Box<Response>> {
    let decided = cross_shard_decision_retained(coord)
        .map_err(|error| Box::new(Response::err(coord.req_id, error)))?;
    if !decided {
        return take_back_written_graphs(coord, plan, |core| {
            core.node_count() == 0 && core.edge_count() == 0
        })
        .await;
    }
    apply_sparql_rollback(coord, plan, None).await?;
    delete_created_sparql_graphs(coord, plan, None).await?;
    Ok(Vec::new())
}

/// Restore the before-image of every graph of `plan` that already existed. With `expected`, a graph
/// at another version is left as it is and the answer is `false`.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn apply_sparql_rollback(
    coord: &SparqlUpdateCoordination<'_>,
    plan: &SparqlRecoveryPlan,
    expected: Option<u64>,
) -> Result<bool, Box<Response>> {
    let rollback_methods = sparql_rollback_methods(plan, expected);
    if rollback_methods.is_empty() {
        return Ok(true);
    }
    let tenant_scope = sparql_tenant_scope(coord)?;
    // The forward commit has consumed the caller's nonce on the graphs it wrote.
    let attempt = coord
        .verified_context
        .with_derived_attempt("sparql-update-restore");
    let rollback = medulla_h_txn::txn::commit_coordinated_graph_methods_with_nonce(
        coord.state,
        coord.req_id,
        Some(coord.verified_actor),
        coord.compensation_id,
        rollback_methods,
        tenant_scope.as_str(),
        attempt.attempt_nonce(),
    )
    .await;
    if let Some(refusal) = rollback.refusal_text() {
        if expected.is_some() && refusal.starts_with("SPARQL_UPDATE_BASE_STALE") {
            return Ok(false);
        }
        return Err(Box::new(Response::err(
            coord.req_id,
            format!("SPARQL compensation pending: {refusal}"),
        )));
    }
    if matches!(rollback.result, Some(ResultPayload::Bool(false))) {
        return Err(Box::new(Response::err(
            coord.req_id,
            "SPARQL compensation decision aborted",
        )));
    }
    Ok(true)
}

/// Drop every graph the plan created, in REVERSE plan order. With `expected`, a graph that somebody
/// has written since it stood at that version is kept and the answer is `false`; the deletion
/// compares under the lock of the graph.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn delete_created_sparql_graphs(
    coord: &SparqlUpdateCoordination<'_>,
    plan: &SparqlRecoveryPlan,
    expected: Option<u64>,
) -> Result<bool, Box<Response>> {
    let mut removed = true;
    for update in plan
        .graphs
        .iter()
        .rev()
        .filter(|update| !update.existed_before)
    {
        if !timed_read(coord.state).await.registry.exists(&update.graph) {
            continue;
        }
        let request = Request {
            id: coord.req_id,
            graph: "__commons__".to_string(),
            auth_token: String::new(),
            agent_id: Some(coord.verified_actor.to_string()),
            method: Method::DeleteGraph {
                graph_name: update.graph.clone(),
            },
            trace_id: None,
        };
        let deletion = Box::pin(medulla_server_api::api::reentry::dispatch_verified_request(
            coord.state,
            request,
            VerifiedRequestContext::clone(coord.verified_context),
        ));
        let response = match expected {
            Some(version) => {
                medulla_kernel::kernel::dispatch_support::deleting_at_version(version, deletion)
                    .await
            }
            None => deletion.await,
        };
        if expected.is_some() && response.error.as_deref() == Some("WRITE_CONFLICT") {
            removed = false;
            continue;
        }
        if let Some(error) = response.error {
            return Err(Box::new(Response::err(
                coord.req_id,
                format!("SPARQL compensation pending: {error}"),
            )));
        }
    }
    Ok(removed)
}

/// Close the compensation marker, then the parent saga, then clear both
/// retained decisions. The request answers as a durable compensation.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn finish_sparql_compensation(
    coord: &SparqlUpdateCoordination<'_>,
    saga: medulla_server_ops::api::admin::saga::AdminSaga,
    compensation_saga: Option<medulla_server_ops::api::admin::saga::AdminSaga>,
    kept: &[String],
) -> Response {
    if let Some(marker) = compensation_saga {
        if let Err(error) = medulla_server_ops::api::admin::saga::finish_admin_saga(
            coord.redb,
            marker.batch,
            marker.created_at_ms,
            ResultPayload::Bool(true),
        ) {
            return Response::err(coord.req_id, error);
        }
    }
    let (result, refusal) = match kept.is_empty() {
        true => (
            serde_json::json!({
                "outcome": "compensated",
                "updated_graphs": 0,
                "created_graphs": 0,
            }),
            "SPARQL update was durably compensated".to_string(),
        ),
        false => {
            let refusal = kept_graphs_refusal(kept);
            (
                serde_json::json!({ "outcome": "base_stale", "message": refusal }),
                refusal,
            )
        }
    };
    let result = ResultPayload::Json(result);
    if let Err(error) = medulla_server_ops::api::admin::saga::finish_admin_saga(
        coord.redb,
        saga.batch,
        saga.created_at_ms,
        result,
    ) {
        return Response::err(coord.req_id, error);
    }
    if let Err(error) = clear_coordinated_graph_decision(coord.redb, coord.parent_id).await {
        return Response::err(coord.req_id, error);
    }
    if let Err(error) = clear_coordinated_graph_decision(coord.redb, coord.compensation_id).await {
        return Response::err(coord.req_id, error);
    }
    Response::err(coord.req_id, refusal)
}

/// Drive the staged saga: roll forward once, and otherwise compensate. A
/// compensation marker that ALREADY exists pins the direction — the forward
/// attempt is skipped entirely, so a restart can never alternate.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn run_coordinated_sparql_http_update(
    coord: &SparqlUpdateCoordination<'_>,
    query: &str,
    default_graph: &str,
) -> Response {
    // One worker at a time: a request, its repeat, or the engine that finishes it.
    let _worker = lock_update(coord.parent_id).await;
    let (saga, plan) = match stage_sparql_update(coord, query, default_graph).await {
        Ok(value) => value,
        Err(response) => return *response,
    };
    drive_sparql_update(coord, saga, plan).await
}

/// The lane of one update, by its receipt. The graphs of the update are locked inside it.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn lock_update(parent_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
    static LOCKS: std::sync::OnceLock<Vec<Arc<tokio::sync::Mutex<()>>>> =
        std::sync::OnceLock::new();
    medulla_server_api_knob_config::routed_write_coalescer::striped_lock(&LOCKS, parent_id).await
}

/// Drive the staged update to its end.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
async fn drive_sparql_update(
    coord: &SparqlUpdateCoordination<'_>,
    saga: medulla_server_ops::api::admin::saga::AdminSaga,
    plan: SparqlRecoveryPlan,
) -> Response {
    let existing_marker = match medulla_server_ops::api::admin::saga::resume_named_admin_saga(
        coord.redb,
        coord.compensation_id,
        Some(coord.verified_actor),
    ) {
        Ok(value) => value,
        Err(error) => return Response::err(coord.req_id, error),
    };
    let (saga, compensation_saga) = match existing_marker {
        Some(marker) => (saga, Some(marker)),
        None => match try_sparql_forward_commit(coord, &plan, saga).await {
            SparqlForwardOutcome::Settled(response) => return *response,
            SparqlForwardOutcome::Compensate(pair) => {
                let (saga, marker) = *pair;
                (saga, Some(marker))
            }
        },
    };
    let kept = match compensate_sparql_update(coord, &plan).await {
        Ok(kept) => kept,
        Err(response) => return *response,
    };
    finish_sparql_compensation(coord, saga, compensation_saga, &kept).await
}

/// Coordinate one signed SPARQL HTTP update over detached graph images. The
/// complete before/after plan is authenticated ciphertext bound to a digest-only
/// parent before lifecycle or graph state changes. Clustered graph spans use the
/// retained-decision cross-shard 2PC authority; local spans use its deterministic
/// child MutationBatches. A durable compensation marker makes restart choose one
/// direction forever, so a crash cannot alternate roll-forward and rollback.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
pub async fn coordinated_sparql_http_update(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    _caller: Option<&str>,
    verified_context: &VerifiedRequestContext,
    default_graph: &str,
    query: String,
    idempotency_key: Option<&str>,
) -> Response {
    let verified_actor = verified_context.agent_id().trim();
    if verified_actor.is_empty() {
        return Response::err(req_id, "ACCESS_DENIED: SPARQL update has no verified actor");
    }
    let idempotency_key = match validated_idempotency_key(idempotency_key) {
        Ok(key) => key,
        Err(refusal) => return Response::err(req_id, refusal),
    };
    let parent_method = Method::ApplyMutation {
        event_type: medulla_server_api::api::dispatch_support::SPARQL_HTTP_UPDATE_EVENT.to_string(),
        query: query.clone(),
        idempotency_key: None,
    };
    let backend = timed_read(state).await.persistence.clone();
    let Some(backend) = backend else {
        return Response::err(req_id, "SPARQL HTTP update requires durable persistence");
    };
    let Some(redb) = backend.as_redb() else {
        return Response::err(req_id, "SPARQL HTTP update requires durable redb");
    };
    let parent_id = match idempotency_key {
        Some(key) => {
            let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
            match resolve_keyed_parent_id(
                redb,
                verified_context.tenant(),
                verified_context.principal(),
                key,
                idempotency_retention_ms(),
                now_ms,
            ) {
                Ok(parent_id) => parent_id,
                Err(error) => return Response::err(req_id, error),
            }
        }
        None => medulla_server_api::batch_compile::opaque_request_key(
            "sparql-http-parent",
            default_graph,
            req_id,
            &parent_method,
        ),
    };
    let request_sha256 = sparql_request_sha256(&query);
    let compensation_id = medulla_server_api::batch_compile::opaque_coordinator_key(
        "sparql-http-compensation",
        default_graph,
        &parent_id,
    );
    let coord = SparqlUpdateCoordination {
        state,
        req_id,
        verified_context,
        verified_actor,
        redb,
        parent_id: &parent_id,
        compensation_id: &compensation_id,
        request_sha256: &request_sha256,
        keyed: idempotency_key.is_some(),
    };
    run_coordinated_sparql_http_update(&coord, &query, default_graph).await
}

/// The engine finishes a sealed SPARQL update that its caller did not see end
/// (MEDULLA-DURABLE-KERNEL-R034.2).
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
pub mod finish_sealed {
    use super::*;
    use medulla_kernel::kernel::dispatch_support::finish_admitted_write;
    use medulla_persistence::redb_backend::RedbBackend;
    use medulla_protocol_types::mutation_batch::{MutationBatchRecord, MutationBatchStatus};
    use medulla_server_api::sealed_write::{SealedCaller, SealedProgress};
    use medulla_server_ops::api::admin::saga;

    /// Whether `record` is the receipt of an update over several graphs.
    pub fn is_update(record: &MutationBatchRecord) -> bool {
        private_coordinator_plan_digest(&record.batch, SPARQL_RECOVERY_EVENT).is_ok()
    }

    fn opened_plan(
        redb: &RedbBackend,
        record: &MutationBatchRecord,
    ) -> Result<(SparqlRecoveryPlan, SealedFor), String> {
        let sealed = medulla_transaction::read_private_payload(
            &redb.admin_mutations_read()?,
            &record.batch.batch_id,
        )?
        .ok_or_else(|| "the receipt holds no sealed plan".to_string())?;
        let plan: SparqlRecoveryPlan =
            open_private_coordinator_plan(redb, &record.batch, SPARQL_RECOVERY_EVENT, &sealed)?;
        let sealed_for = plan
            .sealed_for
            .clone()
            .ok_or_else(|| "the sealed plan names no caller".to_string())?;
        Ok((plan, sealed_for))
    }

    /// The caller the plan of the open receipt `record` was sealed for.
    pub fn sealed_caller(
        redb: &RedbBackend,
        record: &MutationBatchRecord,
    ) -> Result<SealedCaller, String> {
        opened_plan(redb, record).map(|(_, sealed_for)| sealed_for.caller)
    }

    /// Finish the update of `record`. `Ok` says that its receipt has ended: the update is
    /// written, or it is taken back because a graph had moved.
    pub async fn finish(
        state: &Arc<RwLock<ServerState>>,
        record: &MutationBatchRecord,
    ) -> Result<(), String> {
        with_open_update(state, record, |coord, open, plan| {
            Box::pin(async move {
                let work = drive_sparql_update(coord, open, plan);
                let authority =
                    medulla_server_api_knob_config::carrier::CarrierAuthority::from_verified(
                        coord.verified_context,
                    )?;
                let response =
                    finish_admitted_write(saga::scope_admin_saga_authority(authority, work)).await;
                let ended = medulla_transaction::read_ledger(
                    &coord.redb.admin_mutations_read()?,
                    coord.parent_id,
                )?
                .is_some_and(|record| record.status == MutationBatchStatus::Committed);
                match ended {
                    true => Ok(()),
                    false => Err(response
                        .refusal_text()
                        .unwrap_or_else(|| "the update has not ended".to_string())),
                }
            })
        })
        .await
        .map(|_| ())
    }

    /// Which graphs of the open receipt `record` have its update. A graph the update made counts
    /// as written, and so does one that waits to be taken back.
    pub async fn progress(
        state: &Arc<RwLock<ServerState>>,
        record: &MutationBatchRecord,
    ) -> Result<SealedProgress, String> {
        with_open_update(state, record, |coord, _, plan| {
            Box::pin(async move { progress_of(coord, &plan).await })
        })
        .await
        .map(Option::unwrap_or_default)
    }

    async fn progress_of(
        coord: &SparqlUpdateCoordination<'_>,
        plan: &SparqlRecoveryPlan,
    ) -> Result<SealedProgress, String> {
        let mut progress = SealedProgress::default();
        for update in &plan.graphs {
            let graph = update.graph.as_str();
            let forward = written_version(coord, coord.parent_id, graph).await;
            let back = written_version(coord, coord.compensation_id, graph).await;
            let made =
                !update.existed_before && timed_read(coord.state).await.registry.exists(graph);
            let written = matches!((forward, back), (Ok(Some(_)), Ok(None)));
            match written || made {
                true => progress.written.push(update.graph.clone()),
                false => progress.missing.push(update.graph.clone()),
            }
        }
        Ok(progress)
    }

    /// End the update of `record`, which the engine does not finish. Answers the refusal that
    /// every repeat gets; it names the graphs that have the update and those that have not.
    pub async fn give_up(
        state: &Arc<RwLock<ServerState>>,
        record: &MutationBatchRecord,
        cause: &str,
    ) -> Result<String, String> {
        let cause = cause.to_string();
        let refusal = with_open_update(state, record, |coord, open, plan| {
            Box::pin(async move {
                let refusal = progress_of(coord, &plan).await?.refusal(&cause);
                let marker = saga::resume_named_admin_saga(
                    coord.redb,
                    coord.compensation_id,
                    Some(coord.verified_actor),
                )?;
                if let Some(marker) = marker.filter(|marker| marker.prepared) {
                    let end = ResultPayload::Bool(false);
                    saga::finish_admin_saga(coord.redb, marker.batch, marker.created_at_ms, end)?;
                }
                let end = saga::given_up_result(&refusal);
                saga::finish_admin_saga(coord.redb, open.batch, open.created_at_ms, end)?;
                Ok(refusal)
            })
        })
        .await?;
        Ok(refusal.unwrap_or_default())
    }

    type Work<'a, T> =
        std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, String>> + Send + 'a>>;

    /// Run `work` on the open update of `record` in its lane, or answer `None` when it has ended
    /// since it was listed.
    async fn with_open_update<T: Send>(
        state: &Arc<RwLock<ServerState>>,
        record: &MutationBatchRecord,
        work: impl for<'a> FnOnce(
                &'a SparqlUpdateCoordination<'a>,
                saga::AdminSaga,
                SparqlRecoveryPlan,
            ) -> Work<'a, T>
            + Send,
    ) -> Result<Option<T>, String> {
        let parent_id = record.batch.batch_id.as_str();
        let _worker = lock_update(parent_id).await;
        let backend = timed_read(state)
            .await
            .persistence
            .clone()
            .ok_or_else(|| "a sealed update requires a store".to_string())?;
        let redb = backend
            .as_redb()
            .ok_or_else(|| "a sealed update requires durable redb".to_string())?;
        let actor = record.committing_actor()?;
        let open = saga::resume_named_admin_saga(redb, parent_id, Some(actor))?;
        let Some(open) = open.filter(|open| open.prepared) else {
            return Ok(None);
        };
        let (plan, sealed_for) = opened_plan(redb, record)?;
        let context = sealed_for
            .caller
            .context(&timed_read(state).await.context, parent_id);
        let compensation_id = medulla_server_api::batch_compile::opaque_coordinator_key(
            "sparql-http-compensation",
            &sealed_for.default_graph,
            parent_id,
        );
        let request_sha256 = plan.request_sha256.clone();
        let coord = SparqlUpdateCoordination {
            state,
            req_id: 0,
            verified_context: &context,
            verified_actor: &sealed_for.caller.agent,
            redb,
            parent_id,
            compensation_id: &compensation_id,
            request_sha256: &request_sha256,
            keyed: false,
        };
        work(&coord, open, plan).await.map(Some)
    }
}

/// Write one RDF body to one graph (MEDULLA-FEDERATED-QUERY-R740.3, R740.5). `query` is the
/// JSON envelope `{media_type, mode, body, graph?}` of the `RDF_GRAPH_WRITE_EVENT`; the
/// optional `graph` names the target, else the request graph is written.
///
/// The body is parsed by the function the graph-store route calls, so both entries refuse
/// the same bodies with the same codes before anything is planned. The resulting update
/// text then commits through [`coordinated_sparql_http_update`]: there is no second write
/// path, and an unauthorized caller refuses `SPARQL_UPDATE_FORBIDDEN` there.
#[cfg(feature = "sparql-http")]
pub async fn coordinated_rdf_graph_write(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    caller: Option<&str>,
    verified_context: &VerifiedRequestContext,
    graph: &str,
    query: String,
    idempotency_key: Option<&str>,
) -> Response {
    let write = match medulla_server_blob::sparql_http::rdf_graph_write_event(&query, graph) {
        Ok(write) => write,
        Err(refusal) => return Response::err(req_id, refusal.message()),
    };
    // MEDULLA-IDENTITY-R779.3: the right comes before the graph is opened or missed.
    let denied = medulla_server_auth::access::write_targets_refusal(
        &*timed_read(state).await,
        verified_context,
        [&write.graph],
    );
    if let Some(denied) = denied {
        return Response::err(req_id, format!("SPARQL_UPDATE_FORBIDDEN: {denied}"));
    }
    // MEDULLA-FEDERATED-QUERY-R740.5: a delete names a graph that exists.
    if write.mode == medulla_server_blob::sparql_http::RdfWriteMode::Delete {
        medulla_server_api::api::reentry::ensure_graph_resident(state, &write.graph).await;
        if !timed_read(state).await.registry.exists(&write.graph) {
            return Response::err(
                req_id,
                format!(
                    "{}: no such graph",
                    medulla_types_contract::contract::ServerErrorCode::GraphNotFound.as_str()
                ),
            );
        }
    }
    coordinated_sparql_http_update(
        state,
        req_id,
        caller,
        verified_context,
        &write.graph,
        write.update,
        idempotency_key,
    )
    .await
}

/// `AddTriples` over an N-Quads or TriG dataset that names graphs other than the request graph
/// (MEDULLA-FEDERATED-QUERY-R752.1). Returns `None` when the request is not such a write (one text
/// field is not exactly `nquads` or `trig`, the body does not parse, or it names no other graph),
/// so the ordinary `AddTriples` handler answers it.
///
/// The quads become one `INSERT DATA` update with a `GRAPH` block per named graph, and that update
/// commits through [`coordinated_sparql_http_update`]: one atomic write across every graph it
/// names, validated against each graph's integrity policy before any graph changes, so one
/// refusal writes nothing. A graph the caller cannot write refuses `RDF_DATASET_GRAPH_MISMATCH`
/// before anything is planned; a graph that does not exist is created only for `graph:admin`.
#[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
pub async fn coordinated_dataset_add_triples(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified_context: &VerifiedRequestContext,
    graph: &str,
    texts: [&str; 4],
    replace_named: bool,
) -> Option<Response> {
    use medulla_rdf::oxrdf::{GraphName, Triple};
    use medulla_types_contract::contract::ServerErrorCode as Code;
    let [_, _, nquads, trig] = texts;
    let given = texts.iter().filter(|text| !text.trim().is_empty()).count();
    if given != 1 || (nquads.trim().is_empty() && trig.trim().is_empty()) {
        return None;
    }
    let parsed = if nquads.trim().is_empty() {
        medulla_rdf::mapping::parse_trig(trig)
    } else {
        medulla_rdf::mapping::parse_nquads(nquads)
    };
    let quads = parsed.ok()?;
    let mut groups: std::collections::BTreeMap<Option<String>, Vec<Triple>> =
        std::collections::BTreeMap::new();
    for quad in quads {
        let key = match &quad.graph_name {
            GraphName::DefaultGraph => None,
            GraphName::NamedNode(name) if name.as_str() == graph => None,
            GraphName::NamedNode(name) => Some(name.as_str().to_string()),
            _ => return None,
        };
        groups.entry(key).or_default().push(Triple {
            subject: quad.subject,
            predicate: quad.predicate,
            object: quad.object,
        });
    }
    if groups.keys().all(Option::is_none) {
        return None;
    }
    if replace_named {
        return Some(Response::err(
            req_id,
            "INVALID_ARGUMENT: AddTriples: replace_named writes the request graph only",
        ));
    }
    let total: usize = groups.values().map(Vec::len).sum();
    if total > medulla_server_blob::sparql_http::RDF_BODY_MAX_TRIPLES {
        return Some(Response::err(
            req_id,
            format!(
                "{}: the body holds more than {} triples",
                Code::RdfBodyTooLarge.as_str(),
                medulla_server_blob::sparql_http::RDF_BODY_MAX_TRIPLES
            ),
        ));
    }
    let mismatch = || {
        Response::err(
            req_id,
            format!(
                "{}: a quad names a graph the caller cannot write",
                Code::RdfDatasetGraphMismatch.as_str()
            ),
        )
    };
    let mut named: Vec<String> = groups.keys().flatten().cloned().collect();
    // MEDULLA-IDENTITY-R779.3: the right comes before a graph is opened.
    if medulla_server_auth::access::write_targets_refusal(
        &*timed_read(state).await,
        verified_context,
        &named,
    )
    .is_some()
    {
        return Some(mismatch());
    }
    named.push(graph.to_string());
    let _open = match medulla_server_api::api::reentry::open_graphs(state, named).await {
        Ok(open) => open,
        Err(refusal) => return Some(Response::err(req_id, refusal)),
    };
    {
        let current = timed_read(state).await;
        let admin = verified_context.allows_method("graph:admin", true);
        for target in groups.keys().flatten() {
            match current.registry.get(target) {
                Some(entry) => {
                    if check_graph_access(
                        &current.isolation,
                        Some(verified_context.agent_id()),
                        target,
                        entry.graph_type,
                        entry.owner.as_deref(),
                        entry.importing.as_deref(),
                        AccessLevel::Write,
                    )
                    .is_err()
                    {
                        return Some(mismatch());
                    }
                }
                None if !admin => return Some(mismatch()),
                None => {}
            }
        }
    }
    // The catalog guards every own-graph write runs, on every graph this write touches
    // (MEDULLA-FEDERATED-QUERY-R752): one function, the target graph's own core (a graph the
    // write creates has none yet, so it is guarded against an empty one).
    {
        let current = timed_read(state).await;
        let authority =
            match medulla_server_api_knob_config::carrier::GraphReadAuthority::from_verified(
                verified_context,
                &current.isolation,
            ) {
                Ok(authority) => authority,
                Err(error) => return Some(Response::err(req_id, error)),
            };
        for (target, triples) in groups.iter_mut() {
            let name = target.as_deref().unwrap_or(graph);
            let core = match current.registry.get(name) {
                Some(entry) => entry.core.clone(),
                None => std::sync::Arc::new(medulla_graph_core::graph::GraphCore::new()),
            };
            if let Err(refusal) =
                medulla_h_sparql::rdf::guard_graph_write(triples, &core, Some(&authority))
            {
                return Some(Response::err(req_id, refusal));
            }
        }
    }
    let mut update = String::from("INSERT DATA {\n");
    for (target, triples) in &groups {
        let body = match medulla_rdf::mapping::to_ntriples(triples) {
            Ok(body) => body,
            Err(error) => {
                return Some(Response::err(
                    req_id,
                    format!("{}: {error}", Code::RdfParseFailed.as_str()),
                ))
            }
        };
        match target {
            None => update.push_str(&body),
            Some(name) => update.push_str(&format!("GRAPH <{name}> {{\n{body}}}\n")),
        }
    }
    update.push('}');
    let response = coordinated_sparql_http_update(
        state,
        req_id,
        Some(verified_context.agent_id()),
        verified_context,
        graph,
        update,
        None,
    )
    .await;
    if response.refusal_text().is_some() {
        return Some(response);
    }
    let report = medulla_query_types::rdf_report::LoadReport {
        triples: total,
        multivalue: 0,
        removed: None,
    };
    Some(Response::ok(
        req_id,
        ResultPayload::of_ref::<
            medulla_protocol_types_result_contract::result_contract::graph::AddTriples,
        >(&report),
    ))
}

/// Refuse a SPARQL HTTP update in a build without durable redb and security support.
#[cfg(all(
    feature = "sparql-http",
    not(all(feature = "redb", feature = "security"))
))]
pub async fn coordinated_sparql_http_update(
    _state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    _caller: Option<&str>,
    _verified_context: &VerifiedRequestContext,
    _default_graph: &str,
    _query: String,
    _idempotency_key: Option<&str>,
) -> Response {
    Response::err(
        req_id,
        "SPARQL HTTP update requires a build with durable redb support",
    )
}

#[cfg(all(test, feature = "redb", feature = "security", feature = "sparql-http"))]
mod coordinator_restart_tests {
    use super::*;
    use medulla_mutation_types::mutation_scope::DurabilityDomain;
    use medulla_mutation_types::mutation_scope::MutationSurface;
    use medulla_protocol_types::mutation_batch::MutationBatchStatus;
    use medulla_transaction::{read_ledger, read_private_payload};

    /// The coordinator owner file is ledger-only: receipts and sealed payloads.
    type Owner = medulla_storage::LedgerOnlyOwner;

    /// The ONE physical owner file each test opens, and the principal + proof
    /// bytes this module's grant authority accepts for it.
    const TEST_PHYSICAL_STORE: &str = "epistemic-graph:sparql-coordinator-test";
    const TEST_PRINCIPAL: &str = "principal:epistemic-graph:sparql-coordinator-test";
    const TEST_PROOF: &[u8] = b"sparql-coordinator-test-scope-grant";

    /// Test-local [`medulla_storage_recovery::physical::integrity::PrivatePayloadIntegrity`], mirroring
    /// `persistence::redb_backend::TxnRecoveryPrivateIntegrity` exactly (same
    /// unseal-then-compare-SHA-256 check) but keyed off the test's own in-memory
    /// cipher. These tests seal and read real private (encrypted) coordinator
    /// recovery payloads, so — exactly like production — the store needs a real
    /// authority; `None` here would not be a stub, it would silently disable the
    /// authentication these tests exist to exercise.
    struct TestPrivateIntegrity(medulla_kernel::crypto::ValueCipher);

    impl medulla_storage_recovery::physical::integrity::PrivatePayloadIntegrity
        for TestPrivateIntegrity
    {
        fn authenticate(
            &self,
            sealed: &[u8],
            expected_plaintext_digest: &str,
        ) -> Result<(), String> {
            medulla_persistence_shardops::admin_integrity::authenticate_private_payload(
                &self.0,
                sealed,
                expected_plaintext_digest,
            )
        }
    }

    /// This module's composition root for scope grants (RF-RULING-004): these
    /// tests have no engine root, so they decide their own. Not a permissive
    /// stub — it is built for ONE layout and checks that layout, the scope
    /// tenant, the principal AND the proof bytes, so any other layout, tenant,
    /// principal or proof still fails closed.
    struct TestScopeVerifier;

    impl medulla_storage::ScopeGrantVerifier for TestScopeVerifier {
        fn verify(
            &self,
            _physical: &medulla_storage::PhysicalStoreIdentity,
            layout: medulla_storage::OwnerLayout,
            identity: &medulla_mutation_types::mutation_scope::MutationScopeIdentity,
            principal: &str,
            proof: &[u8],
        ) -> Result<(), String> {
            if layout != medulla_storage::OwnerLayout::LedgerOnly
                || identity.tenant().as_str() != "native"
                || principal != TEST_PRINCIPAL
                || proof != TEST_PROOF
            {
                return Err("sparql coordinator test scope grant rejected".to_string());
            }
            Ok(())
        }
    }

    /// Open (creating when absent) the coordinator owner file at `path` exactly
    /// as a composition root does: the storage kernel, the one mutation kernel
    /// it issues once, and the single authenticated, ledger-bootstrapped scope.
    fn open_coordinator_store(
        path: &std::path::Path,
        identity: &medulla_mutation_types::mutation_scope::MutationScopeIdentity,
        cipher: &medulla_kernel::crypto::ValueCipher,
    ) -> (
        medulla_storage::StorageKernel,
        medulla_transaction::MutationKernel,
        medulla_storage::OwnedStoreHandle<Owner>,
    ) {
        let physical = medulla_storage::PhysicalStoreIdentity::new(TEST_PHYSICAL_STORE).unwrap();
        let integrity: Option<
            Arc<dyn medulla_storage_recovery::physical::integrity::PrivatePayloadIntegrity>,
        > = Some(Arc::new(TestPrivateIntegrity(cipher.clone())));
        let kernel = if path.exists() {
            medulla_storage::StorageKernel::open_owner::<Owner>(path, physical, integrity)
        } else {
            medulla_storage::StorageKernel::create_owner::<Owner>(path, physical, integrity)
        }
        .unwrap();
        let (kernel, authority) = kernel.into_read_and_mutation_authority().unwrap();
        let mutations = medulla_transaction::MutationKernel::new(authority);
        let grant = kernel
            .authenticate_scope::<Owner>(
                &TestScopeVerifier,
                identity.clone(),
                TEST_PRINCIPAL.to_string(),
                TEST_PROOF,
            )
            .unwrap();
        let owner = kernel.bind_serving_scope(grant, 0).unwrap();
        mutations.bootstrap_ledger(&owner).unwrap();
        (kernel, mutations, owner)
    }

    fn parent_batch(
        id: &str,
        digest: &str,
        event_type: &str,
    ) -> medulla_protocol_types::mutation_batch::MutationBatch {
        medulla_server_api::batch_compile::compile_opaque_digest(
            medulla_server_api::batch_compile::CompileBatch {
                status_writer: medulla_types::edit_machine::StatusWriter::Caller,
                batch_id: id,
                request_id: 41,
                attempt_nonce: None,
                principal: Some("system"),
                tenant: "native",
                graph: "cluster-admin",
                placement_epoch: 0,
                idempotency_key: id,
                expected_graph_version: Some(0),
                fencing_token: None,
                created_at_ms: 1,
                default_surface: MutationSurface::Other,
                authoritative_state: None,
            },
            digest,
            MutationSurface::Other,
            DurabilityDomain::MultiGraph,
            event_type,
        )
        .unwrap()
    }

    #[test]
    fn encrypted_sparql_preimages_survive_process_restart_and_tamper_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("coordinator.redb");
        let cipher = medulla_kernel::crypto::ValueCipher::from_key_material(b"restart-test-key");
        let plan = SparqlRecoveryPlan {
            schema_version: 1,
            graphs: vec![medulla_server_blob::sparql_http::PlannedGraphUpdate {
                graph: "graph-opaque".to_string(),
                graph_type: medulla_protocol_types_result_contract::support_04::GraphType::Global,
                existed_before: true,
                base_version: 0,
                before_msgpack: vec![0x91, 0x01],
                after_msgpack: vec![0x91, 0x02],
            }],
            counts: medulla_query_types::rdf_report::UpdateReport::default(),
            request_sha256: String::new(),
            sealed_for: None,
        };
        let (digest, encrypted) =
            seal_private_coordinator_plan_with_cipher(&cipher, &plan).unwrap();
        let batch = parent_batch("sparql-parent", &digest, SPARQL_RECOVERY_EVENT);
        let identity = batch.identity.clone();
        {
            let (_kernel, mutations, owner) = open_coordinator_store(&path, &identity, &cipher);
            let begun = mutations.saga_step(&owner, &batch, 1, Some(&encrypted));
            assert!(matches!(
                begun.unwrap(),
                medulla_transaction::SagaBegin::Execute
            ));
        }
        let (kernel, _mutations, owner) = open_coordinator_store(&path, &identity, &cipher);
        let read = kernel.read_scope(&owner).unwrap();
        let record = read_ledger(&read, &batch.batch_id).unwrap().unwrap();
        assert_eq!(record.status, MutationBatchStatus::Prepared);
        let recovered = read_private_payload(&read, &batch.batch_id)
            .unwrap()
            .unwrap();
        let opened: SparqlRecoveryPlan = open_private_coordinator_plan_with_cipher(
            &cipher,
            &record.batch,
            SPARQL_RECOVERY_EVENT,
            &recovered,
        )
        .unwrap();
        assert_eq!(opened.graphs[0].before_msgpack, vec![0x91, 0x01]);
        let mut tampered = recovered;
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(
            open_private_coordinator_plan_with_cipher::<SparqlRecoveryPlan>(
                &cipher,
                &record.batch,
                SPARQL_RECOVERY_EVENT,
                &tampered,
            )
            .is_err()
        );
    }

    #[test]
    fn durable_compensation_marker_fixes_restart_direction_and_erases_its_plan() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("compensation.redb");
        let cipher =
            medulla_kernel::crypto::ValueCipher::from_key_material(b"compensation-test-key");
        let parent_plan = SparqlRecoveryPlan {
            schema_version: 1,
            graphs: Vec::new(),
            counts: medulla_query_types::rdf_report::UpdateReport::default(),
            request_sha256: String::new(),
            sealed_for: None,
        };
        let (parent_digest, parent_encrypted) =
            seal_private_coordinator_plan_with_cipher(&cipher, &parent_plan).unwrap();
        let parent = parent_batch("sparql-parent", &parent_digest, SPARQL_RECOVERY_EVENT);
        let (marker_digest, marker_encrypted) =
            seal_private_coordinator_plan_with_cipher(&cipher, &parent_plan).unwrap();
        let marker = parent_batch(
            "sparql-compensation",
            &marker_digest,
            SPARQL_COMPENSATION_EVENT,
        );
        let identity = parent.identity.clone();
        {
            let (_kernel, mutations, owner) = open_coordinator_store(&path, &identity, &cipher);
            mutations
                .saga_step(&owner, &parent, 1, Some(&parent_encrypted))
                .unwrap();
            mutations
                .saga_step(&owner, &marker, 2, Some(&marker_encrypted))
                .unwrap();
            let result = rmp_serde::to_vec_named(&ResultPayload::Bool(true)).unwrap();
            mutations.saga_end(&owner, &marker, result, 3).unwrap();
        }
        let (kernel, _mutations, owner) = open_coordinator_store(&path, &identity, &cipher);
        let read = kernel.read_scope(&owner).unwrap();
        let status = |id: &str| read_ledger(&read, id).unwrap().unwrap().status;
        assert_eq!(status(&parent.batch_id), MutationBatchStatus::Prepared);
        assert_eq!(status(&marker.batch_id), MutationBatchStatus::Committed);
        let sealed = |id: &str| read_private_payload(&read, id).unwrap();
        assert!(sealed(&parent.batch_id).is_some());
        assert!(sealed(&marker.batch_id).is_none());
    }
}

#[cfg(all(test, feature = "redb", feature = "security", feature = "sparql-http"))]
mod tests {
    use super::*;
    use medulla_persistence::AsRedb;
    use medulla_protocol_types_result_contract::result_contract::transactions::SparqlUpdateReport;
    use medulla_protocol_types_result_contract::support_04::GraphType;

    fn first_report(text: &str) -> ResultPayload {
        ResultPayload::of::<
            medulla_protocol_types_result_contract::result_contract::graph::ApplyMutation,
        >(SparqlUpdateReport {
            operations: 1,
            inserted: 2,
            request_sha256: sparql_request_sha256(text),
            batch_id: "first".to_string(),
            ..SparqlUpdateReport::default()
        })
        .unwrap()
    }

    // spec: MEDULLA-CONTRACT-R072.1
    #[test]
    fn a_replayed_key_answers_the_first_report_and_a_different_text_conflicts() {
        let text = "INSERT DATA { <a> <b> <c> }";
        let digest = sparql_request_sha256(text);
        // Same text: the first report comes back, marked replayed, otherwise unchanged.
        let ResultPayload::Json(replayed) =
            judge_keyed_replay(first_report(text), &digest).unwrap()
        else {
            panic!("a replay answers JSON");
        };
        assert_eq!(replayed["replayed"], true);
        assert_eq!(replayed["batch_id"], "first");
        assert_eq!(replayed["inserted"], 2);
        // Different text under the same key: refused before any write.
        let other = sparql_request_sha256("INSERT DATA { <a> <b> <d> }");
        let refusal = judge_keyed_replay(first_report(text), &other).unwrap_err();
        assert!(refusal.starts_with("IDEMPOTENCY_KEY_REUSED"), "{refusal}");
        assert!(check_keyed_text(&digest, &other)
            .unwrap_err()
            .starts_with("IDEMPOTENCY_KEY_REUSED"));
        assert!(check_keyed_text(&digest, &digest).is_ok());
    }

    // spec: MEDULLA-CONTRACT-R072.1
    #[test]
    fn a_key_is_scoped_to_its_tenant_and_principal_and_generation() {
        let base = keyed_parent_id("t1", "alice", "k", 0);
        assert_eq!(base, keyed_parent_id("t1", "alice", "k", 0));
        assert_ne!(base, keyed_parent_id("t1", "bob", "k", 0));
        assert_ne!(base, keyed_parent_id("t2", "alice", "k", 0));
        assert_ne!(base, keyed_parent_id("t1", "alice", "k2", 0));
        assert_ne!(base, keyed_parent_id("t1", "alice", "k", 1));
    }

    // spec: MEDULLA-CONTRACT-R072.1
    #[test]
    fn keys_expire_after_retention_and_bad_keys_refuse() {
        assert!(key_is_current(true, 1_000, 1_500, 600));
        assert!(!key_is_current(true, 1_000, 1_601, 600));
        assert!(
            key_is_current(false, 0, u64::MAX, 600),
            "a prepared saga must finish"
        );
        assert_eq!(validated_idempotency_key(None), Ok(None));
        assert_eq!(validated_idempotency_key(Some("ok")), Ok(Some("ok")));
        for bad in ["", "  ", "a\nb", &"x".repeat(257)] {
            assert!(validated_idempotency_key(Some(bad))
                .unwrap_err()
                .starts_with("IDEMPOTENCY_KEY_INVALID"));
        }
    }

    const ACTOR: &str = "base-stale-actor";
    const GRAPH: &str = "release-pointer";
    const GUARDED: &str = "DELETE { <http://ex/release> <http://ex/current> \"v1\" } \
         INSERT { <http://ex/release> <http://ex/current> \"{next}\" } \
         WHERE { <http://ex/release> <http://ex/current> \"v1\" }";

    /// A state over a durable store holding one graph that carries the release pointer triple.
    async fn state_with_pointer(
        dir: &std::path::Path,
    ) -> (Arc<RwLock<ServerState>>, VerifiedRequestContext) {
        let mut state =
            ServerState::new_for_test("base-stale-secret", ServerState::test_isolation(ACTOR));
        state.persist_dir = Some(dir.to_string_lossy().into_owned());
        let root = dir.join("graphs");
        std::fs::create_dir_all(&root).unwrap();
        let backend = medulla_persistence::redb_backend::RedbBackend::open_with_crypto(
            root.to_string_lossy().into_owned(),
            64,
            &medulla_kernel::crypto::test_at_rest_config(),
        )
        .unwrap();
        state.persistence = Some(Arc::new(backend));
        // The creation of a graph an update misses is served by the router, which this crate does
        // not link; `tests/federated` proves it. Here the graphs of the notes are there.
        for graph in [GRAPH, LOG_IRI, ARCHIVE_IRI] {
            state
                .registry
                .create_graph(graph, GraphType::Global, None)
                .unwrap();
        }
        let state = Arc::new(RwLock::new(state));
        let context =
            VerifiedRequestContext::verified_for_test_with_scopes(ACTOR, "tenant", &["*"]);
        let seeded = coordinated_sparql_http_update(
            &state,
            1,
            Some(ACTOR),
            &context,
            GRAPH,
            "INSERT DATA { <http://ex/release> <http://ex/current> \"v1\" }".to_string(),
            None,
        )
        .await;
        assert!(seeded.error.is_none(), "{seeded:?}");
        (state, context)
    }

    fn guarded(next: &str) -> String {
        GUARDED.replace("{next}", next)
    }

    async fn image(state: &Arc<RwLock<ServerState>>) -> Vec<u8> {
        let core = state.read().await.registry.get(GRAPH).unwrap().core.clone();
        core.to_msgpack().unwrap()
    }

    /// One coordination over `state`, named by `tag` so two updates hold distinct sagas.
    fn coordination<'a>(
        state: &'a Arc<RwLock<ServerState>>,
        context: &'a VerifiedRequestContext,
        redb: &'a medulla_persistence::redb_backend::RedbBackend,
        ids: (&'a str, &'a str),
        req_id: u64,
    ) -> SparqlUpdateCoordination<'a> {
        SparqlUpdateCoordination {
            state,
            req_id,
            verified_context: context,
            verified_actor: ACTOR,
            redb,
            parent_id: ids.0,
            compensation_id: ids.1,
            request_sha256: "",
            keyed: false,
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R749.1
    #[tokio::test]
    async fn a_commit_on_a_moved_graph_refuses_base_stale_and_writes_nothing() {
        let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir = tempfile::tempdir().unwrap();
        let (state, context) = state_with_pointer(dir.path()).await;
        let backend = state.read().await.persistence.clone().unwrap();
        let redb = backend.as_redb().unwrap();
        let first = coordination(&state, &context, redb, ("parent-a", "comp-a"), 11);
        let second = coordination(&state, &context, redb, ("parent-b", "comp-b"), 12);

        // Both updates are planned on the snapshot the seed left, before either commits.
        let (saga_a, plan_a) = build_sparql_update_plan(&first, &guarded("v2"), GRAPH)
            .await
            .map_err(|r| r.error)
            .unwrap();
        let (saga_b, plan_b) = build_sparql_update_plan(&second, &guarded("v3"), GRAPH)
            .await
            .map_err(|r| r.error)
            .unwrap();
        assert_eq!(plan_a.graphs[0].base_version, plan_b.graphs[0].base_version);
        assert!(plan_a.graphs[0].base_version > 0);

        // The first commit takes the snapshot; the graph moves one version.
        match try_sparql_forward_commit(&first, &plan_a, saga_a).await {
            SparqlForwardOutcome::Settled(response) => {
                assert!(response.error.is_none(), "{response:?}")
            }
            SparqlForwardOutcome::Compensate(_) => panic!("the first commit must settle"),
        }
        let after_first = image(&state).await;

        // The second plan was made on the old snapshot: it refuses and the graph is untouched.
        match try_sparql_forward_commit(&second, &plan_b, saga_b).await {
            SparqlForwardOutcome::Settled(response) => {
                // The wire carries the code in `error` and the versions in `error_detail`.
                let error = response
                    .refusal_text()
                    .expect("the second commit must refuse");
                assert!(error.starts_with("SPARQL_UPDATE_BASE_STALE"), "{error}");
                assert!(error.contains(GRAPH), "{error}");
            }
            SparqlForwardOutcome::Compensate(_) => panic!("a stale plan must not compensate"),
        }
        assert_eq!(image(&state).await, after_first);

        // A retry replans on the new state: its guard is false, so it reports zero changes.
        let retried = coordinated_sparql_http_update(
            &state,
            13,
            Some(ACTOR),
            &context,
            GRAPH,
            guarded("v3"),
            None,
        )
        .await;
        assert!(retried.error.is_none(), "{retried:?}");
        assert_eq!(image(&state).await, after_first);
    }

    const LOG_IRI: &str = "http://ex/log";
    const ARCHIVE_IRI: &str = "http://ex/archive";

    /// Write the note `text` to the graph [`LOG_IRI`].
    async fn write_note(
        state: &Arc<RwLock<ServerState>>,
        context: &VerifiedRequestContext,
        req_id: u64,
        text: &str,
    ) {
        write_note_to(state, context, req_id, LOG_IRI, text).await;
    }

    async fn write_note_to(
        state: &Arc<RwLock<ServerState>>,
        context: &VerifiedRequestContext,
        req_id: u64,
        graph: &str,
        text: &str,
    ) {
        let update = format!(
            "INSERT DATA {{ GRAPH <{graph}> {{ <http://ex/{text}> <http://ex/says> \"{text}\" }} }}"
        );
        let answer = coordinated_sparql_http_update(
            state,
            req_id,
            Some(ACTOR),
            context,
            GRAPH,
            update,
            None,
        )
        .await;
        assert!(answer.error.is_none(), "{answer:?}");
    }

    /// An update that moves the release pointer to `next` and writes the note `text`.
    fn guarded_with_note(next: &str, text: &str) -> String {
        guarded(next).replace(
            "INSERT {",
            &format!(
                "INSERT {{ GRAPH <{LOG_IRI}> {{ <http://ex/{text}> <http://ex/says> \"{text}\" }}"
            ),
        )
    }

    /// The graph of the plan that holds the notes. It is written before the release pointer.
    fn log_update(
        plan: &SparqlRecoveryPlan,
    ) -> &medulla_server_blob::sparql_http::PlannedGraphUpdate {
        let update = plan
            .graphs
            .iter()
            .find(|update| update.graph != GRAPH)
            .expect("the update writes two graphs");
        assert!(update.graph.as_str() < GRAPH);
        update
    }

    /// Which of the notes `texts` the rows of the graph `name` hold, in memory and in the store
    /// alike.
    async fn notes(state: &Arc<RwLock<ServerState>>, name: &str, texts: &[&str]) -> Vec<bool> {
        let (core, backend) = {
            let state = state.read().await;
            let core = state.registry.get(name).unwrap().core.clone();
            (core, state.persistence.clone().unwrap())
        };
        let file = medulla_kernel::persist::sanitize(name);
        let (stored, version) = backend
            .read_authoritative_graph_snapshot(&file)
            .await
            .unwrap()
            .expect("the graph is stored");
        assert_eq!(version, core.version());
        assert!(stored.ledger.is_empty(), "a line of the log was stored");
        let held = |image: Vec<u8>| -> Vec<bool> {
            let holds = |text: &&str| {
                image
                    .windows(text.len())
                    .any(|window| window == text.as_bytes())
            };
            texts.iter().map(holds).collect()
        };
        let stored = held(stored.to_msgpack().unwrap());
        let live = held(core.to_msgpack().unwrap());
        assert_eq!(live, stored, "memory and store of {name} differ");
        stored
    }

    /// Write every graph of `plan` but the release pointer, as a commit does that is cut off before
    /// its last graph.
    async fn cut_before_pointer(coord: &SparqlUpdateCoordination<'_>, plan: &SparqlRecoveryPlan) {
        let writes = plan
            .graphs
            .iter()
            .filter(|update| update.graph != GRAPH)
            .map(|update| medulla_h_txn::txn::CoordinatedGraphWrite {
                graph_name: update.graph.clone(),
                graph_type: update.graph_type,
                methods: vec![Method::FromMsgpack {
                    msgpack: update.after_msgpack.clone(),
                }],
                expected_version: Some(update.base_version),
            })
            .collect();
        let answer = medulla_h_txn::txn::commit_coordinated_graph_methods_with_nonce(
            coord.state,
            coord.req_id,
            Some(ACTOR),
            coord.parent_id,
            writes,
            sparql_tenant_scope(coord).ok().expect("a tenant").as_str(),
            coord.verified_context.attempt_nonce(),
        )
        .await;
        assert!(answer.error.is_none(), "{answer:?}");
    }

    /// Another update moves the release pointer to `v2`, so the version a plan holds is no longer
    /// the one of the graph.
    async fn move_pointer(state: &Arc<RwLock<ServerState>>, req_id: u64) {
        let context =
            VerifiedRequestContext::verified_for_test_with_scopes(ACTOR, "tenant", &["*"]);
        let moved = coordinated_sparql_http_update(
            state,
            req_id,
            Some(ACTOR),
            &context,
            GRAPH,
            guarded("v2"),
            None,
        )
        .await;
        assert!(moved.error.is_none(), "{moved:?}");
    }

    fn refusal_of(outcome: SparqlForwardOutcome) -> (String, String) {
        match outcome {
            SparqlForwardOutcome::Settled(response) => (
                response.error.expect("the update is refused"),
                response.error_detail.unwrap_or_default(),
            ),
            SparqlForwardOutcome::Compensate(_) => panic!("a stale plan must not compensate"),
        }
    }

    /// A refused update does not touch the other graphs it planned to write.
    // spec: MEDULLA-FEDERATED-QUERY-R749.3
    #[tokio::test]
    async fn a_refused_update_leaves_the_graphs_it_did_not_write() {
        let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir = tempfile::tempdir().unwrap();
        let (state, context) = state_with_pointer(dir.path()).await;
        write_note(&state, &context, 2, "first-note").await;
        let backend = state.read().await.persistence.clone().unwrap();
        let redb = backend.as_redb().unwrap();
        let update = coordination(&state, &context, redb, ("parent-b", "comp-b"), 12);
        let (saga, plan) =
            build_sparql_update_plan(&update, &guarded_with_note("v3", "second-note"), GRAPH)
                .await
                .map_err(|r| r.error)
                .unwrap();
        let log = log_update(&plan).graph.clone();
        move_pointer(&state, 13).await;
        let core = state.read().await.registry.get(&log).unwrap().core.clone();
        let version = core.version();

        let (code, _) = refusal_of(try_sparql_forward_commit(&update, &plan, saga).await);

        assert_eq!(code, "SPARQL_UPDATE_BASE_STALE");
        assert_eq!(core.version(), version, "the refused update wrote the log");
        assert_eq!(
            notes(&state, &log, &["first-note", "second-note"]).await,
            [true, false]
        );
    }

    /// An update that ended after its first graph is finished when no planned graph was moved by
    /// somebody else, and a change of another writer to the written graph stays.
    // spec: MEDULLA-FEDERATED-QUERY-R749.1
    #[tokio::test]
    async fn an_update_that_was_cut_off_is_finished() {
        let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir = tempfile::tempdir().unwrap();
        let (state, context) = state_with_pointer(dir.path()).await;
        write_note(&state, &context, 2, "first-note").await;
        let backend = state.read().await.persistence.clone().unwrap();
        let redb = backend.as_redb().unwrap();
        let update = coordination(&state, &context, redb, ("parent-b", "comp-b"), 12);
        let (saga, plan) =
            build_sparql_update_plan(&update, &guarded_with_note("v3", "second-note"), GRAPH)
                .await
                .map_err(|r| r.error)
                .unwrap();
        let log = log_update(&plan).graph.clone();
        cut_before_pointer(&update, &plan).await;
        write_note(&state, &context, 13, "foreign-note").await;

        match try_sparql_forward_commit(&update, &plan, saga).await {
            SparqlForwardOutcome::Settled(response) => {
                assert!(response.error.is_none(), "{response:?}")
            }
            SparqlForwardOutcome::Compensate(_) => panic!("the update must be finished"),
        }

        assert_eq!(
            notes(&state, &log, &["first-note", "second-note", "foreign-note"]).await,
            [true, true, true]
        );
        assert_eq!(notes(&state, GRAPH, &["v1", "v3"]).await, [false, true]);
    }

    /// A refused update takes back the graph it has written.
    // spec: MEDULLA-FEDERATED-QUERY-R749.3
    #[tokio::test]
    async fn a_refused_update_takes_back_the_graph_it_has_written() {
        let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir = tempfile::tempdir().unwrap();
        let (state, context) = state_with_pointer(dir.path()).await;
        write_note(&state, &context, 2, "first-note").await;
        let context = VerifiedRequestContext::from_verified_claims_with_nonce(
            context.claims().clone(),
            "cut-update".to_string(),
            Some(medulla_types_contract::contract::Nonce::from_bytes([7; 32])),
        );
        let backend = state.read().await.persistence.clone().unwrap();
        let redb = backend.as_redb().unwrap();
        let update = coordination(&state, &context, redb, ("parent-b", "comp-b"), 12);
        let (saga, plan) =
            build_sparql_update_plan(&update, &guarded_with_note("v3", "second-note"), GRAPH)
                .await
                .map_err(|r| r.error)
                .unwrap();
        let log = log_update(&plan).graph.clone();
        // A reader of the log of changes that has followed the graph so far.
        let core = state.read().await.registry.get(&log).unwrap().core.clone();
        let read = core.get_ledger().len();
        let reader = medulla_graph_core::graph::GraphCore::new();
        reader.from_msgpack(&core.to_msgpack().unwrap()).unwrap();
        cut_before_pointer(&update, &plan).await;
        move_pointer(&state, 14).await;
        assert_eq!(notes(&state, &log, &["second-note"]).await, [true]);

        let (code, _) = refusal_of(try_sparql_forward_commit(&update, &plan, saga).await);

        // The cut update did commit this graph, so its line stands, and behind it the lines that
        // take it back. No line vanished, and who applies the rest of them has the rows again.
        assert_eq!(core.ledger_watermark(), 0);
        let lines = core.get_ledger();
        assert!(lines.len() > read, "the log lost lines");
        reader.apply_ledger(lines[read..].to_vec()).unwrap();
        let rows = |core: &medulla_graph_core::graph::GraphCore| {
            let mut image = core.snapshot();
            image.nodes.sort();
            image.edges.sort();
            (image.nodes, image.edges)
        };
        assert_eq!(rows(&reader), rows(&core));

        assert_eq!(code, "SPARQL_UPDATE_BASE_STALE");
        assert_eq!(
            notes(&state, &log, &["first-note", "second-note"]).await,
            [true, false]
        );
    }

    /// A graph that another writer has changed after this update wrote it is not restored, and the
    /// refusal names it. A repeat of the request answers the same.
    // spec: MEDULLA-FEDERATED-QUERY-R749.3
    #[tokio::test]
    async fn a_refused_update_names_the_written_graph_another_writer_has_changed() {
        let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir = tempfile::tempdir().unwrap();
        let (state, context) = state_with_pointer(dir.path()).await;
        write_note(&state, &context, 2, "first-note").await;
        let backend = state.read().await.persistence.clone().unwrap();
        let redb = backend.as_redb().unwrap();
        let update = coordination(&state, &context, redb, ("parent-b", "comp-b"), 12);
        let text = guarded_with_note("v3", "second-note");
        let (saga, plan) = build_sparql_update_plan(&update, &text, GRAPH)
            .await
            .map_err(|r| r.error)
            .unwrap();
        let log = log_update(&plan).graph.clone();
        cut_before_pointer(&update, &plan).await;
        move_pointer(&state, 14).await;
        write_note(&state, &context, 13, "foreign-note").await;

        let (code, detail) = refusal_of(try_sparql_forward_commit(&update, &plan, saga).await);

        assert_eq!(code, "TRANSACTION_PARTIALLY_COMMITTED");
        assert!(detail.contains(&format!("'{log}'")), "{detail}");
        assert_eq!(
            notes(&state, &log, &["first-note", "second-note", "foreign-note"]).await,
            [true, true, true]
        );
        let repeated = run_coordinated_sparql_http_update(&update, &text, GRAPH).await;
        assert_eq!(repeated.error, Some(code));
        assert_eq!(repeated.error_detail, Some(detail));
    }

    /// A crash between two restores: the repeat restores the graph that is missing and leaves the one
    /// that is restored, which another writer has changed since.
    // spec: MEDULLA-FEDERATED-QUERY-R749.3
    #[tokio::test]
    async fn a_restore_that_was_cut_off_is_finished_and_not_repeated() {
        let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir = tempfile::tempdir().unwrap();
        let (state, context) = state_with_pointer(dir.path()).await;
        write_note_to(&state, &context, 2, ARCHIVE_IRI, "first-entry").await;
        write_note(&state, &context, 3, "first-note").await;
        let backend = state.read().await.persistence.clone().unwrap();
        let redb = backend.as_redb().unwrap();
        let update = coordination(&state, &context, redb, ("parent-b", "comp-b"), 12);
        let text = guarded_with_note("v3", "second-note").replace(
            "INSERT {",
            &format!(
                "INSERT {{ GRAPH <{ARCHIVE_IRI}> {{ <http://ex/e> <http://ex/says> \"second-entry\" }}"
            ),
        );
        let (saga, plan) = build_sparql_update_plan(&update, &text, GRAPH)
            .await
            .map_err(|r| r.error)
            .unwrap();
        cut_before_pointer(&update, &plan).await;
        move_pointer(&state, 14).await;
        let written: Vec<_> = plan.graphs.iter().filter(|g| g.graph != GRAPH).collect();
        let [archive, log] = written[..] else {
            panic!("the update writes two graphs before the pointer");
        };
        let version = written_version(&update, update.parent_id, &archive.graph)
            .await
            .map_err(|r| r.error)
            .unwrap();
        let first = SparqlRecoveryPlan {
            graphs: vec![archive.clone()],
            ..plan.clone()
        };
        assert!(apply_sparql_rollback(&update, &first, version)
            .await
            .map_err(|r| r.error)
            .unwrap());
        write_note_to(&state, &context, 13, ARCHIVE_IRI, "foreign-entry").await;

        let (code, _) = refusal_of(try_sparql_forward_commit(&update, &plan, saga).await);

        assert_eq!(code, "SPARQL_UPDATE_BASE_STALE");
        let entries = ["first-entry", "second-entry", "foreign-entry"];
        assert_eq!(
            notes(&state, &archive.graph, &entries).await,
            [true, false, true]
        );
        assert_eq!(
            notes(&state, &log.graph, &["first-note", "second-note"]).await,
            [true, false]
        );
    }

    /// The compensation of a failed commit does not touch a graph that was never written.
    // spec: MEDULLA-FEDERATED-QUERY-R749.3
    #[tokio::test]
    async fn a_compensated_update_leaves_the_graphs_it_did_not_write() {
        let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir = tempfile::tempdir().unwrap();
        let (state, context) = state_with_pointer(dir.path()).await;
        write_note(&state, &context, 2, "first-note").await;
        let backend = state.read().await.persistence.clone().unwrap();
        let redb = backend.as_redb().unwrap();
        let update = coordination(&state, &context, redb, ("parent-b", "comp-b"), 12);
        let text = guarded_with_note("v3", "second-note");
        let (_, plan) = build_sparql_update_plan(&update, &text, GRAPH)
            .await
            .map_err(|r| r.error)
            .unwrap();
        let log = log_update(&plan).graph.clone();
        // The marker that a failed forward commit leaves.
        let marker = SparqlRecoveryPlan {
            schema_version: 1,
            graphs: Vec::new(),
            counts: medulla_query_types::rdf_report::UpdateReport::default(),
            request_sha256: String::new(),
            sealed_for: None,
        };
        begin_sealed_sparql_saga(
            &update,
            &marker,
            update.compensation_id,
            SPARQL_COMPENSATION_EVENT,
            Some(medulla_types_contract::contract::Nonce::minted()),
        )
        .map_err(|r| r.error)
        .unwrap();
        write_note(&state, &context, 13, "foreign-note").await;

        let answer = run_coordinated_sparql_http_update(&update, &text, GRAPH).await;

        assert!(answer.error.is_some(), "{answer:?}");
        assert_eq!(
            notes(&state, &log, &["first-note", "second-note", "foreign-note"]).await,
            [true, false, true]
        );
    }
}
