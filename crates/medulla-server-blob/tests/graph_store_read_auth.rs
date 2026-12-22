//! MEDULLA-FEDERATED-QUERY-R740.2: a Graph Store HTTP read authenticates with the configured
//! bearer credential. An authorised GET returns the graph in the requested media type, and a
//! GET with no credential, a wrong one or a browser origin refuses before any graph is read.
// spec: MEDULLA-FEDERATED-QUERY-R740.2
#![cfg(feature = "sparql-http")]

use std::collections::HashMap;
use std::sync::Arc;

use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::http1::HttpMessage;
use medulla_server_auth::auth::BearerCredential;
use medulla_test_ambient_auth as _;
use tokio::sync::RwLock;

const SECRET: &str = "graph-read-secret";
const TOKEN: &str = "graph-read-bearer";
const ACTOR: &str = "graph-read-actor";
const GRAPH: &str = "https://example.test/g#frag%20one";

fn props(json: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&json).unwrap()
}

/// A state whose one graph holds the single edge `<http://ex/a> <http://ex/knows> <http://ex/b>`.
async fn state_with_graph() -> Arc<RwLock<ServerState>> {
    let mut state = ServerState::new_for_test(SECRET, ServerState::test_isolation(ACTOR));
    state
        .registry
        .create_graph(GRAPH, GraphType::Global, None)
        .unwrap();
    let core = state.registry.get(GRAPH).unwrap().core.clone();
    for id in ["<http://ex/a>", "<http://ex/b>"] {
        core.add_node(
            id.into(),
            props(serde_json::json!({"_shared_scope": "org"})),
        );
    }
    core.add_edge(
        "<http://ex/a>".into(),
        "<http://ex/b>".into(),
        props(serde_json::json!({"relationship": "http://ex/knows"})),
    )
    .unwrap();
    Arc::new(RwLock::new(state))
}

fn get(method: &str, authorization: Option<&str>, extra: &[(&str, &str)]) -> HttpMessage {
    let mut headers: HashMap<String, String> = HashMap::new();
    headers.insert("accept".into(), "application/n-triples".into());
    if let Some(value) = authorization {
        headers.insert("authorization".into(), value.to_string());
    }
    for (name, value) in extra {
        headers.insert((*name).into(), (*value).into());
    }
    HttpMessage {
        method: method.to_string(),
        // Direct naming percent-decodes the trailing segment into the graph name.
        target: "/rdf-graphs/https%3A%2F%2Fexample.test%2Fg%23frag%2520one".to_string(),
        version: "HTTP/1.1".to_string(),
        headers,
        body: Vec::new(),
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R740.6
#[tokio::test]
async fn an_authorised_get_returns_the_graph_and_an_unauthorised_one_refuses() {
    let state = state_with_graph().await;
    let bearer = Some(BearerCredential::Static(TOKEN.to_string()));
    let handle = |request: HttpMessage| {
        let state = state.clone();
        let bearer = bearer.clone();
        async move { medulla_server_blob::sparql_http::handle(&state, &bearer, request).await }
    };

    let header = format!("Bearer {TOKEN}");
    let (status, content_type, body) = handle(get("GET", Some(&header), &[])).await;
    assert_eq!(status, "200 OK", "{body}");
    assert_eq!(content_type, "application/n-triples");
    assert!(
        body.contains("<http://ex/a> <http://ex/knows> <http://ex/b>"),
        "{body}"
    );

    let (status, _, body) = handle(get("HEAD", Some(&header), &[])).await;
    assert_eq!(status, "200 OK");
    assert!(body.is_empty(), "HEAD carries no body");

    for (label, request) in [
        ("no credential", get("GET", None, &[])),
        (
            "wrong credential",
            get("GET", Some("Bearer not-the-token"), &[]),
        ),
        ("not a bearer", get("GET", Some(TOKEN), &[])),
    ] {
        let (status, _, body) = handle(request).await;
        assert_eq!(status, "403 Forbidden", "{label}");
        assert!(body.starts_with("ACCESS_DENIED"), "{label}: {body}");
        assert!(!body.contains("example.test"), "{label} leaks the graph");
    }

    let (status, _, _) = handle(get(
        "GET",
        Some(&header),
        &[("origin", "https://evil.test")],
    ))
    .await;
    assert_eq!(status, "403 Forbidden", "a browser origin refuses");

    // With no credential configured at all the read fails closed, whatever the caller sends.
    let none =
        medulla_server_blob::sparql_http::handle(&state, &None, get("GET", Some(&header), &[]))
            .await;
    assert_eq!(none.0, "403 Forbidden");
}
