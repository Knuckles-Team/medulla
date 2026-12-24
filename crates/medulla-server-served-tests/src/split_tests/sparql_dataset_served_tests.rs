//! MEDULLA-FEDERATED-QUERY-R746: served `Method::Sparql` evaluates over a bounded set of
//! named graphs, read at one registry state, with the caller's policies applied to every
//! graph of the dataset.
//!
//! Every read goes through the real dispatch chokepoint (`dispatch_verified_request`) as a
//! verified context. The graphs are seeded on the registry's cores: the tests are about the
//! read path.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::support_01::SparqlResult;
use medulla_protocol_types_result_contract::support_04::{GraphType, Response, ResultPayload};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use tokio::sync::RwLock;

const SECRET: &str = "sparql-dataset-secret"; // sanitizer:ignore
const TENANT: &str = "tenant-dataset";
const READER: &str = "dataset-reader";
const EXEMPT: &str = "dataset-exempt";
const HOME: &str = "dataset-home";
const GA: &str = "http://ex/g/a";
const GB: &str = "http://ex/g/b";
const PEOPLE: &str = "http://ex/g/people";
const CLAIMS: &str = "http://ex/g/claims";
const CAT: &str = "http://ex/g/catalog";
const POL: &str = "http://ex/g/policy";
const CORE: &str = "https://knuckles-team.github.io/ontology/core#";

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

struct Served {
    state: Arc<RwLock<ServerState>>,
}

impl Served {
    async fn new(graphs: &[&str]) -> Self {
        let state = medulla_server::seams_install::new_state_for_test(
            SECRET,
            ServerState::test_isolation_for([READER.to_string(), EXEMPT.to_string()]),
        );
        let served = Self {
            state: Arc::new(RwLock::new(state)),
        };
        {
            let mut guard = served.state.write().await;
            for name in graphs.iter().copied().chain([HOME]) {
                guard
                    .registry
                    .create_graph(name, GraphType::Team, None)
                    .expect("graph created");
            }
        }
        served
    }

    async fn core(&self, graph: &str) -> Arc<GraphCore> {
        let guard = self.state.read().await;
        guard
            .registry
            .get(graph)
            .expect("graph exists")
            .core
            .clone()
    }

    async fn node(&self, graph: &str, id: &str, properties: serde_json::Value) {
        let core = self.core(graph).await;
        put(&core, id, properties);
    }

    async fn sparql(
        &self,
        agent: &str,
        query: &str,
        default_graph_uris: &[&str],
        named_graph_uris: &[&str],
    ) -> Response {
        let request = Request {
            id: next_id(),
            graph: HOME.into(),
            auth_token: String::new(),
            agent_id: Some(agent.into()),
            method: Method::Sparql {
                query: query.into(),
                base_iri: CORE.into(),
                type_convention: "camel".into(),
                explain: false,
                requires_packs: Vec::new(),
                latency_class: Default::default(),
                graph_media_type: None,
                default_graph_uris: default_graph_uris.iter().map(|s| s.to_string()).collect(),
                named_graph_uris: named_graph_uris.iter().map(|s| s.to_string()).collect(),
                graph: None,
            },
            trace_id: None,
        };
        let verified = VerifiedRequestContext::verified_for_test_with_scopes(
            agent,
            TENANT,
            &["kg:read", "sparql:read"],
        );
        Box::pin(
            medulla_server_router::dispatch::request_boundary::dispatch_verified_request(
                &self.state,
                request,
                verified,
            ),
        )
        .await
    }
}

fn put(core: &GraphCore, id: &str, properties: serde_json::Value) {
    let mut object = properties;
    object["node_type"] = object["type"].clone();
    core.put_node(
        id.to_string(),
        rmp_serde::to_vec_named(&object).expect("encodes"),
    );
}

fn rows(response: Response) -> SparqlResult {
    assert!(
        response.error.is_none(),
        "sparql failed: {:?}",
        response.refusal_text()
    );
    match response.result {
        Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice(&bytes).expect("a SparqlResult"),
        other => panic!("expected Raw(SparqlResult), got {other:?}"),
    }
}

fn column(result: &SparqlResult, var: &str) -> Vec<String> {
    let at = result.vars.iter().position(|v| v == var).expect("variable");
    let mut values: Vec<String> = result
        .rows
        .iter()
        .filter_map(|row| row[at].as_ref().map(|term| term.value.clone()))
        .collect();
    values.sort();
    values
}

fn local(value: &str) -> String {
    value
        .trim_matches(|c| c == '<' || c == '>')
        .trim_start_matches(CORE)
        .to_string()
}

// spec: MEDULLA-FEDERATED-QUERY-R746.2
#[tokio::test(flavor = "multi_thread")]
async fn two_writers_between_graphs_never_split_one_query_snapshot() {
    let served = Served::new(&[GA, GB]).await;
    let (ga, gb) = (served.core(GA).await, served.core(GB).await);
    put(&ga, "ctr", serde_json::json!({"type": "Counter", "n": 0}));
    put(&gb, "ctr", serde_json::json!({"type": "Counter", "n": 0}));
    // The writer always raises `ga` before `gb`, so at every registry state gb <= ga <= gb + 1.
    // A query that read `ga` first and `gb` after a later commit would see gb > ga.
    let stop = Arc::new(AtomicBool::new(false));
    let writer = {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut n = 0_u64;
            while !stop.load(Ordering::Relaxed) {
                n += 1;
                put(&ga, "ctr", serde_json::json!({"type": "Counter", "n": n}));
                put(&gb, "ctr", serde_json::json!({"type": "Counter", "n": n}));
                // A dataset that commits without a pause answers no query (each one retries a
                // bounded number of times), so the writer commits in bursts.
                if n.is_multiple_of(8) {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            }
        })
    };
    let query = format!(
        "SELECT ?a ?b WHERE {{ GRAPH <{GA}> {{ ?c <{CORE}n> ?a }} GRAPH <{GB}> {{ ?c <{CORE}n> ?b }} }}"
    );
    let mut answered = 0;
    for _ in 0..300 {
        let response = served.sparql(READER, &query, &[], &[]).await;
        if response.error.is_some() {
            // A dataset that kept committing for every attempt is retried by the caller.
            assert!(
                response
                    .refusal_text()
                    .unwrap_or_default()
                    .contains("retry"),
                "{:?}",
                response.refusal_text()
            );
            continue;
        }
        let result = rows(response);
        let (a, b) = (column(&result, "a"), column(&result, "b"));
        assert_eq!(a.len(), 1, "{result:?}");
        let (a, b): (u64, u64) = (a[0].parse().expect("number"), b[0].parse().expect("number"));
        assert!(b <= a && a <= b + 1, "torn read: ga={a} gb={b}");
        answered += 1;
    }
    stop.store(true, Ordering::Relaxed);
    medulla_kernel::test_rendezvous::join_bounded(writer, "dataset writer");
    assert!(answered > 0, "no query answered");
}

// spec: MEDULLA-FEDERATED-QUERY-R746.3
#[tokio::test(flavor = "multi_thread")]
async fn a_mask_policy_masks_a_value_read_through_a_named_graph() {
    let served = Served::new(&[PEOPLE]).await;
    served
        .node(
            PEOPLE,
            "person-1",
            serde_json::json!({"type": "Person", "pii": "person1@example.invalid"}),
        )
        .await;
    // The tenant's policy records live in the request graph: a registered marking and a
    // mask on it that exempts one principal.
    served
        .node(HOME, "marking:pii", serde_json::json!({"type": "Marking"}))
        .await;
    served
        .node(
            HOME,
            "policy-mask-pii",
            serde_json::json!({
                "type": "QueryPolicy", "kind": "mask", "tag": "pii",
                "method": "redact", "principals_exempt": [EXEMPT],
            }),
        )
        .await;
    let query = format!("SELECT ?pii WHERE {{ GRAPH <{PEOPLE}> {{ ?s <{CORE}pii> ?pii }} }}");

    let refused = served.sparql(READER, &query, &[], &[]).await;
    let text = refused.refusal_text().unwrap_or_default();
    assert!(
        text.contains("POLICY_SPARQL_MASK_UNSUPPORTED"),
        "a non-exempt principal never reads the clear value through a named graph: {text}"
    );
    assert!(!text.contains("person1@example.invalid"), "{text}");

    let clear = rows(served.sparql(EXEMPT, &query, &[], &[]).await);
    assert_eq!(column(&clear, "pii"), ["person1@example.invalid"]);
}

// spec: MEDULLA-FEDERATED-QUERY-R746.3
#[tokio::test(flavor = "multi_thread")]
async fn a_shape_policy_filters_a_row_that_came_from_a_named_graph() {
    let served = Served::new(&[CLAIMS]).await;
    for (id, status) in [("claim-ok", "published"), ("claim-draft", "draft")] {
        served
            .node(
                CLAIMS,
                id,
                serde_json::json!({"type": "Claim", "status": status}),
            )
            .await;
    }
    served
        .node(
            HOME,
            "policy:no-drafts",
            serde_json::json!({
                "type": "QueryPolicy", "kind": "shape", "effect": "filter",
                "shape_turtle": format!(
                    "@prefix sh: <http://www.w3.org/ns/shacl#> .\n@prefix : <{CORE}> .\n\
                     :NotDraft a sh:NodeShape ; sh:targetClass :Claim ;\n\
                     sh:not [ sh:property [ sh:path :status ; sh:hasValue \"draft\" ] ] .\n"
                ),
            }),
        )
        .await;
    let query = format!("SELECT ?s WHERE {{ GRAPH <{CLAIMS}> {{ ?s a <{CORE}Claim> }} }}");
    let result = rows(served.sparql(READER, &query, &[], &[]).await);
    let kept: Vec<String> = column(&result, "s").iter().map(|v| local(v)).collect();
    assert_eq!(kept, ["claim-ok"], "the draft claim is filtered");
}

// spec: MEDULLA-FEDERATED-QUERY-R746.2
#[tokio::test(flavor = "multi_thread")]
async fn dataset_parameters_and_clauses_name_the_same_graphs() {
    let served = Served::new(&[CAT, POL]).await;
    served
        .node(
            CAT,
            "item-1",
            serde_json::json!({"type": "Item", "label": "one"}),
        )
        .await;
    served
        .node(
            POL,
            "item-1",
            serde_json::json!({"type": "Item", "allowed": "yes"}),
        )
        .await;
    let by_clause = format!(
        "SELECT ?l ?a FROM <{CAT}> FROM NAMED <{POL}> WHERE {{ ?s <{CORE}label> ?l . \
         GRAPH <{POL}> {{ ?s <{CORE}allowed> ?a }} }}"
    );
    let by_parameter = format!(
        "SELECT ?l ?a WHERE {{ ?s <{CORE}label> ?l . GRAPH ?g {{ ?s <{CORE}allowed> ?a }} }}"
    );
    let from_clause = rows(served.sparql(READER, &by_clause, &[], &[]).await);
    let from_parameter = rows(served.sparql(READER, &by_parameter, &[CAT], &[POL]).await);
    assert_eq!(column(&from_clause, "l"), ["one"]);
    assert_eq!(column(&from_clause, "a"), ["yes"]);
    assert_eq!(column(&from_clause, "l"), column(&from_parameter, "l"));
    assert_eq!(column(&from_clause, "a"), column(&from_parameter, "a"));

    // `GRAPH ?g` ranges over the named set only: with nothing named it ranges over nothing.
    let none = rows(served.sparql(READER, &by_parameter, &[CAT], &[]).await);
    assert!(none.rows.is_empty(), "{none:?}");
}
