//! A call waits a short time for its own graph (MEDULLA-DURABLE-KERNEL-R086.12). The load of the
//! graph stops after its first page until the test lets it go on.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use medulla_core::registry::{GraphMaterial, GraphMaterializer, MaterialPage, MaterializeCursor};
use medulla_graph_durable_tier::read_through::{NodeReadOutcome, ReadThrough, ReadThroughFactory};
use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
use medulla_isolation::isolation::IsolationLayer;
use medulla_observe::lifecycle::Lifecycle;
use medulla_persistence_auxiliary_stores::read_through::{
    BackendGraphMaterializer, BackendReadThroughFactory,
};
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::support_04::{GraphType, Response};
use medulla_server_api::opening_wait::{self, OpeningPlaces, OpeningWait, LONGEST};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use tokio::sync::{RwLock, Semaphore};
use tokio::time::Instant;

const SECRET: &str = "opening-wait-secret"; // sanitizer:ignore
const TENANT: &str = "tenant-opening";
const ROOT: &str = "opening-root";
const STRANGER: &str = "opening-stranger";
const UNKNOWN: &str = "opening-unknown";
const GRAPH: &str = "opening-one";
const OTHER: &str = "opening-two";
const ROWS: usize = 12;

type Shared = Arc<RwLock<ServerState>>;

/// The store's loader, with a gate before each page after the first.
struct Gated {
    store: BackendGraphMaterializer,
    open: Mutex<bool>,
    changed: Condvar,
    fails: AtomicBool,
}

impl Gated {
    fn set(&self, open: bool) {
        *self.open.lock().unwrap() = open;
        self.changed.notify_all();
    }
}

impl GraphMaterializer for Gated {
    fn materialize(&self, graph: &str) -> Option<GraphMaterial> {
        self.store.materialize(graph)
    }

    fn load_failed(&self, graph: &str) -> bool {
        self.fails.load(Ordering::SeqCst) || self.store.load_failed(graph)
    }

    fn materialize_page(
        &self,
        graph: &str,
        cursor: Option<MaterializeCursor>,
        page_size: usize,
    ) -> Option<MaterialPage> {
        if cursor.is_some() {
            let open = self.open.lock().unwrap();
            drop(self.changed.wait_while(open, |open| !*open).unwrap());
            if self.fails.load(Ordering::SeqCst) {
                return None;
            }
        }
        self.store.materialize_page(graph, cursor, page_size)
    }
}

/// Lets a load that still waits at the gate end with its test.
struct Release(Arc<Gated>);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

/// One connection with `places` places for waiting calls.
struct Connection {
    state: Shared,
    places: Arc<Semaphore>,
    lifecycle: Lifecycle,
}

impl Connection {
    fn new(state: &Shared) -> Self {
        Self {
            state: state.clone(),
            places: Arc::new(Semaphore::new(16)),
            lifecycle: Lifecycle::new(),
        }
    }

    /// Send one call the way the transport does, in a task of its own.
    fn send(
        &self,
        who: &'static str,
        graph: &str,
        method: Method,
    ) -> tokio::task::JoinHandle<Response> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let request = Request {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            graph: graph.into(),
            auth_token: String::new(),
            agent_id: Some(who.into()),
            method,
            trace_id: None,
        };
        let state = self.state.clone();
        let wait = OpeningWait::new(
            Duration::from_secs(60),
            self.places.clone(),
            self.lifecycle.clone(),
        );
        tokio::spawn(async move {
            let verified =
                VerifiedRequestContext::verified_for_test_with_scopes_unique(who, TENANT, &["*"]);
            let dispatch = Box::pin(
                medulla_server_router::dispatch::request_boundary::dispatch_verified_request(
                    &state, request, verified,
                ),
            );
            opening_wait::scope(Some(wait), dispatch).await
        })
    }

    async fn accept(&self, graph: &str, method: Method) {
        let response = self.send(ROOT, graph, method).await.unwrap();
        assert!(response.error.is_none(), "{:?}", response.refusal_text());
    }
}

fn node(id: &str) -> Method {
    Method::AddNode {
        node_id: id.into(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"type": "Row"})).unwrap(),
    }
}

/// Two stored graphs of [`ROWS`] rows; `GRAPH` has left memory and the gate is closed.
async fn evicted() -> (Shared, Arc<Gated>, Release) {
    let mut isolation = IsolationLayer::new();
    for (agent, role) in [(ROOT, AgentRole::System), (STRANGER, AgentRole::Agent)] {
        isolation.register_agent(AgentIdentity {
            agent_id: agent.into(),
            role,
            teams: Vec::new(),
            roles: Vec::new(),
        });
    }
    let state = medulla_server::test_state_with_services(
        SECRET,
        isolation,
        "medulla-opening-wait",
        "medulla-opening-wait-tsdb",
    );
    let gate = {
        let mut s = state.write().await;
        let backend = s.persistence.clone().unwrap();
        let gate = Arc::new(Gated {
            store: BackendGraphMaterializer::new(backend.clone()),
            open: Mutex::new(false),
            changed: Condvar::new(),
            fails: AtomicBool::new(false),
        });
        s.registry
            .set_read_through_factory(Arc::new(BackendReadThroughFactory::new(backend)));
        s.registry.set_materializer(gate.clone());
        s.lazy_open_page_size = Some(4);
        s.opening_places = Arc::new(OpeningPlaces::quarter_of(8, 8));
        gate
    };
    let connection = Connection::new(&state);
    for graph in [GRAPH, OTHER] {
        let create = Method::CreateGraph {
            graph_name: graph.into(),
            graph_type: GraphType::Global,
        };
        connection.accept(graph, create).await;
        for i in 0..ROWS {
            connection.accept(graph, node(&format!("n{i:02}"))).await;
        }
    }
    connection
        .accept(GRAPH, Method::EvictLRU { max_nodes: 1 })
        .await;
    assert!(!state.read().await.registry.is_resident(GRAPH));
    (state, gate.clone(), Release(gate))
}

/// Until the first page of `GRAPH` is in memory, so that a call sent before now waits for the rest.
async fn first_page(state: &Shared) {
    tokio::time::timeout(Duration::from_secs(30), async {
        while !state.read().await.registry.is_resident(GRAPH) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the first page is loaded");
}

async fn stored(state: &Shared, id: &str) -> bool {
    let backend = state.read().await.persistence.clone().unwrap();
    let graph = medulla_kernel::persist::sanitize(GRAPH);
    backend.read_node(&graph, id).await.unwrap().is_some()
}

fn assert_still_opening(response: &Response) {
    assert_eq!(response.error.as_deref(), Some("PARTIAL_MATERIALIZATION"));
    let detail = response.error_detail.as_deref().unwrap_or_default();
    assert!(detail.contains("\"retry_after_ms\":1000"), "{detail}");
}

// spec: MEDULLA-DURABLE-KERNEL-R086.12
#[tokio::test(flavor = "multi_thread")]
async fn a_write_waits_for_its_graph_and_is_stored_once() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (state, gate, _release) = evicted().await;
    let connection = Connection::new(&state);
    let write = connection.send(ROOT, GRAPH, node("late"));
    let read = connection.send(ROOT, GRAPH, Method::NodeCount);
    first_page(&state).await;
    assert!(!write.is_finished() && !stored(&state, "late").await);

    gate.set(true);
    let response = write.await.unwrap();
    assert!(response.error.is_none(), "{:?}", response.refusal_text());
    let response = read.await.unwrap();
    assert!(response.error.is_none(), "{:?}", response.refusal_text());
    assert!(stored(&state, "late").await);
    let s = state.read().await;
    assert_eq!(s.registry.get(GRAPH).unwrap().core.node_count(), ROWS + 1);
}

// spec: MEDULLA-DURABLE-KERNEL-R086.12
#[tokio::test(flavor = "multi_thread")]
async fn a_graph_that_opens_too_slowly_refuses_after_the_longest_wait() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (state, _gate, _release) = evicted().await;
    let start = Instant::now();
    let response = Connection::new(&state)
        .send(ROOT, GRAPH, node("late"))
        .await
        .unwrap();
    assert_still_opening(&response);
    assert!(start.elapsed() >= LONGEST, "{:?}", start.elapsed());
    assert!(!stored(&state, "late").await);
}

// spec: MEDULLA-DURABLE-KERNEL-R086.12
#[tokio::test(flavor = "multi_thread")]
async fn waiting_calls_leave_the_places_of_other_graphs_free() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (state, gate, _release) = evicted().await;
    let connection = Connection::new(&state);
    // Two places: a quarter of eight slots.
    let mut calls = tokio::task::JoinSet::new();
    for i in 0..5 {
        let call = connection.send(ROOT, GRAPH, node(&format!("late{i}")));
        calls.spawn(async move { call.await.unwrap() });
    }
    for _ in 0..3 {
        assert_still_opening(&calls.join_next().await.unwrap().unwrap());
    }
    connection.accept(OTHER, node("meanwhile")).await;
    assert_eq!(calls.len(), 2, "two calls wait");
    assert!(calls.try_join_next().is_none());

    gate.set(true);
    while let Some(response) = calls.join_next().await {
        let response = response.unwrap();
        assert!(response.error.is_none(), "{:?}", response.refusal_text());
    }
    let s = state.read().await;
    assert_eq!(s.registry.get(GRAPH).unwrap().core.node_count(), ROWS + 2);
}

// spec: MEDULLA-DURABLE-KERNEL-R086.12
#[tokio::test(flavor = "multi_thread")]
async fn the_wait_ends_with_the_server_a_failed_load_and_a_refused_caller() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (state, gate, _release) = evicted().await;
    let start = Instant::now();
    let connection = Connection::new(&state);

    for who in [STRANGER, UNKNOWN] {
        let response = connection.send(who, GRAPH, node("refused")).await.unwrap();
        assert_eq!(response.error.as_deref(), Some("ACCESS_DENIED"), "{who}");
    }
    let cold = !state.read().await.registry.is_resident(GRAPH);
    assert!(cold, "a refused call loads nothing");

    let stopped = connection.send(ROOT, GRAPH, node("stopped"));
    first_page(&state).await;
    let stranger = connection.send(STRANGER, GRAPH, node("stranger"));
    let response = stranger.await.unwrap();
    assert_eq!(response.error.as_deref(), Some("ACCESS_DENIED"));
    assert!(!stopped.is_finished());
    connection.lifecycle.stop();
    assert_still_opening(&stopped.await.unwrap());

    let failed = Connection::new(&state).send(ROOT, GRAPH, node("failed"));
    gate.fails.store(true, Ordering::SeqCst);
    gate.set(true);
    let response = failed.await.unwrap();
    assert_eq!(response.error.as_deref(), Some("GRAPH_UNREADABLE"));

    assert!(start.elapsed() < LONGEST, "no call waited to the end");
    for id in ["stopped", "refused", "stranger", "failed"] {
        assert!(!stored(&state, id).await, "{id}");
    }
}

// spec: MEDULLA-IDENTITY-R779
#[cfg(feature = "streaming")]
#[tokio::test(flavor = "multi_thread")]
async fn a_feed_of_a_graph_that_is_not_loaded_is_never_answered_as_absent() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (state, gate, _release) = evicted().await;
    let connection = Connection::new(&state);
    let feed = |graph: &str| Method::CdcRead {
        graph: graph.into(),
        from_seq: 0,
        limit: 1,
    };
    let code = |response: Response| response.error;

    let denied = connection.send(STRANGER, OTHER, feed(GRAPH)).await.unwrap();
    assert_eq!(code(denied).as_deref(), Some("ACCESS_DENIED"));
    let cold = !state.read().await.registry.is_resident(GRAPH);
    assert!(cold, "a refused call loads nothing");
    let opening = connection.send(ROOT, OTHER, feed(GRAPH)).await.unwrap();
    assert_eq!(code(opening).as_deref(), Some("PARTIAL_MATERIALIZATION"));

    gate.fails.store(true, Ordering::SeqCst);
    gate.set(true);
    let unreadable = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let answer = connection.send(ROOT, OTHER, feed(GRAPH)).await.unwrap();
            if answer.error.as_deref() != Some("PARTIAL_MATERIALIZATION") {
                return answer;
            }
            tokio::task::yield_now().await;
        }
    });
    let unreadable = unreadable.await.expect("the load ends");
    assert_eq!(code(unreadable).as_deref(), Some("GRAPH_UNREADABLE"));
    let denied = connection.send(STRANGER, OTHER, feed(GRAPH)).await.unwrap();
    assert_eq!(code(denied).as_deref(), Some("ACCESS_DENIED"));
    let absent = connection.send(ROOT, OTHER, feed("never")).await.unwrap();
    assert_eq!(code(absent).as_deref(), Some("GRAPH_NOT_FOUND"));
}

/// The store's point reads, counted.
#[derive(Clone)]
struct Counted {
    store: Arc<BackendReadThroughFactory>,
    reads: Arc<AtomicU64>,
}

#[derive(Debug)]
struct CountedReads {
    store: Arc<dyn ReadThrough>,
    reads: Arc<AtomicU64>,
}

impl ReadThroughFactory for Counted {
    fn for_graph(&self, graph: &str) -> Arc<dyn ReadThrough> {
        Arc::new(CountedReads {
            store: self.store.for_graph(graph),
            reads: self.reads.clone(),
        })
    }
}

impl ReadThrough for CountedReads {
    fn read_node_blob(&self, node_id: &str) -> NodeReadOutcome {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.store.read_node_blob(node_id)
    }
}

/// The store of a new graph holds nothing, so its absent rows are not looked up there. The rows
/// it gets are found again after it left memory, and a graph created again under the same name
/// has none of the earlier ones.
// spec: MEDULLA-DURABLE-KERNEL-R086.16
#[tokio::test(flavor = "multi_thread")]
async fn a_new_graph_does_not_ask_its_store_for_rows_it_never_had() {
    const NEW: &str = "opening-new";
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (state, gate, _release) = evicted().await;
    gate.set(true);
    let counted = {
        let mut s = state.write().await;
        let backend = s.persistence.clone().unwrap();
        let counted = Counted {
            store: Arc::new(BackendReadThroughFactory::new(backend)),
            reads: Arc::default(),
        };
        s.registry
            .set_read_through_factory(Arc::new(counted.clone()));
        counted
    };
    let connection = Connection::new(&state);
    let create = || Method::CreateGraph {
        graph_name: NEW.into(),
        graph_type: GraphType::Global,
    };
    let holds = |id: &'static str| {
        let state = state.clone();
        async move {
            let s = state.read().await;
            let core = &s.registry.get(NEW).unwrap().core;
            core.get_node_properties(id).is_some()
        }
    };

    connection.accept(NEW, create()).await;
    for id in ["one", "two", "three"] {
        connection.accept(NEW, node(id)).await;
    }
    assert!(holds("one").await && !holds("never").await);
    assert_eq!(counted.reads.load(Ordering::SeqCst), 0);

    connection
        .accept(NEW, Method::EvictLRU { max_nodes: 1 })
        .await;
    assert!(!state.read().await.registry.is_resident(NEW));
    connection.accept(NEW, Method::NodeCount).await;
    assert!(holds("one").await && holds("three").await);

    let delete = Method::DeleteGraph {
        graph_name: NEW.into(),
    };
    connection.accept(NEW, delete).await;
    connection.accept(NEW, create()).await;
    let before = counted.reads.load(Ordering::SeqCst);
    assert!(!holds("one").await);
    assert_eq!(counted.reads.load(Ordering::SeqCst), before);
}

/// A store that has no commons yet holds no row of it, so its first rows are written without a
/// look for them.
// spec: MEDULLA-DURABLE-KERNEL-R086.16
#[tokio::test(flavor = "multi_thread")]
async fn the_commons_of_a_new_store_does_not_ask_for_rows_it_never_had() {
    const COMMONS: &str = "__commons__";
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (state, _gate, _release) = evicted().await;
    let backend = state.read().await.persistence.clone().unwrap();
    backend.load_catalog(&state).await.unwrap();
    let counted = Counted {
        store: Arc::new(BackendReadThroughFactory::new(backend)),
        reads: Arc::default(),
    };
    state
        .write()
        .await
        .registry
        .set_read_through_factory(Arc::new(counted.clone()));
    let connection = Connection::new(&state);
    for id in ["one", "two", "three"] {
        connection.accept(COMMONS, node(id)).await;
    }
    assert_eq!(counted.reads.load(Ordering::SeqCst), 0);
}

/// Two graphs that are not in memory, each of more than one page: the read of both waits until
/// both are open, and one that fails refuses the whole answer.
// spec: MEDULLA-DURABLE-KERNEL-R086.18
#[tokio::test(flavor = "multi_thread")]
async fn a_read_over_many_closed_graphs_answers_once_they_are_open() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (state, gate, _release) = evicted().await;
    let connection = Connection::new(&state);
    let own = Method::CreateGraph {
        graph_name: "opening-asker".into(),
        graph_type: GraphType::Global,
    };
    connection.accept("opening-asker", own).await;
    let last = format!("n{:02}", ROWS - 1);
    let both = || Method::UnionGetNodeProperties {
        graphs: vec![GRAPH.into(), OTHER.into()],
        node_id: last.clone(),
    };
    let close = || async {
        // The call that evicts a graph opens it first.
        gate.set(true);
        for graph in [GRAPH, OTHER] {
            connection
                .accept(graph, Method::EvictLRU { max_nodes: 1 })
                .await;
            assert!(!state.read().await.registry.is_resident(graph));
        }
        gate.set(false);
    };
    let pages_of_both = || async {
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                let s = state.read().await;
                if s.registry.is_resident(GRAPH) && s.registry.is_resident(OTHER) {
                    return;
                }
                drop(s);
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("both opened side by side");
    };

    close().await;
    let read = connection.send(ROOT, "opening-asker", both());
    pages_of_both().await;
    assert!(!read.is_finished(), "it waits for the other pages");
    gate.set(true);
    let response = read.await.unwrap();
    assert!(response.error.is_none(), "{:?}", response.refusal_text());

    close().await;
    let read = connection.send(ROOT, "opening-asker", both());
    pages_of_both().await;
    gate.fails.store(true, Ordering::SeqCst);
    gate.set(true);
    let response = read.await.unwrap();
    assert_eq!(response.error.as_deref(), Some("GRAPH_UNREADABLE"));
}
