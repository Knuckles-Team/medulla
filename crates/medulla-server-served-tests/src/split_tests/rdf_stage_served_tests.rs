//! MEDULLA-FEDERATED-QUERY-R747.3: the router reaches the stage handlers and a caller
//! without write access is refused on both methods.
//!
//! Every request goes through the real dispatch chokepoint (`dispatch_verified_request`).
//! The reader holds the write scope but no grant on the graph, so the refusal is about
//! the right on the graph, not about the scope.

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
        assert!(
            text.contains("ACCESS_DENIED: verified principal lacks Write access to graph"),
            "{text}"
        );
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

/// A served state whose graphs are stored, with the stage `s1` held for `GRAPH`.
async fn stored(dir: &std::path::Path) -> Arc<RwLock<ServerState>> {
    let state = served(dir).await;
    let graphs = dir.join("graphs");
    std::fs::create_dir_all(&graphs).unwrap();
    state.write().await.persistence = Some(Arc::new(
        medulla_persistence::redb_backend::RedbBackend::open(
            graphs.to_string_lossy().into_owned(),
            64,
        )
        .unwrap(),
    ));
    let held = send(&state, OWNER, 1, chunk(0)).await;
    assert!(held.error.is_none(), "{:?}", held.refusal_text());
    state
}

/// The commit of the one chunk of [`stored`].
fn right_commit() -> Method {
    use sha2::Digest;
    let Method::RdfStageChunk { body, .. } = chunk(0) else {
        unreachable!("a chunk")
    };
    Method::RdfStageCommit {
        stage_id: "s1".into(),
        graph: GRAPH.into(),
        mode: "replace".into(),
        chunk_count: 1,
        sha256: hex::encode(sha2::Sha256::digest(&body)),
    }
}

/// The record files of the stages held under `dir`.
fn records(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let list = |dir: &std::path::Path| -> Vec<_> {
        std::fs::read_dir(dir).map_or_else(
            |_| Vec::new(),
            |entries| entries.flatten().map(|entry| entry.path()).collect(),
        )
    };
    list(&dir.join("rdf-stage"))
        .iter()
        .flat_map(|principal| list(principal))
        .map(|stage| stage.join("state.json"))
        .collect()
}

/// Wait until the one stage under `dir` is in `state`.
async fn stage_is(dir: &std::path::Path, state: &str) {
    let named = format!("\"{state}\"");
    for _ in 0..2_000 {
        if records(dir)
            .iter()
            .any(|record| std::fs::read_to_string(record).is_ok_and(|text| text.contains(&named)))
        {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the stage never was {state}");
}

/// The stored rows are the new ones, no old row is in memory, and one change event went out.
async fn the_commit_is_seen(state: &Arc<RwLock<ServerState>>) {
    let current = state.read().await;
    let persistence = current.persistence.clone().unwrap();
    assert!(!current.registry.is_resident(GRAPH));
    #[cfg(feature = "streaming")]
    {
        use medulla_server_cdc::cdc::CdcStateExt;
        let read = current.cdc_hub().unwrap().read(GRAPH, 0, 10);
        assert_eq!(read.events.len(), 1, "one event for one commit");
    }
    drop(current);
    let (stored, _) = persistence
        .read_authoritative_graph_snapshot(&medulla_kernel::persist::sanitize(GRAPH))
        .await
        .unwrap()
        .unwrap();
    assert!(!stored.nodes.is_empty());
}

// spec: MEDULLA-FEDERATED-QUERY-R747.8
#[tokio::test(flavor = "multi_thread")]
async fn a_commit_whose_request_is_dropped_ends_whole_and_its_stage_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let state = stored(dir.path()).await;
    // Another writer holds the graph, so the commit waits past the deadline of its request.
    let lane = medulla_server_api_knob_config::routed_write_coalescer::lock_graph(GRAPH).await;
    let mut request = Box::pin(send(&state, OWNER, 2, right_commit()));
    tokio::select! {
        response = &mut request => panic!("answered early: {:?}", response.refusal_text()),
        () = stage_is(dir.path(), "Sealed") => {}
    }
    drop(request);

    // While it runs, the same commit is told that the stage is sealed.
    let again = send(&state, OWNER, 3, right_commit()).await;
    let text = again.refusal_text().expect("a refusal");
    assert!(
        text.contains("RDF_STAGE_STATE_ILLEGAL") && text.contains("Sealed"),
        "{text}"
    );

    drop(lane);
    stage_is(dir.path(), "Committed").await;
    // The event follows the stage.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    the_commit_is_seen(&state).await;
}

// spec: MEDULLA-FEDERATED-QUERY-R747.8
#[tokio::test(flavor = "multi_thread")]
async fn a_stage_does_not_expire_under_its_commit() {
    let dir = tempfile::tempdir().unwrap();
    let state = stored(dir.path()).await;
    let lane = medulla_server_api_knob_config::routed_write_coalescer::lock_graph(GRAPH).await;
    let mut request = Box::pin(send(&state, OWNER, 2, right_commit()));
    tokio::select! {
        response = &mut request => panic!("answered early: {:?}", response.refusal_text()),
        () = stage_is(dir.path(), "Sealed") => {}
    }

    // The stage is older than its time to live, and a chunk of another stage clears old ones.
    let record = records(dir.path()).remove(0);
    let mut held: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&record).unwrap()).unwrap();
    held["created_secs"] = 1.into();
    std::fs::write(&record, serde_json::to_vec(&held).unwrap()).unwrap();
    let Method::RdfStageChunk {
        media_type,
        body,
        seq,
        ..
    } = chunk(0)
    else {
        unreachable!("a chunk")
    };
    let other = Method::RdfStageChunk {
        stage_id: "s2".into(),
        seq,
        media_type,
        body,
    };
    let other = send(&state, OWNER, 3, other).await;
    assert!(other.error.is_none(), "{:?}", other.refusal_text());

    drop(lane);
    let answer = request.await;
    assert!(answer.error.is_none(), "{:?}", answer.refusal_text());
    stage_is(dir.path(), "Committed").await;
    the_commit_is_seen(&state).await;
}
