//! A graph leaves memory whole and is loaded again whole (MEDULLA-DURABLE-KERNEL-R086.2, R086.11):
//! what a request is answered or refused does not depend on whether its graph, or another graph
//! it names, was in memory.

use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_identity_core_types::acl::{
    AgentIdentity, AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector, Role,
};
use medulla_isolation::isolation::IsolationLayer;
use medulla_persistence_auxiliary_stores::read_through::{
    BackendGraphMaterializer, BackendReadThroughFactory,
};
use medulla_protocol_types::protocol::{CypherMode, Method, Request};
use medulla_protocol_types_result_contract::support_04::{GraphType, Response, ResultPayload};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use serde_json::{json, Value};
use tokio::sync::RwLock;

const SECRET: &str = "whole-graph-eviction-secret"; // sanitizer:ignore
const TENANT: &str = "tenant-eviction";
const ROOT: &str = "evict-root";
const ALICE: &str = "evict-alice";
const BOB: &str = "evict-bob";
const GRAPH: &str = "evict-one";
const OTHER: &str = "evict-two";

/// The nodes [`seeded`] writes to each graph.
const ROWS: usize = 24;

type Shared = Arc<RwLock<ServerState>>;

/// `ROOT` is `System`; `ALICE` and `BOB` may read and write both graphs and own neither.
fn isolation() -> IsolationLayer {
    let mut isolation = IsolationLayer::new();
    isolation.add_role(Role::new("writers"));
    for graph in [GRAPH, OTHER] {
        for action in [RbacAction::Read, RbacAction::Write] {
            isolation.add_grant(Grant {
                role: "writers".into(),
                resource: ResourceSelector::Graph(graph.into()),
                action,
                effect: GrantEffect::Allow,
            });
        }
    }
    for (agent, role) in [
        (ROOT, AgentRole::System),
        (ALICE, AgentRole::Agent),
        (BOB, AgentRole::Agent),
    ] {
        isolation.register_agent(AgentIdentity {
            agent_id: agent.into(),
            role,
            teams: Vec::new(),
            roles: vec!["writers".into()],
        });
    }
    isolation
}

/// `ROOT` holds the marking of the marked row; `ALICE` and `BOB` do not.
fn verified(who: &str) -> VerifiedRequestContext {
    let scopes: &[&str] = if who == ROOT {
        &["*", "marking:sealed"]
    } else {
        medulla_server_api_knob_config::authority_context::TEST_MEMBER_SCOPES
    };
    VerifiedRequestContext::verified_for_test_with_scopes_unique(who, TENANT, scopes)
}

/// Bring one row of `graph` into memory, as while its first page is loaded and the second is not.
async fn half_open(state: &Shared, graph: &str) {
    evict(state, graph).await;
    let first = state.write().await.registry.open_lazy_paged(graph, 1);
    assert!(first.resident && first.cursor.is_some());
}

async fn send(state: &Shared, who: &str, graph: &str, method: Method) -> Response {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let request = Request {
        id,
        graph: graph.into(),
        auth_token: String::new(),
        agent_id: Some(who.into()),
        method,
        trace_id: None,
    };
    let verified = verified(who);
    Box::pin(
        medulla_server_router::dispatch::request_boundary::dispatch_verified_request(
            state, request, verified,
        ),
    )
    .await
}

async fn accept(state: &Shared, who: &str, graph: &str, method: Method) -> Response {
    let tag = method.tag_name();
    let response = send(state, who, graph, method).await;
    assert!(
        response.error.is_none(),
        "{who} {tag} on {graph}: {:?}",
        response.refusal_text()
    );
    response
}

fn node(id: &str, row: Value) -> Method {
    Method::AddNode {
        node_id: id.into(),
        properties_msgpack: rmp_serde::to_vec_named(&row).unwrap(),
    }
}

fn edge(source: &str, target: &str) -> Method {
    Method::AddEdge {
        source_id: source.into(),
        target_id: target.into(),
        properties_msgpack: rmp_serde::to_vec_named(&json!({"relationship": "manager"})).unwrap(),
    }
}

/// A durable engine whose graphs hold a private row of alice (`a`), a marked row (`m`), a row of
/// bob (`b`) and twenty plain rows with an edge each.
async fn seeded() -> Shared {
    let state = medulla_server::test_state_with_services(
        SECRET,
        isolation(),
        "medulla-whole-eviction",
        "medulla-whole-eviction-tsdb",
    );
    {
        let mut s = state.write().await;
        let backend = s.persistence.clone().unwrap();
        s.registry
            .set_read_through_factory(Arc::new(BackendReadThroughFactory::new(backend.clone())));
        s.registry
            .set_materializer(Arc::new(BackendGraphMaterializer::new(backend)));
    }
    for graph in [GRAPH, OTHER] {
        let create = Method::CreateGraph {
            graph_name: graph.into(),
            graph_type: GraphType::Global,
        };
        accept(&state, ROOT, graph, create).await;
        accept(
            &state,
            ROOT,
            graph,
            node("marking:sealed", json!({"type": "Marking"})),
        )
        .await;
        let marked = json!({"type": "Row", "text": "marked", "_markings": ["sealed"]});
        accept(&state, ROOT, graph, node("m", marked)).await;
        let private = json!({"type": "Row", "text": "private", "_shared_scope": "private"});
        accept(&state, ALICE, graph, node("a", private)).await;
        accept(&state, BOB, graph, node("b", json!({"type": "Row"}))).await;
        for i in 0..20 {
            let id = format!("n{i:02}");
            accept(
                &state,
                ROOT,
                graph,
                node(&id, json!({"type": "Row", "i": i})),
            )
            .await;
            accept(&state, ROOT, graph, edge(&id, "marking:sealed")).await;
        }
    }
    state
}

/// Take `graph` out of memory, and check that it left whole.
async fn evict(state: &Shared, graph: &str) {
    let response = accept(state, ROOT, graph, Method::EvictLRU { max_nodes: 1 }).await;
    assert_eq!(response.error_detail, None, "the graph left memory");
    assert!(!state.read().await.registry.is_resident(graph));
}

/// Every node of `graph`, whoever may read it; opens the graph when it is not in memory.
async fn total(state: &Shared, graph: &str) -> usize {
    accept(state, ROOT, graph, Method::NodeCount).await;
    let s = state.read().await;
    s.registry.get(graph).unwrap().core.node_count()
}

async fn stored(state: &Shared, graph: &str, id: &str) -> Option<Vec<u8>> {
    let backend = state.read().await.persistence.clone().unwrap();
    backend
        .read_node(&medulla_kernel::persist::sanitize(graph), id)
        .await
        .unwrap()
}

fn refusal(response: &Response) -> Option<(Option<String>, Option<String>)> {
    response
        .error
        .is_some()
        .then(|| (response.error.clone(), response.error_detail.clone()))
}

/// Bob sends `method` to a graph in memory and to one that left it: both answer the same refusal
/// and leave the rows of others as they were.
async fn refused_warm_and_cold(what: &str, method: impl Fn() -> Method) {
    let mut answers = Vec::new();
    for cold in [false, true] {
        let state = seeded().await;
        let before = (
            stored(&state, GRAPH, "a").await,
            stored(&state, GRAPH, "m").await,
        );
        assert!(before.0.is_some() && before.1.is_some());
        if cold {
            evict(&state, GRAPH).await;
        }
        let response = send(&state, BOB, GRAPH, method()).await;
        answers.push(refusal(&response).unwrap_or_else(|| panic!("{what} (cold: {cold}) passed")));
        let after = (
            stored(&state, GRAPH, "a").await,
            stored(&state, GRAPH, "m").await,
        );
        assert_eq!(before, after, "{what} (cold: {cold}) changed a row");
        assert_eq!(total(&state, GRAPH).await, ROWS, "{what} (cold: {cold})");
    }
    assert_eq!(answers[0], answers[1], "{what}");
}

fn count(response: &Response) -> u64 {
    match &response.result {
        Some(ResultPayload::Count(count)) => *count,
        Some(ResultPayload::Json(value)) => value.as_u64().unwrap(),
        Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice(bytes).unwrap(),
        other => panic!("not a count: {other:?}"),
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R086.2, MEDULLA-IDENTITY-R760.5
#[tokio::test(flavor = "multi_thread")]
async fn a_graph_out_of_memory_refuses_what_it_refuses_in_memory() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    refused_warm_and_cold("clear", || Method::ClearGraph).await;
    refused_warm_and_cold("SPARQL clear", || Method::ApplyMutation {
        event_type: "sparql_update".into(),
        query: "CLEAR ALL".into(),
        idempotency_key: None,
    })
    .await;
    for hidden in ["a", "m"] {
        refused_warm_and_cold(&format!("edge at {hidden}"), || edge("b", hidden)).await;
        refused_warm_and_cold(&format!("vector on {hidden}"), || Method::AddEmbedding {
            node_id: hidden.into(),
            embedding: vec![1.0, 0.0],
        })
        .await;
        refused_warm_and_cold(&format!("write of {hidden}"), || {
            node(hidden, json!({"type": "Row", "text": "changed"}))
        })
        .await;
        refused_warm_and_cold(&format!("envelope with an edge at {hidden}"), || {
            envelope(edge("doc:1", hidden))
        })
        .await;
        refused_warm_and_cold(&format!("envelope with a vector on {hidden}"), || {
            envelope(Method::AddEmbedding {
                node_id: hidden.into(),
                embedding: vec![1.0, 0.0],
            })
        })
        .await;
    }
}

/// The stored rows of every graph, whose pages after the first can not be read while `fails` is set.
struct FailsLate {
    rows: BackendGraphMaterializer,
    fails: std::sync::atomic::AtomicBool,
    failed: std::sync::atomic::AtomicBool,
    /// The fetch panics instead of an answer that the page can not be read.
    panics: bool,
}

impl medulla_core::registry::GraphMaterializer for FailsLate {
    fn materialize(&self, graph_name: &str) -> Option<medulla_core::registry::GraphMaterial> {
        self.rows.materialize(graph_name)
    }

    fn materialize_page(
        &self,
        graph_name: &str,
        cursor: Option<medulla_core::registry::MaterializeCursor>,
        page_size: usize,
    ) -> Option<medulla_core::registry::MaterialPage> {
        use std::sync::atomic::Ordering::SeqCst;
        if cursor.is_some() && self.fails.load(SeqCst) {
            assert!(!self.panics, "a damaged row");
            self.failed.store(true, SeqCst);
            return None;
        }
        let page = self.rows.materialize_page(graph_name, cursor, page_size)?;
        if page.next_cursor.is_none() {
            self.failed.store(false, SeqCst);
        }
        Some(page)
    }

    fn note_failed_load(&self, graph_name: &str) {
        if graph_name == GRAPH {
            self.failed.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    fn load_failed(&self, graph_name: &str) -> bool {
        graph_name == GRAPH && self.failed.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// [`seeded`], with [`GRAPH`] out of memory and unreadable from its second page on.
async fn unreadable_from_the_second_page(panics: bool) -> (Shared, Arc<FailsLate>) {
    let state = seeded().await;
    evict(&state, GRAPH).await;
    let source = {
        let mut s = state.write().await;
        let source = Arc::new(FailsLate {
            rows: BackendGraphMaterializer::new(s.persistence.clone().unwrap()),
            fails: true.into(),
            failed: false.into(),
            panics,
        });
        s.registry.set_materializer(source.clone());
        s.lazy_open_page_size = Some(5);
        source
    };
    (state, source)
}

/// Send `method` until the graph is no longer opening, and answer the last response.
async fn settled(state: &Shared, who: &str, method: impl Fn() -> Method) -> Response {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let response = send(state, who, GRAPH, method()).await;
        if response.error.as_deref() != Some("PARTIAL_MATERIALIZATION") {
            return response;
        }
        assert!(std::time::Instant::now() < deadline, "still opening");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

fn create_graph() -> Method {
    Method::CreateGraph {
        graph_name: GRAPH.into(),
        graph_type: GraphType::Global,
    }
}

fn delete_graph() -> Method {
    Method::DeleteGraph {
        graph_name: GRAPH.into(),
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R862.14
#[tokio::test(flavor = "multi_thread")]
async fn a_graph_unreadable_from_a_later_page_is_named_until_it_loads_whole() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    for panics in [false, true] {
        named_until_loaded(panics).await;
    }
}

async fn named_until_loaded(panics: bool) {
    let (state, source) = unreadable_from_the_second_page(panics).await;
    for (what, response) in [
        ("read", settled(&state, ROOT, || Method::NodeCount).await),
        (
            "write",
            settled(&state, BOB, || node("new", json!({}))).await,
        ),
        ("create", settled(&state, ROOT, create_graph).await),
    ] {
        assert_eq!(
            response.error.as_deref(),
            Some("GRAPH_UNREADABLE"),
            "{what}: {:?}",
            response.refusal_text()
        );
    }
    let opened =
        medulla_server_api::api::reentry::open_graphs(&state, vec![GRAPH.to_string()]).await;
    let refused = opened.expect_err("a second graph is named the same way");
    assert!(refused.starts_with("GRAPH_UNREADABLE"), "{refused}");

    source
        .fails
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while send(&state, ROOT, GRAPH, Method::NodeCount)
        .await
        .error
        .is_some()
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the graph loads again"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(total(&state, GRAPH).await, ROWS);
}

/// The first request after the graph left memory is the delete: nothing has tried the load before.
// spec: MEDULLA-DURABLE-KERNEL-R862.14
#[tokio::test(flavor = "multi_thread")]
async fn only_an_administrator_deletes_an_unreadable_graph() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (state, _source) = unreadable_from_the_second_page(false).await;
    for method in [delete_graph as fn() -> Method, || Method::ClearGraph] {
        let refused = settled(&state, BOB, method).await;
        assert_eq!(
            refused.error.as_deref(),
            Some("GRAPH_UNREADABLE"),
            "{:?}",
            refused.refusal_text()
        );
        for id in ["a", "m", "n19"] {
            assert!(stored(&state, GRAPH, id).await.is_some(), "{id} is kept");
        }
    }
    accept(&state, ROOT, GRAPH, delete_graph()).await;
    assert!(!state.read().await.registry.exists(GRAPH));
    for id in ["a", "m", "n19"] {
        assert!(stored(&state, GRAPH, id).await.is_none(), "{id} is gone");
    }
}

/// An envelope that writes the document `doc:1` and then does `method`.
fn envelope(method: Method) -> Method {
    let mut draft =
        medulla_server_graph_served_methods::dispatch::change_envelope_draft::tests::draft_for(
            TENANT,
            json!({"type": "Document", "text": "one"}),
        );
    let mut second = draft.mutation.operations[0].clone();
    second.ordinal = 1;
    second.method = method;
    draft.mutation.operations.push(second);
    Method::ApplyChangeEnvelopeDraft {
        draft: Box::new(draft),
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R086.2
#[tokio::test(flavor = "multi_thread")]
async fn a_shape_counts_the_edges_of_a_graph_that_left_memory() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let ex = |name: &str| format!("<http://example.org/{name}>");
    let person = |name: &str| {
        let class = "<http://www.w3.org/1999/02/22-rdf-syntax-ns#type>";
        format!("{} {class} {} .\n", ex(name), ex("Person"))
    };
    // The writes a registered shape judges in every deployment: a native edge write is judged only
    // where the operator opts in (`icv_guard`).
    let manager = |target: &str| format!("{} {} {} .", ex("p"), ex("manager"), ex(target));
    let load = |ntriples: String| Method::AddTriples {
        turtle: String::new(),
        ntriples,
        nquads: String::new(),
        trig: String::new(),
        replace_named: false,
    };
    let update = |target: &str| Method::ApplyMutation {
        event_type: "sparql_update".into(),
        query: format!("INSERT DATA {{ {} }}", manager(target)),
        idempotency_key: None,
    };
    let mut answers = Vec::new();
    for cold in [false, true] {
        let state = seeded().await;
        let shapes = "@prefix sh: <http://www.w3.org/ns/shacl#> .\n\
                      @prefix ex: <http://example.org/> .\n\
                      ex:PersonShape a sh:NodeShape ; sh:targetClass ex:Person ;\n\
                      sh:property [ sh:path ex:manager ; sh:maxCount 1 ] .";
        for method in [
            Method::IcvConfigure {
                graph: None,
                mode: "enforce".into(),
                inferences: false,
                shapes: format!("{shapes}\n# {cold}"),
            },
            load(["p", "m1", "m2"].map(person).concat() + &manager("m1")),
        ] {
            accept(&state, ROOT, GRAPH, method).await;
        }
        for method in [load(manager("m2")), update("m2")] {
            if cold {
                evict(&state, GRAPH).await;
            }
            answers.push((cold, refusal(&send(&state, ROOT, GRAPH, method).await)));
        }
    }
    let codes: Vec<_> = answers
        .iter()
        .map(|(_, refusal)| refusal.as_ref().and_then(|(code, _)| code.clone()))
        .collect();
    assert!(codes.iter().all(Option::is_some), "{answers:?}");
    assert_eq!(codes[..2], codes[2..], "{answers:?}");
}

// spec: MEDULLA-DURABLE-KERNEL-R086.2, MEDULLA-DURABLE-KERNEL-R086.9
#[tokio::test(flavor = "multi_thread")]
async fn count_query_and_export_are_the_same_after_an_eviction() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = seeded().await;
    let read = || async {
        let nodes = count(&accept(&state, ROOT, GRAPH, Method::NodeCount).await);
        let cypher = Method::CypherQuery {
            query: "MATCH (n) RETURN n".into(),
            mode: CypherMode::Read,
            view: None,
        };
        let rows = match accept(&state, ROOT, GRAPH, cypher).await.result {
            Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice::<
                medulla_protocol_types_result_contract::support_01::QueryResult,
            >(&bytes)
            .unwrap()
            .rows
            .len(),
            other => panic!("not rows: {other:?}"),
        };
        let export = match accept(&state, ROOT, GRAPH, Method::ToMsgpack).await.result {
            Some(ResultPayload::Json(value)) => serde_json::from_value::<Vec<u8>>(value).unwrap(),
            Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice(&bytes).unwrap_or(bytes),
            other => panic!("not an export: {other:?}"),
        };
        let copy = GraphCore::new();
        copy.from_msgpack(&export).unwrap();
        let mut content = copy.get_nodes();
        content.sort();
        let version = state
            .read()
            .await
            .registry
            .get(GRAPH)
            .unwrap()
            .core
            .version();
        (nodes, rows, content, copy.edge_count(), version)
    };
    let before = read().await;
    assert!(before.0 >= 22 && before.1 >= 22 && before.2.len() >= 22);
    evict(&state, GRAPH).await;
    let after = read().await;
    assert_eq!(before, after, "rows, edges and version are those of before");
}

// spec: MEDULLA-DURABLE-KERNEL-R086.6
#[tokio::test(flavor = "multi_thread")]
async fn a_graph_in_use_stays_in_memory_with_every_row() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = seeded().await;
    let stays = |why: &'static str| {
        let state = &state;
        async move {
            let answer = accept(state, ROOT, GRAPH, Method::EvictLRU { max_nodes: 1 }).await;
            assert_eq!(count(&answer), 0, "{why}");
            assert_eq!(
                answer.error_detail.as_deref(),
                Some("EVICTION_UNCONFIRMED"),
                "{why}"
            );
            let held = state
                .read()
                .await
                .registry
                .get(GRAPH)
                .unwrap()
                .core
                .node_count();
            assert_eq!(held, ROWS, "{why}");
        }
    };

    let cursor = Arc::clone(&state.read().await.registry.get(GRAPH).unwrap().core);
    stays("a reader holds the graph").await;
    drop(cursor);

    let begin = Method::BeginTxn {
        graph: None,
        isolation: None,
    };
    let txn_id = match accept(&state, ROOT, GRAPH, begin).await.result {
        Some(ResultPayload::String(id)) => id,
        other => panic!("not a transaction id: {other:?}"),
    };
    stays("a transaction is open").await;
    state.read().await.open_txns.remove(&txn_id);

    evict(&state, GRAPH).await;
}

// spec: MEDULLA-DURABLE-KERNEL-R086.2
#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn readers_never_see_a_part_of_a_graph_that_leaves_memory() {
    const WRITES: usize = 40;
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = seeded().await;
    let start = count(&accept(&state, BOB, GRAPH, Method::NodeCount).await);
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    fn running(done: &std::sync::atomic::AtomicBool) -> bool {
        !done.load(std::sync::atomic::Ordering::Acquire)
    }
    let mut readers = Vec::new();
    for _ in 0..3 {
        let (state, done) = (Arc::clone(&state), Arc::clone(&done));
        readers.push(tokio::spawn(async move {
            let mut last = start;
            while running(&done) {
                let seen = count(&accept(&state, BOB, GRAPH, Method::NodeCount).await);
                assert!(
                    seen >= last && seen <= start + WRITES as u64,
                    "{seen} after {last}"
                );
                last = seen;
            }
        }));
    }
    let evictor = {
        let (state, done) = (Arc::clone(&state), Arc::clone(&done));
        tokio::spawn(async move {
            while running(&done) {
                accept(&state, ROOT, GRAPH, Method::EvictLRU { max_nodes: 1 }).await;
                tokio::task::yield_now().await;
            }
        })
    };
    for i in 0..WRITES {
        accept(
            &state,
            BOB,
            GRAPH,
            node(&format!("w{i}"), json!({"type": "Row"})),
        )
        .await;
    }
    done.store(true, std::sync::atomic::Ordering::Release);
    for reader in readers {
        reader.await.unwrap();
    }
    evictor.await.unwrap();
    evict(&state, GRAPH).await;
    assert_eq!(
        total(&state, GRAPH).await,
        ROWS + WRITES,
        "no acknowledged write is lost"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R086.11
#[tokio::test(flavor = "multi_thread")]
async fn a_second_graph_answers_the_same_in_and_out_of_memory() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = seeded().await;
    let reads = [
        Method::UnionGetNodeProperties {
            graphs: vec![OTHER.into()],
            node_id: "n01".into(),
        },
        Method::DiffAgainst {
            other_graph: OTHER.into(),
        },
        Method::Sparql {
            query: "SELECT ?s WHERE { ?s ?p ?o } ORDER BY ?s".into(),
            base_iri: String::new(),
            type_convention: String::new(),
            explain: false,
            requires_packs: Vec::new(),
            latency_class: Default::default(),
            graph_media_type: None,
            default_graph_uris: vec![OTHER.into()],
            named_graph_uris: Vec::new(),
            graph: None,
        },
    ];
    for method in reads {
        let tag = method.tag_name();
        let warm = send(&state, ROOT, GRAPH, method.clone()).await;
        evict(&state, OTHER).await;
        let cold = send(&state, ROOT, GRAPH, method.clone()).await;
        assert_eq!(refusal(&warm), None, "{tag}");
        assert_eq!(refusal(&cold), None, "{tag}");
        assert_eq!(
            format!("{:?}", warm.result),
            format!("{:?}", cold.result),
            "{tag}"
        );

        // One row of the other graph is loaded: no answer from a part of it.
        half_open(&state, OTHER).await;
        let partial = send(&state, ROOT, GRAPH, method).await;
        let text = partial.refusal_text().unwrap_or_default();
        assert!(text.contains("PARTIAL_MATERIALIZATION"), "{tag}: {text}");
        state.write().await.registry.evict_resident(OTHER);
        accept(&state, ROOT, OTHER, Method::NodeCount).await;
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R086.11
#[tokio::test(flavor = "multi_thread")]
async fn a_sparql_update_judges_a_named_graph_that_is_not_in_memory() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let mut answers = Vec::new();
    for cold in [false, true] {
        let state = seeded().await;
        let before = stored(&state, OTHER, "a").await;
        if cold {
            evict(&state, OTHER).await;
        }
        let update = Method::ApplyMutation {
            event_type: "sparql_update".into(),
            query: format!("CLEAR GRAPH <{OTHER}>"),
            idempotency_key: None,
        };
        let response = send(&state, BOB, GRAPH, update).await;
        answers.push(refusal(&response).expect("a clear of the rows of others is refused"));
        assert_eq!(before, stored(&state, OTHER, "a").await);
    }
    assert_eq!(answers[0], answers[1]);
}

// spec: MEDULLA-DURABLE-KERNEL-R086.11, MEDULLA-BRANCH-MERGE-R009
#[tokio::test(flavor = "multi_thread")]
async fn a_merge_is_refused_while_its_landing_policy_can_not_be_read() {
    use medulla_h_graph::graph_ops::branch::landing_policy;
    use medulla_source_types::gate_verdict::{
        landing_policy_node_id, LandingPolicy, LANDING_POLICY_RECORD_PROPERTY,
    };
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = seeded().await;
    let policy = |branch: &str| {
        let record = LandingPolicy {
            approval_source: None,
            repo: GRAPH.into(),
            branch: branch.into(),
            required_gates: vec!["tests".into()],
        };
        serde_json::to_string(&record).unwrap()
    };
    for (branch, record, scope) in [
        ("main", policy("main"), "tenant"),
        ("hidden", policy("hidden"), "private"),
        ("broken", "no policy".to_string(), "tenant"),
    ] {
        let row = json!({
            "type": "LandingPolicy",
            "_shared_scope": scope,
            LANDING_POLICY_RECORD_PROPERTY: record,
        });
        let id = landing_policy_node_id(GRAPH, branch);
        // Only its operation or the System identity writes a policy (MEDULLA-IDENTITY-R760.24).
        accept(&state, ROOT, GRAPH, node(&id, row)).await;
    }
    let check = |branch: &'static str| {
        let state = &state;
        async move {
            landing_policy::check(state, &verified(BOB), GRAPH, branch, &[], "head")
                .await
                .map_err(|error| format!("{error:?}"))
        }
    };
    assert_eq!(check("free").await, Ok(()), "a branch without a policy");
    for branch in ["main", "hidden", "broken"] {
        assert!(check(branch).await.is_err(), "{branch} in memory");
    }
    evict(&state, GRAPH).await;
    assert!(check("main").await.is_err(), "the policy is read back");

    half_open(&state, GRAPH).await;
    for branch in ["main", "free"] {
        let refusal = check(branch).await.unwrap_err();
        assert!(refusal.contains("PARTIAL_MATERIALIZATION"), "{refusal}");
    }
}

/// The reads of a branch and the texts of a merge conflict judge a row by the same two graphs.
// spec: MEDULLA-DURABLE-KERNEL-R086.11
#[tokio::test(flavor = "multi_thread")]
async fn a_conflict_is_not_shown_while_a_graph_that_judges_it_is_half_open() {
    use medulla_h_graph::graph_ops::branch::time_travel::withhold_conflicts;
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = seeded().await;
    let receipt = || -> medulla_mutation_types::branch::BranchMergeReceipt {
        serde_json::from_value(json!({
            "outcome": "conflict",
            "merge_base": "b",
            "source_head": "s",
            "target_head": "t",
            "merged_parent": null,
            "conflicts": [{
                "entity": format!("node({TENANT},Row,m)"),
                "candidate_a": {"text": "one"},
                "candidate_b": {"text": "two"},
                "outcome": {"state": "open", "code": "MERGE_CONFLICT"},
                "policy_digest": null,
            }],
        }))
        .unwrap()
    };
    let bob = verified(BOB);
    for cold in [false, true] {
        if cold {
            evict(&state, OTHER).await;
        }
        let mut shown = receipt();
        withhold_conflicts(&state, &bob, [GRAPH, OTHER], &mut shown)
            .await
            .unwrap();
        assert!(
            !shown.conflicts[0].candidate_a.contains_key("text"),
            "cold: {cold}"
        );
    }
    half_open(&state, OTHER).await;
    let refusal = withhold_conflicts(&state, &bob, [GRAPH, OTHER], &mut receipt())
        .await
        .unwrap_err();
    assert!(refusal.contains("PARTIAL_MATERIALIZATION"), "{refusal}");
}
