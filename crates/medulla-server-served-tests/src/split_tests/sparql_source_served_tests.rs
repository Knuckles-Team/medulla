//! MEDULLA-FEDERATED-QUERY-R768.5 and R768.6: a served query reads the stored rows of a graph
//! whose view does not fit the budget of the read, and answers each reader as the view does.
//!
//! Every request goes through the real dispatch chokepoint as a verified context, and every row
//! is written by one. That the parts of the store are the view under every rule is asked over
//! generated graphs beside the source (`medulla-h-sparql`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use medulla_identity_core_types::acl::{
    AgentIdentity, AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector, Role,
};
use medulla_isolation::isolation::IsolationLayer;
use medulla_persistence_auxiliary_stores::read_through::BackendGraphMaterializer;
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::support_01::SparqlResult;
use medulla_protocol_types_result_contract::support_04::{GraphType, Response, ResultPayload};
use medulla_query_types::rdf_report::SparqlReadSource;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::knob_config;
use tokio::sync::RwLock;

const SECRET: &str = "sparql-source-secret"; // sanitizer:ignore
const OWNER: &str = "source-owner";
const ALICE: &str = "source-alice";
const BOB: &str = "source-bob";
const TENANT: &str = "tenant-source";
const LARGE: &str = "http://ex/g/large";
const SMALL: &str = "http://ex/g/small";
const LINES: usize = 1_500;
const PII: &str = "marking:pii";

type State = Arc<RwLock<ServerState>>;

async fn send(
    state: &State,
    (who, tenant, scopes): (&str, &str, &[&str]),
    graph: &str,
    method: Method,
) -> Response {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let request = Request {
        id,
        graph: graph.into(),
        auth_token: String::new(),
        agent_id: Some(who.into()),
        method,
        trace_id: None,
    };
    let verified = VerifiedRequestContext::verified_for_test_with_scopes_and_idempotency_key(
        who,
        tenant,
        scopes,
        &format!("source-{id}"),
    );
    Box::pin(
        medulla_server_router::dispatch::request_boundary::dispatch_verified_request(
            state, request, verified,
        ),
    )
    .await
}

const WRITES: &[&str] = &[
    "graph:write",
    "node:write",
    "edge:write",
    "kg:read",
    "sparql:read",
    PII,
];

async fn put(state: &State, graph: &str, id: &str, row: serde_json::Value) {
    let method = Method::AddNode {
        node_id: id.into(),
        properties_msgpack: rmp_serde::to_vec_named(&row).unwrap(),
    };
    let written = send(state, (OWNER, TENANT, WRITES), graph, method).await;
    assert!(
        written.error.is_none(),
        "{id}: {:?}",
        written.refusal_text()
    );
}

async fn link(state: &State, graph: &str, from: &str, to: &str) {
    let method = Method::AddEdge {
        source_id: from.into(),
        target_id: to.into(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"relationship": "cites"}))
            .unwrap(),
    };
    let written = send(state, (OWNER, TENANT, WRITES), graph, method).await;
    assert!(
        written.error.is_none(),
        "{from} {to}: {:?}",
        written.refusal_text()
    );
}

/// Two stored graphs: one that was imported and does not fit the budget, and a small one. Both
/// have rows of the owner, of each reader, for everybody, and with a marking.
async fn served(dir: &std::path::Path) -> State {
    knob_config::install(
        knob_config::load_knobs(
            &[
                "sparql.read_max_bytes=1048576".to_string(),
                "sparql.store_reads=4".to_string(),
            ],
            |_| None,
        )
        .unwrap(),
    );
    let mut isolation = IsolationLayer::new();
    isolation.add_role(Role::new("readers".to_string()));
    for graph in [LARGE, SMALL] {
        isolation.add_grant(Grant {
            role: "readers".to_string(),
            resource: ResourceSelector::Graph(graph.to_string()),
            action: RbacAction::Read,
            effect: GrantEffect::Allow,
        });
    }
    for (agent, role) in [
        (OWNER, AgentRole::System),
        (ALICE, AgentRole::Agent),
        (BOB, AgentRole::Agent),
    ] {
        isolation.register_agent(AgentIdentity {
            agent_id: agent.into(),
            role,
            teams: Vec::new(),
            roles: vec!["readers".to_string()],
        });
    }
    let mut state = medulla_server::seams_install::new_state_for_test(SECRET, isolation);
    let graphs = dir.join("graphs");
    std::fs::create_dir_all(&graphs).unwrap();
    state.persist_dir = Some(dir.to_string_lossy().into_owned());
    let store = medulla_persistence::redb_backend::RedbBackend::open(
        graphs.to_string_lossy().into_owned(),
        64,
    );
    let store: Arc<dyn PersistenceBackend> = Arc::new(store.unwrap());
    // As at the start of the server: a graph that left the memory is loaded from the store.
    let loader = BackendGraphMaterializer::new(Arc::clone(&store));
    state.registry.set_materializer(Arc::new(loader));
    state.persistence = Some(store);
    let state = Arc::new(RwLock::new(state));
    for graph in [LARGE, SMALL] {
        let method = Method::CreateGraph {
            graph_name: graph.into(),
            graph_type: GraphType::Team,
        };
        let made = send(&state, (OWNER, TENANT, &["graph:admin"]), graph, method).await;
        assert!(made.error.is_none(), "{graph}: {:?}", made.refusal_text());
    }

    let lines: String = (0..LINES)
        .map(|n| format!("<http://ex/s{n}> <http://ex/p> \"value {n}\" .\n"))
        .collect();
    let body = lines.into_bytes();
    let sha256 = {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(&body))
    };
    for method in [
        Method::RdfStageChunk {
            stage_id: "large".into(),
            seq: 0,
            media_type: "application/n-triples".into(),
            body,
        },
        Method::RdfStageCommit {
            stage_id: "large".into(),
            graph: LARGE.into(),
            mode: "replace".into(),
            chunk_count: 1,
            sha256,
        },
    ] {
        let done = send(&state, (OWNER, TENANT, WRITES), LARGE, method).await;
        assert!(done.error.is_none(), "{:?}", done.refusal_text());
    }
    for graph in [LARGE, SMALL] {
        put(&state, graph, PII, serde_json::json!({"type": "Marking"})).await;
        for (id, mut row) in [
            ("doc-all", serde_json::json!({"_visibility": "public"})),
            (
                "doc-alice",
                serde_json::json!({"_owner": ALICE, "_visibility": "private"}),
            ),
            (
                "doc-bob",
                serde_json::json!({"_owner": BOB, "_visibility": "private"}),
            ),
            (
                "doc-shared",
                serde_json::json!({"_owner": BOB, "_visibility": "private", "_grants": [ALICE]}),
            ),
            (
                "doc-pii",
                serde_json::json!({
                    "_owner": OWNER, "_visibility": "public", "_markings": ["pii"],
                }),
            ),
        ] {
            row["type"] = "Doc".into();
            row["title"] = format!("{id} of {graph}").into();
            put(&state, graph, id, row).await;
        }
        link(&state, graph, "doc-alice", "doc-bob").await;
        link(&state, graph, "doc-alice", "doc-all").await;
        link(&state, graph, "doc-shared", "doc-pii").await;
    }
    let nodes = {
        let current = state.read().await;
        let entry = current.registry.loaded(LARGE).unwrap().unwrap();
        entry.core.node_count()
    };
    assert!(nodes > LINES, "the serving graph has {nodes} nodes");
    state
}

async fn ask(
    state: &State,
    who: (&str, &str, &[&str]),
    query: &str,
    named: &[&str],
    explain: bool,
) -> Result<SparqlResult, String> {
    let method = Method::Sparql {
        query: query.into(),
        base_iri: String::new(),
        type_convention: String::new(),
        explain,
        requires_packs: Vec::new(),
        latency_class: Default::default(),
        graph_media_type: None,
        default_graph_uris: Vec::new(),
        named_graph_uris: named.iter().map(|name| name.to_string()).collect(),
        graph: None,
    };
    let response = send(state, who, LARGE, method).await;
    if let Some(refusal) = response.refusal_text() {
        return Err(refusal);
    }
    match response.result {
        Some(ResultPayload::Raw(bytes)) => Ok(rmp_serde::from_slice(&bytes).unwrap()),
        other => panic!("expected a result, got {other:?}"),
    }
}

fn sorted(result: SparqlResult) -> Vec<String> {
    let rows = result.rows.iter().map(|row| {
        let cells = row
            .iter()
            .map(|cell| cell.as_ref().map_or("-".into(), |c| c.display_text()));
        cells.collect::<Vec<String>>().join(" ")
    });
    let mut rows: Vec<String> = rows.collect();
    rows.sort_unstable();
    rows
}

/// A join holds one of its sides in the budget, so the side it holds is a few rows here.
const QUERIES: [&str; 8] = [
    "SELECT (COUNT(*) AS ?n) WHERE { ?s ?p ?o }",
    "SELECT ?s ?p ?o WHERE { ?s ?p ?o FILTER(!CONTAINS(STR(?s), 'http://ex/')) }",
    "SELECT ?a ?b ?p ?o WHERE { { ?b ?p ?o } \
     { SELECT ?a ?b { ?a ?cites ?b FILTER(CONTAINS(STR(?cites), 'cites')) } } }",
    "SELECT ?o WHERE { <http://ex/s7> <http://ex/p> ?o }",
    "SELECT ?s ?o WHERE { ?s <http://ex/p> ?o } ORDER BY ?o LIMIT 5",
    "SELECT ?a ?b ?c WHERE { ?a ?p ?b FILTER(CONTAINS(STR(?p), 'cites')) \
     OPTIONAL { SELECT ?b ?c { ?b ?q ?c FILTER(CONTAINS(STR(?c), ' of ')) } } }",
    "SELECT ?g ?s ?o WHERE { GRAPH ?g { ?s ?p ?o FILTER(CONTAINS(STR(?o), ' of ')) } }",
    "ASK { ?s ?p 'value 1499' }",
];

// spec: MEDULLA-FEDERATED-QUERY-R768.5
#[tokio::test(flavor = "multi_thread")]
async fn the_store_answers_each_reader_as_its_view() {
    let dir = tempfile::tempdir().unwrap();
    let state = served(dir.path()).await;
    let reads: &[&str] = &["kg:read", "sparql:read"];
    let marked: &[&str] = &["kg:read", "sparql:read", PII];
    let mut answers = std::collections::BTreeMap::new();
    for who in [
        (OWNER, TENANT, reads),
        (OWNER, TENANT, marked),
        (ALICE, TENANT, reads),
        (ALICE, TENANT, marked),
        (BOB, TENANT, reads),
        (ALICE, "tenant-foreign", marked),
    ] {
        for named in [&[][..], &[SMALL], &[LARGE, SMALL]] {
            let mut stored = Vec::new();
            for query in QUERIES {
                stored.push(ask(&state, who, query, named, false).await.map(sorted));
            }
            // The proofs of rows need the views, which are kept from then on.
            let before = ask(&state, who, QUERIES[3], named, true).await.unwrap();
            let before = before.read_from.unwrap();
            assert_eq!(
                before.source,
                SparqlReadSource::Store,
                "{who:?} {named:?} {}",
                before.reason
            );
            for (query, stored) in QUERIES.iter().zip(stored) {
                // Another text, so that no kept answer is given.
                let query = format!("{query} # from the view");
                let view = ask(&state, who, &query, named, false).await.map(sorted);
                assert_eq!(stored, view, "{who:?} {named:?} {query}");
                assert!(stored.is_ok(), "{stored:?}");
                answers.insert((who.0, who.1, who.2.len(), named.len(), query), stored);
            }
            let again = format!("{} # again", QUERIES[3]);
            let after = ask(&state, who, &again, named, true).await.unwrap();
            let after = after.read_from.unwrap();
            assert_eq!(after.source, SparqlReadSource::View, "{who:?} {named:?}");
            // A write makes the kept views those of an older version, so the next round reads
            // the store again.
            let row = serde_json::json!({"type": "Doc", "_visibility": "public"});
            put(&state, LARGE, "doc-turn", row.clone()).await;
            put(&state, SMALL, "doc-turn", row).await;
        }
    }
    // The readers see different rows, so the comparison says something.
    let rows = |who: &str, tenant: &str, scopes: usize| {
        let key = (
            who,
            tenant,
            scopes,
            0,
            format!("{} # from the view", QUERIES[1]),
        );
        answers[&key].as_ref().unwrap().join("\n")
    };
    let (alice, bob) = (rows(ALICE, TENANT, 2), rows(BOB, TENANT, 2));
    assert!(
        alice.contains("doc-alice of") && !alice.contains("doc-bob of"),
        "{alice}"
    );
    assert!(
        bob.contains("doc-bob of") && !bob.contains("doc-alice of"),
        "{bob}"
    );
    assert!(!alice.contains("doc-pii of") && rows(ALICE, TENANT, 3).contains("doc-pii of"));
    assert!(!rows(ALICE, "tenant-foreign", 3).contains("doc-alice of"));
}

// spec: MEDULLA-FEDERATED-QUERY-R768.6
#[tokio::test(flavor = "multi_thread")]
async fn the_budget_decides_the_source_and_the_explanation_names_it() {
    let dir = tempfile::tempdir().unwrap();
    let state = served(dir.path()).await;
    let who = (ALICE, TENANT, &["kg:read", "sparql:read"][..]);
    let source = |explained: SparqlResult| explained.read_from.unwrap();
    // The graph of the request is large. With FROM the small one alone is read.
    let small = format!("SELECT ?s FROM <{SMALL}> WHERE {{ ?s ?p ?o }}");
    let read = source(ask(&state, who, &small, &[], true).await.unwrap());
    assert_eq!(read.source, SparqlReadSource::View, "{}", read.reason);
    let read = source(ask(&state, who, QUERIES[0], &[], true).await.unwrap());
    assert_eq!(read.source, SparqlReadSource::Store);
    assert!(
        read.reason
            .contains("sparql.read_max_bytes (1048576 bytes)"),
        "{}",
        read.reason
    );
    // The explanation has made the view, and a view that is there is read. Another text, so that
    // no kept answer is given.
    let again = format!("{} # again", QUERIES[0]);
    let read = source(ask(&state, who, &again, &[], true).await.unwrap());
    assert_eq!(read.source, SparqlReadSource::View, "{}", read.reason);
    // Another reader has no view, and an answer without proofs names no source.
    let bob = (BOB, TENANT, who.2);
    let plain = ask(&state, bob, QUERIES[0], &[], false).await.unwrap();
    assert!(plain.read_from.is_none());
    let read = source(ask(&state, bob, QUERIES[0], &[], true).await.unwrap());
    assert_eq!(
        read.source,
        SparqlReadSource::Store,
        "the query left no view"
    );
}

// spec: MEDULLA-FEDERATED-QUERY-R768.5
#[tokio::test(flavor = "multi_thread")]
async fn a_right_taken_away_during_the_read_gives_no_answer() {
    let dir = tempfile::tempdir().unwrap();
    let state = served(dir.path()).await;
    let who = (OWNER, TENANT, &["kg:read", "sparql:read"][..]);
    // A product of the graph with itself takes long enough for the change to come in between.
    let slow = "SELECT (COUNT(*) AS ?n) WHERE { { ?a ?p ?b } \
         { SELECT ?c { ?c <http://ex/p> ?d FILTER(CONTAINS(?d, 'value 1')) } } }";
    let read = {
        let state = Arc::clone(&state);
        tokio::spawn(async move { ask(&state, who, slow, &[], false).await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    if read.is_finished() {
        panic!("the read has to be running: {:?}", read.await);
    }
    state.write().await.isolation.register_agent(AgentIdentity {
        agent_id: OWNER.into(),
        role: AgentRole::Agent,
        teams: Vec::new(),
        roles: Vec::new(),
    });
    let refused = read.await.unwrap().unwrap_err();
    assert!(refused.contains("SNAPSHOT_UNAVAILABLE"), "{refused}");
}

/// Billions of solutions, of which a few are held.
const ENDLESS: &str = "SELECT (COUNT(*) AS ?n) WHERE { { ?a ?p ?b } \
     { SELECT ?c { ?c ?q ?d } LIMIT 300 } { SELECT ?e { ?e ?r ?f } LIMIT 300 } \
     { SELECT ?g { ?g ?t ?h } LIMIT 300 } }";

/// A question that ends when its request does.
fn endless(
    state: &State,
    cancel: &medulla_server_api::request_scope::RequestCancel,
) -> tokio::task::JoinHandle<Result<SparqlResult, String>> {
    let (state, cancel) = (Arc::clone(state), cancel.clone());
    tokio::spawn(medulla_server_api::request_scope::scope(
        cancel,
        async move { ask(&state, READS_ALL, ENDLESS, &[], false).await },
    ))
}

const READS_ALL: (&str, &str, &[&str]) = (OWNER, TENANT, &["kg:read", "sparql:read"]);

// spec: MEDULLA-FEDERATED-QUERY-R768.5
#[tokio::test(flavor = "multi_thread")]
async fn slow_reads_of_the_store_leave_the_others_their_threads() {
    let dir = tempfile::tempdir().unwrap();
    let state = served(dir.path()).await;
    let cancel = medulla_server_api::request_scope::RequestCancel::new();
    let slow: Vec<_> = (0..6).map(|_| endless(&state, &cancel)).collect();
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    for read in slow.iter() {
        assert!(!read.is_finished(), "the reads have to be running");
    }
    let soon = std::time::Duration::from_secs(10);
    // The other graph and the writers go on.
    let small = format!("SELECT ?s FROM <{SMALL}> WHERE {{ ?s ?p ?o }}");
    let read = tokio::time::timeout(soon, ask(&state, READS_ALL, &small, &[], false)).await;
    assert!(!read.unwrap().unwrap().rows.is_empty());
    let write = put(&state, LARGE, "beside", serde_json::json!({"type": "Doc"}));
    tokio::time::timeout(soon, write).await.unwrap();
    // Another person finds places, for half of them are not for the first one.
    let alice = (ALICE, TENANT, &["kg:read", "sparql:read"][..]);
    let read = tokio::time::timeout(soon, ask(&state, alice, QUERIES[0], &[], false)).await;
    assert!(!read.unwrap().unwrap().rows.is_empty());
    // One more read of the first person waits, and has a place when the slow reads end.
    let next = {
        let state = Arc::clone(&state);
        tokio::spawn(async move { ask(&state, READS_ALL, QUERIES[0], &[], false).await })
    };
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert!(!next.is_finished(), "all places of the person are taken");
    cancel.cancel();
    let answer = tokio::time::timeout(soon, next).await.unwrap().unwrap();
    assert!(!answer.unwrap().rows.is_empty());
    for read in slow {
        assert!(read.await.unwrap().is_err());
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R768.5
#[tokio::test(flavor = "multi_thread")]
async fn the_store_uses_its_space_again_when_a_long_read_has_ended() {
    let dir = tempfile::tempdir().unwrap();
    let state = served(dir.path()).await;
    let size = || {
        let files = std::fs::read_dir(dir.path().join("graphs")).unwrap();
        files
            .map(|file| file.unwrap().metadata().unwrap().len())
            .sum::<u64>()
    };
    let write = async |rounds: std::ops::Range<usize>| {
        for round in rounds {
            let text = format!("{round}").repeat(20_000);
            put(
                &state,
                LARGE,
                "often",
                serde_json::json!({"type": "Doc", "text": text}),
            )
            .await;
        }
    };
    let cancel = medulla_server_api::request_scope::RequestCancel::new();
    let read = endless(&state, &cancel);
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert!(!read.is_finished(), "the read has to be running");
    let before = size();
    write(1_000..1_300).await;
    let during = size();
    cancel.cancel();
    assert!(read.await.unwrap().is_err());
    // The thread ends at its next look at the request.
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    write(2_000..2_300).await;
    let after = size();
    println!("bytes before {before}, with the read open {during}, after it {after}");
    assert!(after <= during, "{before} {during} {after}");
}
