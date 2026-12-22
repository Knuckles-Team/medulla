//! MEDULLA-FEDERATED-QUERY-R747.3: the router reaches the stage handlers and a caller
//! without write access is refused on both methods.
//!
//! Every request goes through the real dispatch chokepoint (`dispatch_verified_request`).
//! The reader holds the write scope but no grant on the graph, so the refusal is the graph
//! write check of the stage handlers, not the scope check.

use std::sync::Arc;

use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
use medulla_isolation::isolation::IsolationLayer;
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::support_04::{GraphType, Response};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use tokio::sync::RwLock;

const SECRET: &str = "rdf-stage-secret"; // sanitizer:ignore
const OWNER: &str = "stage-owner";
const READER: &str = "stage-reader";
const GRAPH: &str = "stage-owned";

fn isolation() -> IsolationLayer {
    let mut isolation = IsolationLayer::new();
    for (agent_id, role) in [(OWNER, AgentRole::System), (READER, AgentRole::Agent)] {
        isolation.register_agent(AgentIdentity {
            agent_id: agent_id.into(),
            role,
            teams: Vec::new(),
            roles: Vec::new(),
        });
    }
    isolation
}

async fn served(persist: &std::path::Path) -> Arc<RwLock<ServerState>> {
    let mut state = medulla_server::seams_install::new_state_for_test(SECRET, isolation());
    state
        .registry
        .create_graph(GRAPH, GraphType::Agent, Some(OWNER.into()))
        .unwrap();
    state.persist_dir = Some(persist.to_string_lossy().into_owned());
    Arc::new(RwLock::new(state))
}

async fn send(state: &Arc<RwLock<ServerState>>, who: &str, id: u64, method: Method) -> Response {
    let request = Request {
        id,
        graph: GRAPH.into(),
        auth_token: String::new(),
        agent_id: Some(who.into()),
        method,
        trace_id: None,
    };
    let verified = VerifiedRequestContext::verified_for_test_with_scopes(
        who,
        "tenant-stage",
        &["graph:write", "kg:read"],
    );
    Box::pin(
        medulla_server_router::dispatch::request_boundary::dispatch_verified_request(
            state, request, verified,
        ),
    )
    .await
}

fn chunk(seq: u32) -> Method {
    Method::RdfStageChunk {
        stage_id: "s1".into(),
        seq,
        media_type: "application/n-triples".into(),
        body: b"<http://ex/a> <http://ex/p> <http://ex/b> .\n".to_vec(),
    }
}

fn commit() -> Method {
    Method::RdfStageCommit {
        stage_id: "s1".into(),
        graph: GRAPH.into(),
        mode: "replace".into(),
        chunk_count: 1,
        sha256: "0".repeat(64),
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R747.3
#[tokio::test(flavor = "multi_thread")]
async fn a_caller_without_the_write_scope_is_refused_on_both_methods() {
    let dir = tempfile::tempdir().unwrap();
    let state = served(dir.path()).await;

    // The reader is refused on both methods, and nothing is staged.
    for (id, method) in [(1, chunk(0)), (2, commit())] {
        let response = send(&state, READER, id, method).await;
        let text = response.refusal_text().expect("a refusal");
        assert!(text.contains("SPARQL_UPDATE_FORBIDDEN"), "{text}");
    }
    assert!(!dir.path().join("rdf-stage").exists());

    // The owner reaches the handler: the chunk is held and the commit of a stage with a
    // wrong digest refuses by the stage code, so the router really reaches both arms.
    let held = send(&state, OWNER, 3, chunk(0)).await;
    assert!(held.error.is_none(), "{:?}", held.refusal_text());
    let refused = send(&state, OWNER, 4, commit()).await;
    let text = refused.refusal_text().expect("a refusal");
    assert!(text.contains("RDF_STAGE_DIGEST_MISMATCH"), "{text}");
}

async fn send_everything(state: &Arc<RwLock<ServerState>>, id: u64, method: Method) -> Response {
    let request = Request {
        id,
        graph: GRAPH.into(),
        auth_token: String::new(),
        agent_id: Some(OWNER.into()),
        method,
        trace_id: None,
    };
    let verified =
        VerifiedRequestContext::verified_for_test_with_scopes(OWNER, "tenant-stage", &["*"]);
    Box::pin(
        medulla_server_router::dispatch::request_boundary::dispatch_verified_request(
            state, request, verified,
        ),
    )
    .await
}

// spec: MEDULLA-FEDERATED-QUERY-R747.4
#[tokio::test(flavor = "multi_thread")]
async fn each_oversized_body_refuses_with_the_limit_and_the_alternative() {
    use medulla_server_api::rdf_body_bound::{
        inline_body_limit_bytes, oversized_body_refusal, STAGE_ALTERNATIVE,
    };
    let dir = tempfile::tempdir().unwrap();
    let state = served(dir.path()).await;
    let limit = inline_body_limit_bytes();
    let over = "a".repeat(usize::try_from(limit).unwrap() + 1);

    let write = Method::ApplyMutation {
        event_type: medulla_server_api::api::dispatch_support::RDF_GRAPH_WRITE_EVENT.into(),
        query: over.clone(),
        idempotency_key: None,
    };
    let cases = [
        (
            "AddTriples",
            "use RdfStageChunk",
            Method::AddTriples {
                turtle: over.clone(),
                ntriples: String::new(),
                nquads: String::new(),
                trig: String::new(),
                replace_named: false,
            },
        ),
        (
            "AddTriples",
            "use RdfStageChunk",
            Method::AddTriples {
                turtle: String::new(),
                ntriples: String::new(),
                nquads: over.clone(),
                trig: String::new(),
                replace_named: false,
            },
        ),
        (
            "AddTriples",
            "use RdfStageChunk",
            Method::AddTriples {
                turtle: String::new(),
                ntriples: String::new(),
                nquads: String::new(),
                trig: over.clone(),
                replace_named: false,
            },
        ),
        (
            "ShaclValidate",
            "use stored graph names",
            Method::ShaclValidate {
                shapes: None,
                data_graph: over.clone(),
                data_triples: None,
                data_graph_name: None,
                shapes_graph_name: None,
            },
        ),
        ("ApplyMutation", "use RdfStageChunk", write),
    ];
    for (id, (kind, alternative, method)) in (1..).zip(cases) {
        let response = send_everything(&state, id, method).await;
        let text = response.refusal_text().expect("a refusal");
        assert!(text.starts_with("RDF_BODY_TOO_LARGE"), "{kind}: {text}");
        assert!(text.contains(&limit.to_string()), "{kind}: {text}");
        assert!(text.contains(kind), "{kind}: {text}");
        assert!(text.contains(alternative), "{kind}: {text}");
    }
    // The graph-store write refuses with the message of the same builder.
    let store = oversized_body_refusal("graph-store write", over.len(), limit, STAGE_ALTERNATIVE);
    assert!(store.contains(&limit.to_string()) && store.contains("use RdfStageChunk"));
}
