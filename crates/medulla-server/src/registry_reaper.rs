//! Stale-lease reaper for the fleet server registry (CONCEPT:MEDULLA-KG.sharding.server-registry, W2.5).
//!
//! `Method::RegisterServer` (`dispatch.rs`) writes/renews a `:Server` node in
//! `__commons__` carrying a `lease_expires_at_ms` the SERVER computed from its
//! own clock. A fleet server that stops renewing — it crashed, was killed, or
//! lost connectivity — leaves a stale row behind forever unless something
//! expires it. This sweep is that something: periodically (the engine's
//! existing interval-task cadence, `main.rs`, alongside cold-offload/memcap/
//! budget-enforcer — NO new daemon) it finds every `:Server` node whose lease
//! has lapsed and durably removes it, emitting the SAME `RemoveNode` CDC event
//! a client's own `Method::RemoveNode` call would (feeding the incident brain
//! within one sweep interval of the lease actually expiring).
//!
//! ## Why this bypasses the client-facing gateway
//!
//! This is engine-internal system maintenance, not a client request — no
//! caller identity, no signed envelope. It follows the SAME precedent as the
//! cold-offload sweep and the tenant memory budget: it reads `ServerState`'s registry/persistence
//! directly rather than minting a synthetic signed `Request` and re-entering
//! `dispatch()`. Unlike those two (which only ever evict resident RAM for
//! data ALREADY durable — never a new durable write), reaping a lease is a
//! genuine new durable mutation, so this module reproduces the commit
//! ordering `server::mutation::commit_finalize` uses for a REAL `RemoveNode`
//! (apply in-memory, durably record, then CDC-emit) — reusing `RemoveNode`'s
//! ALREADY-correct `mutation_apply`/`cdc` classification byte-for-byte, just
//! DURABLE-FIRST: unlike the client gateway (which applies in-memory before
//! the durable record, tolerable there because a failed durable commit
//! surfaces as an error response the caller can retry), this sweep has no
//! caller to report a partial failure to, so it durably records FIRST and
//! only applies in-memory / emits CDC once that durably succeeds — a durable
//! failure leaves BOTH images (memory and disk) untouched, self-healing on
//! the next sweep instead of risking divergence.

#[cfg(feature = "streaming")]
use medulla_server_cdc::cdc::CdcStateExt;
use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_protocol_types::protocol::Method;
use medulla_server_api::state::ServerState;

/// Default sweep interval, seconds (`MEDULLA_SERVER_REGISTRY_REAP_SECS`
/// overrides). Short enough that even the minimum `RegisterServer.ttl_secs`
/// lease (1s) is reaped within a small, bounded number of sweeps — the cost is
/// one bounded scan of `__commons__`'s resident `:Server` nodes (never the
/// whole graph), so a short interval is cheap.
const DEFAULT_REAP_INTERVAL_SECS: u64 = 15;

/// How many damaged registrations one log line names.
const MAX_NAMED: usize = 20;

/// The configured positive sweep interval.
pub fn reap_interval_secs() -> u64 {
    medulla_server_api::state::positive_runtime_limit_from_env(
        "MEDULLA_SERVER_REGISTRY_REAP_SECS",
        DEFAULT_REAP_INTERVAL_SECS,
    )
}

/// One `:Server` node's lease state, decoded from its property blob.
fn is_expired_server_node(blob: &[u8], now_ms: u64) -> Option<bool> {
    let value = medulla_types::msgpack::decode_property_value(blob).ok()?;
    if value.get("node_type").and_then(|v| v.as_str()) != Some("Server") {
        return None; // not a fleet-registry row -- never a reap candidate
    }
    let lease_expires_at_ms = value.get("lease_expires_at_ms").and_then(|v| v.as_u64())?;
    Some(lease_expires_at_ms <= now_ms)
}

/// Sweep `__commons__` for `:Server` nodes whose lease has lapsed at/before
/// `now_ms`, durably removing each and emitting a `RemoveNode` CDC event.
/// Returns the number reaped. Best-effort + fail-safe by construction: a
/// non-`Server` node, or a `Server` row with no/unparseable lease field (e.g.
/// hand-corrupted by an operator), is never touched here — repairing a
/// malformed row is the au reconciler's job, not this sweep's. A durable
/// write failure for one node is logged and skipped; the next sweep retries.
pub async fn reap_expired_servers(state: &Arc<RwLock<ServerState>>, now_ms: u64) -> u64 {
    let (core, backend) = {
        let s = state.read().await;
        let Some(entry) = s.registry.get("__commons__") else {
            return 0;
        };
        (entry.core.clone(), s.persistence.clone())
    };
    report_damaged(&core);
    let Some(backend) = backend else {
        return 0; // no durable backend attached -- nothing to reap durably
    };

    let candidates: Vec<String> = core
        .get_nodes()
        .into_iter()
        .filter_map(|(node_id, _)| {
            if !node_id.starts_with("srv:") {
                return None;
            }
            let blob = core.get_node_properties(&node_id)?;
            is_expired_server_node(&blob, now_ms)
                .unwrap_or(false)
                .then_some(node_id)
        })
        .collect();
    if candidates.is_empty() {
        return 0;
    }

    #[cfg(feature = "streaming")]
    let hub = { state.read().await.cdc_hub().cloned() };
    let fname = medulla_kernel::persist::sanitize("__commons__");
    let mut reaped = 0u64;
    for node_id in candidates {
        // Serialize against a concurrent RegisterServer renewal of the SAME node
        // (the same per-graph lane every routed mutation takes) and re-check
        // under the lock: a heartbeat may have renewed the lease since the scan.
        let _guard =
            medulla_server_request_context::routed_write_coalescer::lock_graph("__commons__").await;
        let still_expired = core
            .get_node_properties(&node_id)
            .and_then(|blob| is_expired_server_node(&blob, now_ms))
            .unwrap_or(false);
        if !still_expired {
            continue;
        }

        let method = Method::RemoveNode {
            node_id: node_id.clone(),
        };
        #[cfg(feature = "streaming")]
        let pre = medulla_server_cdc::cdc::capture_before(&core, &method);

        // Durable-first (see module docs): only touch the in-memory core / emit
        // CDC once the durable record is confirmed.
        match remove_durably(&backend, &fname, &core, &method, now_ms).await {
            Ok(()) => {
                core.remove_node(node_id.clone());
                medulla_server_batch_compile::batch_compile::compile::publish_committed_version(
                    &backend, &fname, &core,
                )
                .await;
                #[cfg(feature = "streaming")]
                if let Some(hub) = &hub {
                    medulla_server_cdc::cdc::emit_for_method(
                        hub,
                        &core,
                        "__commons__",
                        &method,
                        pre,
                    );
                }
                reaped += 1;
                tracing::info!(
                    node_id = %node_id,
                    "stale-lease reaper expired fleet server registration (CONCEPT:MEDULLA-KG.sharding.server-registry, W2.5)"
                );
            }
            Err(error) => {
                tracing::warn!(
                    node_id = %node_id,
                    %error,
                    "stale-lease reaper failed to durably expire fleet server registration; retrying next sweep"
                );
            }
        }
    }
    reaped
}

/// The id of the batch that removes `method`'s node at graph version `version`: a server that
/// registers again and expires again is another removal.
fn removal_id(method: &Method, version: u64) -> String {
    let node = match method {
        Method::RemoveNode { node_id } => node_id.as_str(),
        _ => "",
    };
    medulla_server_batch_compile::batch_compile::digest::opaque_coordinator_key(
        "expired-server",
        "__commons__",
        &format!("{version}:{node}"),
    )
}

/// Commit the removal as a batch of its own, so it wakes the projections like any other write
/// (MEDULLA-INCREMENTAL-VIEWS-R018.6). The caller holds the lane of the graph.
async fn remove_durably(
    backend: &Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>,
    fname: &str,
    core: &medulla_graph_core::graph::GraphCore,
    method: &Method,
    now_ms: u64,
) -> Result<(), String> {
    use medulla_server_batch_compile::batch_compile::compile::{
        authoritative_graph_version, compile_methods, CompileBatch,
    };
    let version = authoritative_graph_version(backend, fname, core).await?;
    let id = removal_id(method, version);
    let principal =
        medulla_server_request_identity::raft_authority::RaftMutationContext::internal_principal_fingerprint();
    let batch = compile_methods(
        CompileBatch {
            status_writer: medulla_types::edit_machine::StatusWriter::Caller,
            batch_id: &id,
            request_id: 0,
            attempt_nonce: None,
            principal: Some(&principal),
            tenant: medulla_mutation_types::mutation_scope::RESERVED_SYSTEM_TENANT,
            graph: "__commons__",
            placement_epoch: 0,
            idempotency_key: &id,
            expected_graph_version: Some(version),
            fencing_token: None,
            created_at_ms: now_ms,
            default_surface: medulla_mutation_types::mutation_scope::MutationSurface::Graph,
            authoritative_state: None,
        },
        vec![method.clone()],
    )?;
    backend
        .commit_mutation_batch(fname, &batch, None, now_ms)
        .await
        .map(|_| ())
}

/// Count the registrations that cannot be read, and name them in the log when the set of them
/// changes. They stay stored: the next registration of the same server replaces one.
fn report_damaged(core: &medulla_graph_core::graph::GraphCore) {
    static NAMED: parking_lot::Mutex<Vec<String>> = parking_lot::Mutex::new(Vec::new());
    let damaged = damaged_registrations(core);
    medulla_kernel::metrics::process().set_damaged_registrations(damaged.len());
    let mut named = NAMED.lock();
    if *named == damaged {
        return;
    }
    if !damaged.is_empty() {
        tracing::warn!(
            count = damaged.len(),
            servers = ?&damaged[..damaged.len().min(MAX_NAMED)],
            "stored server registrations cannot be read, so the list of servers leaves them out; \
             a new registration of the server replaces its row"
        );
    }
    *named = damaged;
}

/// The names of the registrations that cannot be read, in order.
fn damaged_registrations(core: &medulla_graph_core::graph::GraphCore) -> Vec<String> {
    let mut names: Vec<String> = core
        .get_nodes()
        .into_iter()
        .filter_map(|(node_id, _)| {
            let name = node_id.strip_prefix("srv:")?;
            let blob = core.get_node_properties(&node_id)?;
            medulla_server_consensus::dispatch::consensus::registration_is_damaged(&node_id, &blob)
                .then(|| name.to_owned())
        })
        .collect();
    names.sort_unstable();
    names
}

// The whole suite exercises DURABLE reap behavior against a real `RedbBackend`
// (`redb_state` below), so — like every other `ServerState`-constructing test
// module in this crate — it only builds under the `redb` feature. Individual
// tests that additionally assert on the CDC feed are further gated on
// `streaming` (see `#[cfg(feature = "streaming")]` on those fns and on the
// `cdc` field of the `redb_state` literal).
#[cfg(all(test, feature = "redb"))]
mod tests {
    use super::*;
    use medulla_protocol_types::protocol::Request;
    use medulla_server_authentication::auth::build_shared_test_request;
    use medulla_server_authentication::auth::dispatch_test_on_heap as dispatch_on_heap;

    const SECRET: &str = "registry-reaper-test";
    const TEST_AGENT: &str = "unit-test-agent";

    async fn redb_state(dir_s: &str) -> Arc<RwLock<ServerState>> {
        let state = medulla_persistence::test_redb_state(
            SECRET,
            dir_s,
            ServerState::test_isolation(TEST_AGENT),
            64,
        )
        .await;
        crate::seams_install::install_seams_on(&state).await;
        state
    }

    fn req(id: u64, graph: &str, method: Method) -> Request {
        build_shared_test_request(SECRET, id, graph, TEST_AGENT, method)
    }

    async fn register(state: &Arc<RwLock<ServerState>>, id: u64, name: &str, ttl_secs: u64) {
        let r = dispatch_on_heap(
            state,
            req(
                id,
                "__commons__",
                Method::RegisterServer {
                    name: name.to_string(),
                    url: "mcp-ref://deadbeef".to_string(),
                    resources_json: String::new(),
                    ttl_secs,
                    transport: Default::default(),
                    desired: Default::default(),
                },
            ),
        )
        .await;
        assert!(r.error.is_none(), "register {name}: {:?}", r.error);
    }

    /// A registration that cannot be read is counted and named, an expired or foreign row is not,
    /// and the next registration of the server replaces it.
    // spec: MEDULLA-TYPED-PACKS-R041.4
    #[tokio::test(flavor = "multi_thread")]
    async fn a_damaged_registration_is_named_until_it_is_replaced() {
        let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir = tempfile::tempdir().unwrap();
        let state = redb_state(&dir.path().to_string_lossy()).await;
        register(&state, 1, "expired", 1).await;
        register(&state, 2, "broken", 3_600).await;
        let core = {
            let s = state.read().await;
            s.registry.get("__commons__").unwrap().core.clone()
        };
        assert_eq!(damaged_registrations(&core), Vec::<String>::new());
        let packed = |value| rmp_serde::to_vec_named(&value).unwrap();
        let rows = [
            ("srv:broken", vec![0xc1]),
            (
                "srv:no-lease",
                packed(serde_json::json!({"node_type": "Server", "name": "no-lease"})),
            ),
            ("srv:note", packed(serde_json::json!({"node_type": "Note"}))),
        ];
        for (id, blob) in rows {
            core.add_node(id.to_string(), blob);
        }
        let far = medulla_server_api::txn::now_ms() + 10_000;
        assert_eq!(reap_expired_servers(&state, far).await, 1);
        assert_eq!(damaged_registrations(&core), ["broken", "no-lease"]);
        let metrics = medulla_kernel::metrics::process().render();
        assert!(
            metrics.contains("medulla_damaged_server_registrations 2"),
            "{metrics}"
        );

        register(&state, 3, "broken", 3_600).await;
        let core = {
            let s = state.read().await;
            s.registry.get("__commons__").unwrap().core.clone()
        };
        assert_eq!(damaged_registrations(&core), ["no-lease"]);
    }

    /// What was derived from a registration goes stale when it expires: the removal is a batch
    /// with the wake-up of the projections, and the graph stands at the version it made.
    // spec: MEDULLA-INCREMENTAL-VIEWS-R018.6
    #[tokio::test(flavor = "multi_thread")]
    async fn an_expired_registration_wakes_the_projections() {
        let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir = tempfile::tempdir().unwrap();
        let state = redb_state(&dir.path().to_string_lossy()).await;
        register(&state, 1, "expired", 1).await;
        let (core, backend) = {
            let s = state.read().await;
            let core = s.registry.get("__commons__").unwrap().core.clone();
            (core, s.persistence.clone().unwrap())
        };
        let before = core.version();
        let far = medulla_server_api::txn::now_ms() + 10_000;
        assert_eq!(reap_expired_servers(&state, far).await, 1);
        assert_eq!(core.version(), before + 1);

        let removal = Method::RemoveNode {
            node_id: "srv:expired".into(),
        };
        let fname = medulla_kernel::persist::sanitize("__commons__");
        let stored = backend
            .read_mutation_batch(&fname, &removal_id(&removal, before))
            .await
            .unwrap()
            .expect("the removal is a batch");
        use medulla_protocol_types::mutation_batch::{
            identity_normalized_operations, PROJECTION_TOPIC,
        };
        let operations = identity_normalized_operations(&stored.batch.operations).unwrap();
        let wakeup =
            medulla_kernel::projection_wakeup::projection_payload_for_operations(&operations);
        assert_eq!(stored.batch.outbox[0].topic, PROJECTION_TOPIC);
        assert_eq!(stored.batch.outbox[0].payload, wakeup.unwrap());
        // Nothing is left to expire.
        assert_eq!(reap_expired_servers(&state, far).await, 0);
    }

    /// A registration whose lease has NOT lapsed is left untouched.
    #[tokio::test(flavor = "multi_thread")]
    async fn live_lease_is_not_reaped() {
        // Reads the ambient encryption env at its durable open, so the env must hold
        // still for this whole body. READ guard: it excludes only a key MUTATOR, never
        // another opener. See `medulla_kernel::crypto::acquire_test_env_read_lock`'s doc.
        let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir = std::env::temp_dir().join(format!("medulla-reaper-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dir_s = dir.to_string_lossy().to_string();
        let state = redb_state(&dir_s).await;

        register(&state, 1, "alive-server", 3_600).await;

        let now_ms = medulla_server_api::txn::now_ms();
        let reaped = reap_expired_servers(&state, now_ms).await;
        assert_eq!(reaped, 0, "a live lease must never be reaped");

        let core = {
            let s = state.read().await;
            s.registry.get("__commons__").unwrap().core.clone()
        };
        assert!(
            core.get_node_properties("srv:alive-server").is_some(),
            "the node must still exist"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A registration whose TTL has elapsed is durably removed and a CDC
    /// `RemoveNode` event is observable on `__commons__`'s feed -- the
    /// acceptance-criteria proof for "killing one surfaces a lease-expiry CDC
    /// event within TTL".
    #[cfg(feature = "streaming")]
    #[tokio::test(flavor = "multi_thread")]
    async fn expired_lease_is_reaped_and_emits_cdc() {
        // Reads the ambient encryption env at its durable open, so the env must hold
        // still for this whole body. READ guard: it excludes only a key MUTATOR, never
        // another opener. See `medulla_kernel::crypto::acquire_test_env_read_lock`'s doc.
        let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir =
            std::env::temp_dir().join(format!("medulla-reaper-expired-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dir_s = dir.to_string_lossy().to_string();
        let state = redb_state(&dir_s).await;

        // The minimum allowed TTL (1s) -- register, then sweep at the injected
        // lease boundary.
        register(&state, 1, "dead-server", 1).await;
        // `register()` only returns after the translated AddNode has received its
        // durable commit acknowledgement. Read the persisted lease boundary and
        // inject that exact value into the sweep; the fixture never waits for, or
        // pads, a wall-clock interval.
        let lease_expires_at_ms = {
            let s = state.read().await;
            s.registry
                .get("__commons__")
                .and_then(|entry| entry.core.get_node_properties("srv:dead-server"))
                .and_then(|blob| medulla_types::msgpack::decode_property_value(&blob).ok())
                .and_then(|value| value.get("lease_expires_at_ms").and_then(|v| v.as_u64()))
                .expect("registration must persist its lease boundary")
        };
        let cdc_seq_before = {
            let s = state.read().await;
            s.cdc_hub().unwrap().head_seq("__commons__")
        };

        // The reaper's `now_ms` is an injected clock value. At the exact lease
        // boundary `is_expired_server_node` must classify the row as expired.
        let reaped = reap_expired_servers(&state, lease_expires_at_ms).await;
        assert_eq!(reaped, 1, "the single expired registration must be reaped");

        let core = {
            let s = state.read().await;
            s.registry.get("__commons__").unwrap().core.clone()
        };
        assert!(
            core.get_node_properties("srv:dead-server").is_none(),
            "the expired node must be durably removed"
        );

        // CDC proof: a RemoveNode event landed on __commons__'s feed after the sweep.
        let events = {
            let s = state.read().await;
            s.cdc_hub()
                .unwrap()
                .read("__commons__", cdc_seq_before, 0)
                .events
        };
        assert!(
            events.iter().any(|e| e.node_id == "srv:dead-server"
                && e.kind == medulla_query_types::wire::CdcKind::RemoveNode),
            "a RemoveNode CDC event for the expired server must be observable: {events:?}"
        );

        // Durability proof: the AUTHORITATIVE durable backend (not the in-memory
        // core) confirms the row is gone on disk too -- read directly off the
        // live backend (the same `durable_node_presence` check eviction
        // relies on), rather than a full
        // process-level close+reopen (which races the writer thread's own
        // async shutdown outside this single-threaded test's control).
        let backend = { state.read().await.persistence.clone().unwrap() };
        let presence = backend
            .durable_node_presence(
                &medulla_kernel::persist::sanitize("__commons__"),
                &["srv:dead-server".to_string()],
            )
            .expect("presence check");
        assert_eq!(
            presence,
            vec![false],
            "the durable removal must be confirmed by the authoritative backend"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A `:Server` row whose lease has lapsed but that was ALSO just renewed
    /// (a heartbeat racing the sweep's own decision) survives -- the guard's
    /// re-check under the per-graph lock, not the initial scan, is
    /// authoritative.
    #[tokio::test(flavor = "multi_thread")]
    async fn renewal_racing_the_sweep_is_not_reaped() {
        // Reads the ambient encryption env at its durable open, so the env must hold
        // still for this whole body. READ guard: it excludes only a key MUTATOR, never
        // another opener. See `medulla_kernel::crypto::acquire_test_env_read_lock`'s doc.
        let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir = std::env::temp_dir().join(format!("medulla-reaper-race-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dir_s = dir.to_string_lossy().to_string();
        let state = redb_state(&dir_s).await;

        register(&state, 1, "racy-server", 1).await;
        // Renew BEFORE the sweep runs (simulates a heartbeat landing first) --
        // this call rewrites `lease_expires_at_ms` off the SAME "now".
        register(&state, 2, "racy-server", 3_600).await;

        let now_ms = medulla_server_api::txn::now_ms() + 2_000;
        let reaped = reap_expired_servers(&state, now_ms).await;
        assert_eq!(reaped, 0, "the renewed lease must not be reaped");

        let core = {
            let s = state.read().await;
            s.registry.get("__commons__").unwrap().core.clone()
        };
        assert!(core.get_node_properties("srv:racy-server").is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hand-corrupted `:Server` row (missing/invalid `lease_expires_at_ms`)
    /// is left untouched by the reaper -- repairing it is the au reconciler's
    /// job, never a false reap.
    #[tokio::test(flavor = "multi_thread")]
    async fn malformed_lease_field_is_never_reaped() {
        // Reads the ambient encryption env at its durable open, so the env must hold
        // still for this whole body. READ guard: it excludes only a key MUTATOR, never
        // another opener. See `medulla_kernel::crypto::acquire_test_env_read_lock`'s doc.
        let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir =
            std::env::temp_dir().join(format!("medulla-reaper-malformed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dir_s = dir.to_string_lossy().to_string();
        let state = redb_state(&dir_s).await;

        let r = dispatch_on_heap(
            &state,
            req(
                1,
                "__commons__",
                Method::AddNode {
                    node_id: "srv:hand-broken".to_string(),
                    properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({
                        "node_type": "Server",
                        "name": "hand-broken",
                        // lease_expires_at_ms deliberately absent (operator wiped it).
                    }))
                    .unwrap(),
                },
            ),
        )
        .await;
        assert!(r.error.is_none());

        let now_ms = medulla_server_api::txn::now_ms() + 1_000;
        let reaped = reap_expired_servers(&state, now_ms).await;
        assert_eq!(reaped, 0, "a malformed lease row must never be reaped");

        let core = {
            let s = state.read().await;
            s.registry.get("__commons__").unwrap().core.clone()
        };
        assert!(core.get_node_properties("srv:hand-broken").is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Acceptance-criteria proof (W2.5): "several simulated servers register +
    /// heartbeat; killing one surfaces a lease-expiry CDC event within TTL" --
    /// multiple INDEPENDENT servers (no shared identity, no au/graph-os
    /// config-sync involved) register directly against the engine; letting
    /// exactly one server's lease lapse (simulating it being killed and never
    /// heartbeating again) reaps ONLY that one, leaves the still-heartbeating
    /// others live, and the CDC event is scoped to the dead server's node id.
    #[cfg(feature = "streaming")]
    #[tokio::test(flavor = "multi_thread")]
    async fn multiple_independent_servers_one_kill_reaps_only_that_one() {
        // Reads the ambient encryption env at its durable open, so the env must hold
        // still for this whole body. READ guard: it excludes only a key MUTATOR, never
        // another opener. See `medulla_kernel::crypto::acquire_test_env_read_lock`'s doc.
        let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir = std::env::temp_dir().join(format!("medulla-reaper-multi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dir_s = dir.to_string_lossy().to_string();
        let state = redb_state(&dir_s).await;

        // Three independent fleet servers self-register, each with its own
        // name/TTL -- exactly as `mcp/server_factory.py`'s lifespan wires every
        // server to do, with ZERO shared coordination between them.
        register(&state, 1, "graph-os", 3_600).await;
        register(&state, 2, "portainer-agent-mcp", 3_600).await;
        register(&state, 3, "about-to-die-mcp", 1).await; // the one that gets "killed"

        let cdc_seq_before = {
            let s = state.read().await;
            s.cdc_hub().unwrap().head_seq("__commons__")
        };

        // "about-to-die-mcp" is killed -- it never renews. The other two keep
        // heartbeating well inside their TTL (unaffected by the sweep below).
        let now_ms = medulla_server_api::txn::now_ms() + 2_000;
        let reaped = reap_expired_servers(&state, now_ms).await;
        assert_eq!(reaped, 1, "exactly the one dead server must be reaped");

        let core = {
            let s = state.read().await;
            s.registry.get("__commons__").unwrap().core.clone()
        };
        assert!(
            core.get_node_properties("srv:graph-os").is_some(),
            "a live, unrelated server must survive another server's expiry"
        );
        assert!(
            core.get_node_properties("srv:portainer-agent-mcp")
                .is_some(),
            "a live, unrelated server must survive another server's expiry"
        );
        assert!(
            core.get_node_properties("srv:about-to-die-mcp").is_none(),
            "the killed server must be gone"
        );

        // The CDC event is scoped to EXACTLY the dead server -- the incident
        // brain learns which server died, not merely that a reap happened.
        let events = {
            let s = state.read().await;
            s.cdc_hub()
                .unwrap()
                .read("__commons__", cdc_seq_before, 0)
                .events
        };
        let removed: Vec<&str> = events
            .iter()
            .filter(|e| e.kind == medulla_query_types::wire::CdcKind::RemoveNode)
            .map(|e| e.node_id.as_str())
            .collect();
        assert_eq!(
            removed,
            vec!["srv:about-to-die-mcp"],
            "exactly one RemoveNode event, for the killed server only: {events:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Acceptance-criteria proof (W2.5): "the reconciler repairs a hand-broken
    /// registry entry." `RegisterServer` is the SAME idempotent-upsert RPC
    /// both a self-registering server's heartbeat AND au's
    /// `_reconcile_server_registration` call — this proves calling it again
    /// for a name whose row was hand-corrupted (wrong url, stale/molested
    /// fields, as an operator directly poking the graph might do) fully
    /// restores a correct row, not a partial merge of old-broken +
    /// new-correct fields.
    #[tokio::test(flavor = "multi_thread")]
    async fn register_server_repairs_a_hand_broken_entry() {
        // Reads the ambient encryption env at its durable open, so the env must hold
        // still for this whole body. READ guard: it excludes only a key MUTATOR, never
        // another opener. See `medulla_kernel::crypto::acquire_test_env_read_lock`'s doc.
        let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let dir =
            std::env::temp_dir().join(format!("medulla-reaper-repair-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dir_s = dir.to_string_lossy().to_string();
        let state = redb_state(&dir_s).await;

        // A legitimate registration first ...
        register(&state, 1, "graph-os", 3_600).await;

        // ... then an operator (or a bug) hand-corrupts the row directly: wrong
        // url, a garbage lease far in the past, and a bogus extra field.
        let r = dispatch_on_heap(
            &state,
            req(
                2,
                "__commons__",
                Method::CompareAndSetNodeFields {
                    node_id: "srv:graph-os".to_string(),
                    conditions_msgpack: rmp_serde::to_vec_named(&serde_json::json!({})).unwrap(),
                    updates_msgpack: rmp_serde::to_vec_named(&serde_json::json!({
                        "url": "http://hand-edited-wrong-endpoint.invalid",
                        "lease_expires_at_ms": 1u64,
                        "hand_broken_marker": "should not survive repair",
                    }))
                    .unwrap(),
                },
            ),
        )
        .await;
        assert!(r.error.is_none(), "corrupt the row: {:?}", r.error);
        let broken = {
            let s = state.read().await;
            s.registry
                .get("__commons__")
                .unwrap()
                .core
                .get_node_properties("srv:graph-os")
                .and_then(|blob| medulla_types::msgpack::decode_property_value(&blob).ok())
                .expect("broken row exists")
        };
        assert_eq!(
            broken.get("url").and_then(|v| v.as_str()),
            Some("http://hand-edited-wrong-endpoint.invalid")
        );

        // The reconciler repairs it -- a plain re-`register()` call, exactly
        // what `_reconcile_server_registration` (au) issues.
        register(&state, 3, "graph-os", 3_600).await;

        let repaired = {
            let s = state.read().await;
            s.registry
                .get("__commons__")
                .unwrap()
                .core
                .get_node_properties("srv:graph-os")
                .and_then(|blob| medulla_types::msgpack::decode_property_value(&blob).ok())
                .expect("repaired row exists")
        };
        assert_eq!(
            repaired.get("url").and_then(|v| v.as_str()),
            Some("mcp-ref://deadbeef"),
            "the corrupted url must be fully overwritten, not merged"
        );
        // The registry writes its own fields and no other (MEDULLA-TYPED-PACKS-R072.102): a field
        // that `System` put on the row stays on it and is no part of the registration that is served.
        assert_eq!(
            repaired.get("hand_broken_marker"),
            broken.get("hand_broken_marker")
        );
        let listed = dispatch_on_heap(
            &state,
            req(
                4,
                "__commons__",
                Method::ListRegisteredServers {
                    request: medulla_protocol_contracts::result_contract::cluster::RegisteredServerListRequest {
                        limit: None,
                        cursor: None,
                    },
                },
            ),
        )
        .await;
        assert!(listed.error.is_none(), "{:?}", listed.error);
        let Some(medulla_protocol_contracts::support_04::ResultPayload::Raw(listed)) =
            listed.result
        else {
            panic!("the registry answers a page: {:?}", listed.result);
        };
        let listed = medulla_types::msgpack::decode_property_value(&listed)
            .unwrap()
            .to_string();
        assert!(listed.contains("mcp-ref://deadbeef"), "{listed}");
        assert!(!listed.contains("hand_broken_marker"), "{listed}");
        assert!(!listed.contains("hand-edited-wrong-endpoint"), "{listed}");
        let lease_expires_at_ms = repaired
            .get("lease_expires_at_ms")
            .and_then(|v| v.as_u64())
            .expect("lease field present");
        assert!(
            lease_expires_at_ms > medulla_server_api::txn::now_ms(),
            "the repaired lease must be live again, not the hand-corrupted past timestamp"
        );

        // And the repaired row is no longer a reap candidate.
        let now_ms = medulla_server_api::txn::now_ms();
        let reaped = reap_expired_servers(&state, now_ms).await;
        assert_eq!(reaped, 0, "a freshly-repaired row must not be reaped");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
