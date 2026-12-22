//! Safe eviction and durable read-through through the served `EvictLRU` and
//! `GetNodeProperties` methods over a redb-backed `ServerState`
//! (MEDULLA-DURABLE-KERNEL-R086.2, R086.3, R086.5, R086.6, R086.8, R086.9).

#![cfg(feature = "redb")]

use crate::common;
use crate::test_support;

use std::sync::Arc;

use medulla_graph_durable_tier::read_through::NodeReadOutcome;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_server_api::api::persistence::PersistenceBackend;

const SECRET: &str = "safe-eviction-read-through-secret";
const KEY: &str = "safe-eviction-read-through-encryption-key";
const GRAPH: &str = "safeevict";
const OTHER: &str = "safeevictother";

/// One engine at a time in this binary, so the journeys do not contend for the host's cores.
/// `parking_lot` does not poison, so one failed journey does not fail the rest.
fn serial() -> parking_lot::MutexGuard<'static, ()> {
    static SERIAL: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    SERIAL.lock()
}

async fn durable(
    prefix: &str,
    graph: &str,
) -> (
    std::path::PathBuf,
    test_support::SharedPersistence,
    test_support::SharedState,
) {
    test_support::durable_graph_state(SECRET, KEY, prefix, common::current_isolation(), graph).await
}

async fn attach_read_through(
    state: &test_support::SharedState,
    backend: &test_support::SharedPersistence,
) {
    test_support::install_read_through(state, backend.clone()).await;
}

/// Whether `graph` is in memory.
async fn resident(state: &test_support::SharedState, graph: &str) -> bool {
    state.read().await.registry.is_resident(graph)
}

fn core(
    state: &test_support::SharedState,
    graph: &str,
) -> Arc<medulla_graph_core::graph::GraphCore> {
    state
        .try_read()
        .unwrap()
        .registry
        .get(graph)
        .unwrap()
        .core
        .clone()
}

async fn add(
    state: &test_support::SharedState,
    id: u64,
    graph: &str,
    node: &str,
    value: serde_json::Value,
) {
    test_support::call_ok(
        state,
        SECRET,
        id,
        graph,
        Method::AddNode {
            node_id: node.to_string(),
            properties_msgpack: test_support::json_bytes(value),
        },
    )
    .await;
}

async fn evict(
    state: &test_support::SharedState,
    id: u64,
    graph: &str,
    max_nodes: usize,
) -> Response {
    test_support::call_ok(state, SECRET, id, graph, Method::EvictLRU { max_nodes }).await
}

fn evicted_count(response: &Response) -> u64 {
    match &response.result {
        Some(ResultPayload::Json(value)) => value.as_u64().expect("count"),
        other => panic!("expected an eviction count, got {other:?}"),
    }
}

async fn get(state: &test_support::SharedState, id: u64, graph: &str, node: &str) -> Response {
    test_support::dispatch(
        state,
        test_support::request(
            SECRET,
            id,
            graph,
            Method::GetNodeProperties {
                node_id: node.to_string(),
            },
        ),
    )
    .await
}

fn props(response: &Response) -> Option<Vec<u8>> {
    assert!(
        response.error.is_none(),
        "read failed: {:?}",
        response.error
    );
    match &response.result {
        Some(ResultPayload::Raw(bytes)) => Some(bytes.clone()),
        Some(ResultPayload::Json(serde_json::Value::Null)) => None,
        other => panic!("unexpected read result {other:?}"),
    }
}

async fn close(
    dir: std::path::PathBuf,
    backend: test_support::SharedPersistence,
    state: test_support::SharedState,
) {
    backend.shutdown();
    state.write().await.persistence = None;
    drop(state);
    let _ = std::fs::remove_dir_all(dir);
}

// spec: MEDULLA-DURABLE-KERNEL-R086.2
#[test]
fn selected_residents_leave_durable_rows_unchanged() {
    let _serial = serial();
    test_support::on_engine(selected_residents_body);
}

async fn selected_residents_body() {
    let (dir, backend, state) = durable("medulla-evict-durable", GRAPH).await;
    attach_read_through(&state, &backend).await;
    let ids: Vec<String> = (0..8).map(|i| format!("n{i}")).collect();
    for (i, node) in ids.iter().enumerate() {
        add(
            &state,
            10 + i as u64,
            GRAPH,
            node,
            serde_json::json!({"type": "Row", "i": i}),
        )
        .await;
    }
    let fname = medulla_kernel::persist::sanitize(GRAPH);
    let mut before = Vec::new();
    for node in &ids {
        before.push(backend.read_node(&fname, node).await.expect("durable read"));
    }
    assert!(before.iter().all(Option::is_some), "every row is durable");
    let version = core(&state, GRAPH).version();

    let response = evict(&state, 30, GRAPH, 3).await;
    assert_eq!(evicted_count(&response), 8, "the graph leaves whole");
    assert!(response.error_detail.is_none(), "the store has every row");
    assert!(!resident(&state, GRAPH).await);

    let mut after = Vec::new();
    for node in &ids {
        after.push(backend.read_node(&fname, node).await.expect("durable read"));
    }
    assert_eq!(before, after, "eviction leaves the durable rows unchanged");
    assert!(props(&get(&state, 31, GRAPH, "n0").await).is_some());
    let reopened = core(&state, GRAPH);
    assert_eq!(reopened.node_count(), 8, "it is loaded again whole");
    assert_eq!(reopened.version(), version, "and at the same version");
    drop(reopened);
    let small = evict(&state, 32, GRAPH, 8).await;
    assert_eq!(evicted_count(&small), 0, "a graph within the cap stays");
    assert!(small.error_detail.is_none() && resident(&state, GRAPH).await);
    close(dir, backend, state).await;
}

// spec: MEDULLA-DURABLE-KERNEL-R086.3
#[test]
fn evicted_blob_reads_without_resident_growth() {
    let _serial = serial();
    test_support::on_engine(evicted_blob_reads_body);
}

async fn evicted_blob_reads_body() {
    let (dir, backend, state) = durable("medulla-evict-readthrough", GRAPH).await;
    attach_read_through(&state, &backend).await;
    let ids: Vec<String> = (0..101).map(|i| format!("r{i:03}")).collect();
    for (i, node) in ids.iter().enumerate() {
        add(
            &state,
            100 + i as u64,
            GRAPH,
            node,
            serde_json::json!({"type": "Row", "i": i}),
        )
        .await;
    }
    let mut served = Vec::new();
    for (i, node) in ids.iter().enumerate() {
        served.push(props(&get(&state, 300 + i as u64, GRAPH, node).await));
    }
    // Memory without these rows, as while a graph is still being loaded.
    core(&state, GRAPH).evict_resident_nodes(&ids[1..]);
    let resident = core(&state, GRAPH).node_count();
    assert_eq!(resident, 1);

    for (i, node) in ids.iter().enumerate() {
        let read = props(&get(&state, 600 + i as u64, GRAPH, node).await);
        assert_eq!(
            read, served[i],
            "evicted node {node} reads its durable bytes"
        );
    }
    assert_eq!(
        core(&state, GRAPH).node_count(),
        resident,
        "reads never repopulate RAM"
    );

    #[derive(Debug)]
    struct Down;
    impl medulla_graph_durable_tier::read_through::ReadThrough for Down {
        fn read_node_blob(&self, _node_id: &str) -> NodeReadOutcome {
            NodeReadOutcome::Unavailable("injected durable fault".to_string())
        }
    }
    core(&state, GRAPH).set_read_through(Arc::new(Down));
    let refused = get(&state, 900, GRAPH, &ids[1]).await;
    assert_eq!(refused.error.as_deref(), Some("DURABLE_READ_UNAVAILABLE"));
    assert!(
        refused.result.is_none(),
        "a durable fault never answers empty"
    );
    close(dir, backend, state).await;
}

// spec: MEDULLA-DURABLE-KERNEL-R086.5
#[test]
fn served_evicted_reads_preserve_scope() {
    let _serial = serial();
    test_support::on_engine(served_scope_body);
}

async fn served_scope_body() {
    let (dir, backend, state) = durable("medulla-evict-scope", GRAPH).await;
    test_support::call_ok(
        &state,
        SECRET,
        2,
        OTHER,
        Method::CreateGraph {
            graph_name: OTHER.to_string(),
            graph_type: medulla_protocol_types_result_contract::support_04::GraphType::Global,
        },
    )
    .await;
    attach_read_through(&state, &backend).await;
    add(
        &state,
        10,
        GRAPH,
        "shared",
        serde_json::json!({"type": "Row", "graph": "one"}),
    )
    .await;
    add(
        &state,
        11,
        OTHER,
        "shared",
        serde_json::json!({"type": "Row", "graph": "two"}),
    )
    .await;
    add(
        &state,
        12,
        GRAPH,
        "hidden",
        serde_json::json!({"type": "Row", "_visibility": "private", "_owner": "someone-else"}),
    )
    .await;
    add(
        &state,
        13,
        GRAPH,
        "keep",
        serde_json::json!({"type": "Row"}),
    )
    .await;
    add(
        &state,
        14,
        OTHER,
        "keep",
        serde_json::json!({"type": "Row"}),
    )
    .await;

    let one = props(&get(&state, 20, GRAPH, "shared").await);
    let two = props(&get(&state, 21, OTHER, "shared").await);
    let hidden_before = props(&get(&state, 22, GRAPH, "hidden").await);
    let absent = props(&get(&state, 23, GRAPH, "never-written").await);
    assert_ne!(one, two, "equal ids hold distinct rows per graph");

    evict(&state, 30, GRAPH, 1).await;
    evict(&state, 31, OTHER, 1).await;
    assert!(!resident(&state, GRAPH).await && !resident(&state, OTHER).await);

    assert_eq!(props(&get(&state, 40, GRAPH, "shared").await), one);
    assert_eq!(props(&get(&state, 41, OTHER, "shared").await), two);
    let hidden_after = props(&get(&state, 42, GRAPH, "hidden").await);
    assert_eq!(
        hidden_after, hidden_before,
        "the fallback re-checks row visibility"
    );
    if hidden_before.is_none() {
        assert_eq!(
            hidden_after, absent,
            "a hidden row answers like an absent row"
        );
    }
    close(dir, backend, state).await;
}

/// A persistence tier whose presence answer is a chosen fault; every other
/// method keeps the trait's fail-closed default.
struct PresenceFault(fn(usize) -> Result<Vec<bool>, String>);

#[async_trait::async_trait]
impl PersistenceBackend for PresenceFault {
    async fn load_all(&self, _state: &test_support::SharedState) -> Result<usize, String> {
        Ok(0)
    }

    async fn record_durable(
        &self,
        _graph_fname: &str,
        _method: &medulla_protocol_types::protocol::Method,
    ) -> Result<(), String> {
        Ok(())
    }

    /// The version of the graph in memory, so only the presence answer decides.
    async fn read_mutation_graph_version(&self, _graph_fname: &str) -> Result<Option<u64>, String> {
        Ok(Some(0))
    }

    fn durable_node_presence(
        &self,
        _graph_fname: &str,
        node_ids: &[String],
    ) -> Result<Vec<bool>, String> {
        (self.0)(node_ids.len())
    }

    fn shutdown(&self) {}
}

// spec: MEDULLA-DURABLE-KERNEL-R086.6
#[test]
fn production_eviction_retains_unconfirmed_candidates() {
    let _serial = serial();
    test_support::on_engine(unconfirmed_candidates_body);
}

async fn unconfirmed_candidates_body() {
    // A presence probe: `n` candidates in, one confirmation each (or a fault) out.
    type PresenceFault = fn(usize) -> Result<Vec<bool>, String>;
    let faults: [Option<PresenceFault>; 5] = [
        None,
        Some(|_| Err("injected presence fault".to_string())),
        Some(|n| Ok(vec![true; n.saturating_sub(1)])),
        Some(|n| Ok(vec![false; n])),
        Some(|n| Ok(vec![true; n])),
    ];
    let confirmed = faults.len() - 1;
    for (case, fault) in faults.into_iter().enumerate() {
        let persistence: Option<test_support::SharedPersistence> =
            fault.map(|f| Arc::new(PresenceFault(f)) as test_support::SharedPersistence);
        // The served `CreateGraph` refuses without a durable tier, so the graph is
        // built in memory; only the served `EvictLRU` is under test here.
        let mut registry = medulla_core::registry::GraphRegistry::new();
        registry
            .create_graph(
                GRAPH,
                medulla_protocol_types_result_contract::support_04::GraphType::Global,
                None,
            )
            .expect("create the in-memory graph");
        if let Some(backend) = &persistence {
            registry.set_materializer(Arc::new(
                medulla_persistence_auxiliary_stores::read_through::BackendGraphMaterializer::new(
                    backend.clone(),
                ),
            ));
        }
        let state = test_support::state_with_registry(
            SECRET,
            common::current_isolation(),
            registry,
            None,
            persistence,
        );
        let base = case as u64 * 100;
        let graph = core(&state, GRAPH);
        for i in 0..4 {
            graph.add_node(
                format!("u{i}"),
                test_support::json_bytes(serde_json::json!({"type": "Row", "i": i})),
            );
        }
        assert_eq!(graph.version(), 0);
        let resident_before = graph.node_ids();
        drop(graph);
        let response = evict(&state, base + 10, GRAPH, 1).await;
        if case == confirmed {
            assert_eq!(evicted_count(&response), 4);
            assert!(!resident(&state, GRAPH).await, "a confirmed graph leaves");
            continue;
        }
        assert_eq!(
            evicted_count(&response),
            0,
            "case {case}: nothing confirmed, nothing evicted"
        );
        assert_eq!(
            response.error_detail.as_deref(),
            Some("EVICTION_UNCONFIRMED"),
            "case {case}: the graph stays, and the answer says so"
        );
        let mut resident_after = core(&state, GRAPH).node_ids();
        let mut expected = resident_before;
        resident_after.sort();
        expected.sort();
        assert_eq!(
            resident_after, expected,
            "case {case}: every node stays in memory"
        );
    }
}

/// Reopen `dir` after the first engine let go of its durable file lock, in
/// read-through mode: no `load_all`, no eager graph recovery.
async fn restart_read_through(
    dir: &std::path::Path,
    backend: test_support::SharedPersistence,
    state: test_support::SharedState,
) -> test_support::SharedState {
    state.write().await.persistence = None;
    drop(state);
    test_support::reopen_after_sole_reference(
        backend,
        || Ok::<(), String>(()),
        "release the durable backend before the restart",
    )
    .await;
    test_support::durable_state_read_through_only(
        SECRET,
        common::current_isolation(),
        &dir.to_string_lossy(),
    )
    .await
}

/// Write `count` nodes `<prefix><index>` through `BatchUpdate`, in blocks.
async fn write_nodes(state: &test_support::SharedState, graph: &str, count: usize, first_id: u64) {
    const BLOCK: usize = 5_000;
    let mut written = 0;
    let mut id = first_id;
    while written < count {
        let end = (written + BLOCK).min(count);
        let ops: Vec<serde_json::Value> = (written..end)
            .map(|i| {
                serde_json::json!({
                    "op": "add_node",
                    "id": format!("k{i:06}"),
                    "properties": {"type": "Row", "i": i},
                })
            })
            .collect();
        test_support::call_ok(
            state,
            SECRET,
            id,
            graph,
            Method::BatchUpdate {
                operations_msgpack: test_support::json_bytes(serde_json::Value::Array(ops)),
            },
        )
        .await;
        written = end;
        id += 1;
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R086.8
#[test]
fn restarted_engine_reads_an_evicted_node() {
    let _serial = serial();
    test_support::on_engine(restarted_engine_body);
}

async fn restarted_engine_body() {
    const NODE_COUNT: usize = 1_000;
    const RESIDENT_BOUND: usize = 16;
    let (dir, backend, state) = durable("medulla-evict-restart", GRAPH).await;
    attach_read_through(&state, &backend).await;
    write_nodes(&state, GRAPH, NODE_COUNT, 10).await;
    let target = "k000500";
    let committed = props(&get(&state, 400, GRAPH, target).await).expect("committed properties");
    assert_eq!(
        evicted_count(&evict(&state, 410, GRAPH, 1).await),
        NODE_COUNT as u64
    );

    let restarted = restart_read_through(&dir, backend, state).await;
    let read = props(&get(&restarted, 500, GRAPH, target).await).expect("evicted node reads back");
    assert_eq!(read, committed, "exact committed properties after restart");
    let resident = core(&restarted, GRAPH).node_count();
    assert!(
        resident <= RESIDENT_BOUND,
        "the read-through never recovers the graph into RAM: {resident} resident of {NODE_COUNT}"
    );
    let backend = restarted.write().await.persistence.take().expect("backend");
    close(dir, backend, restarted).await;
}

// spec: MEDULLA-DURABLE-KERNEL-R086.9
#[test]
fn served_safe_eviction_read_through_journey() {
    let _serial = serial();
    test_support::on_engine(journey_body);
}

async fn journey_body() {
    const NODE_COUNT: usize = 100_000;
    const SAMPLE: usize = 1_000;
    let (dir, backend, state) = durable("medulla-evict-journey", GRAPH).await;
    attach_read_through(&state, &backend).await;
    test_support::call_ok(
        &state,
        SECRET,
        2,
        OTHER,
        Method::CreateGraph {
            graph_name: OTHER.to_string(),
            graph_type: medulla_protocol_types_result_contract::support_04::GraphType::Global,
        },
    )
    .await;

    // Write acknowledgment: every batch was acknowledged before the next step.
    write_nodes(&state, GRAPH, NODE_COUNT, 10).await;
    let resident_before = core(&state, GRAPH).node_count();
    assert_eq!(resident_before, NODE_COUNT);
    let fname = medulla_kernel::persist::sanitize(GRAPH);
    let probe = "k054321";
    let committed = props(&get(&state, 400, GRAPH, probe).await).expect("committed properties");
    // Backend outcome: the durable row exists before eviction.
    assert!(backend
        .read_node(&fname, probe)
        .await
        .expect("durable read")
        .is_some());

    assert_eq!(
        evicted_count(&evict(&state, 410, GRAPH, 1).await),
        NODE_COUNT as u64
    );
    assert!(!resident(&state, GRAPH).await, "residency after eviction");

    // Scope: the same node id in another graph is not served.
    assert!(
        props(&get(&state, 420, OTHER, probe).await).is_none(),
        "an evicted read never crosses graphs"
    );

    // Reads after the eviction load the graph again, page by page; a node whose page is not
    // loaded yet reads from the durable tier or answers `PARTIAL_MATERIALIZATION`, never "absent".
    for n in 0..SAMPLE {
        let node = format!("k{:06}", (n * 97) % NODE_COUNT);
        let mut response = get(&state, 1_000 + n as u64, GRAPH, &node).await;
        let mut retry = 10_000 + n as u64 * 1_000;
        while response
            .refusal_text()
            .is_some_and(|text| text.contains("PARTIAL_MATERIALIZATION"))
        {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            retry += 1;
            response = get(&state, retry, GRAPH, &node).await;
        }
        assert!(props(&response).is_some(), "{node} is read back");
    }
    assert_eq!(
        core(&state, GRAPH).node_count(),
        NODE_COUNT,
        "the graph is in memory whole again"
    );

    // Restart read.
    let restarted = restart_read_through(&dir, backend, state).await;
    let read = props(&get(&restarted, 5_000, GRAPH, probe).await).expect("restart read");
    assert_eq!(read, committed, "restart read returns the committed bytes");
    let backend = restarted.write().await.persistence.take().expect("backend");
    close(dir, backend, restarted).await;
}
