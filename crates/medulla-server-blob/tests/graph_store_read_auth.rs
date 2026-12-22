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

/// A graph an import is still writing answers over HTTP as one that does not exist, on both
/// routes, and with every row once the import is over.
// spec: MEDULLA-FEDERATED-QUERY-R740.7
#[tokio::test]
async fn a_graph_under_import_answers_like_a_missing_one() {
    const MISSING: &str = "https://example.test/missing";
    let state = state_with_graph().await;
    let bearer = Some(BearerCredential::Static(TOKEN.to_string()));
    let header = format!("Bearer {TOKEN}");
    let read = |method: &str, target: String| {
        let mut request = get(method, Some(&header), &[]);
        request.target = target;
        let (state, bearer) = (state.clone(), bearer.clone());
        async move { medulla_server_blob::sparql_http::handle(&state, &bearer, request).await }
    };
    let encoded = |name: &str| {
        name.replace('%', "%25")
            .replace(':', "%3A")
            .replace('/', "%2F")
            .replace('#', "%23")
    };
    let store = |name: &str| format!("/rdf-graphs/{}", encoded(name));
    let query = |name: &str| {
        let graph = encoded(name);
        format!("/sparql?query=ASK%20%7B%20GRAPH%20%3C{graph}%3E%20%7B%20?s%20?p%20?o%20%7D%20%7D")
    };
    let mark = |import: Option<&str>| {
        let (state, import) = (state.clone(), import.map(str::to_string));
        async move { state.write().await.registry.set_importing(GRAPH, import) }
    };

    let open = read("GET", store(GRAPH)).await;
    assert_eq!(open.0, "200 OK", "{}", open.2);
    let asked = read("GET", query(GRAPH)).await;
    assert_eq!(asked.0, "200 OK", "{}", asked.2);
    assert!(asked.2.contains("true"), "{}", asked.2);

    mark(Some("import-a")).await;
    for method in ["GET", "HEAD"] {
        let (status, kind, body) = read(method, store(GRAPH)).await;
        let missing = read(method, store(MISSING)).await;
        assert_eq!(status, "404 Not Found", "{method}: {body}");
        assert_eq!((status, kind, body.replace(GRAPH, MISSING)), missing);
    }
    let (status, kind, body) = read("GET", query(GRAPH)).await;
    assert!(!body.contains("true"), "{body}");
    assert_eq!(
        (status, kind, body.replace(GRAPH, MISSING)),
        read("GET", query(MISSING)).await
    );

    mark(None).await;
    assert_eq!(read("GET", store(GRAPH)).await, open);
    assert_eq!(read("GET", query(GRAPH)).await, asked);
}
