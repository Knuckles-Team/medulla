//! MEDULLA-IDENTITY-R760.29: a served write that waited commits on the rights its caller still
//! holds when the write is its turn.

use super::*;
use medulla_identity_core_types::acl::{
    AgentIdentity, AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector,
};
use medulla_kernel::test_rendezvous::RENDEZVOUS_TIMEOUT;

const WRITER: &str = "usr:writer";
const GRAPH: &str = "__commons__";
const MEMBER: &str = "shared-graph-member";

async fn durable_state() -> Arc<RwLock<ServerState>> {
    let state = durable_provisioned_state(&[WRITER]);
    let dir = medulla_server_api::api::dispatch_support::unique_temp_dir("medulla-kept-rights");
    state.write().await.persistence = Some(Arc::new(
        medulla_persistence::redb_backend::RedbBackend::open(
            dir.to_string_lossy().into_owned(),
            256,
        )
        .expect("open the test backend"),
    ));
    state
}

async fn hold_roles(state: &Arc<RwLock<ServerState>>, roles: &[&str]) {
    state
        .write()
        .await
        .isolation
        .try_register_agent(AgentIdentity {
            agent_id: WRITER.to_string(),
            role: AgentRole::Agent,
            teams: Vec::new(),
            roles: roles.iter().map(|role| (*role).to_string()).collect(),
        })
        .expect("the roles of the writer are stored");
}

fn add(node: &str) -> Method {
    Method::AddNode {
        node_id: node.to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({})).expect("encode"),
    }
}

/// Send `method` as the writer while another writer holds the graph, store `roles` for the
/// writer once the write waits, and let it go on.
async fn sent_and_waited(
    state: &Arc<RwLock<ServerState>>,
    method: Method,
    roles: &[&str],
) -> Response {
    waited_for(state, (GRAPH, None), method, roles).await
}

/// [`sent_and_waited`] for a write that waits for `graph`, once it stored the node `before`.
async fn waited_for(
    state: &Arc<RwLock<ServerState>>,
    (graph, before): (&str, Option<(&str, &str)>),
    method: Method,
    roles: &[&str],
) -> Response {
    let held = medulla_server_api_knob_config::routed_write_coalescer::lock_graph(graph).await;
    let mut sent = tokio::spawn({
        let state = Arc::clone(state);
        async move { send_method(&state, context(WRITER, &["*"]), method).await }
    });
    let site = format!("lock_graph:{graph}");
    tokio::time::timeout(RENDEZVOUS_TIMEOUT, async {
        while !medulla_observe::locks()
            .snapshot()
            .iter()
            .any(|row| row.name == site && row.waiters > 0)
        {
            if sent.is_finished() {
                panic!("answered before it waited: {:?}", (&mut sent).await);
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the write waits for the graph");
    if let Some((stored_in, node)) = before {
        tokio::time::timeout(RENDEZVOUS_TIMEOUT, async {
            while !stored_in_graph(state, stored_in, node).await {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the other steps are stored");
    }
    hold_roles(state, roles).await;
    drop(held);
    tokio::time::timeout(RENDEZVOUS_TIMEOUT, sent)
        .await
        .expect("the write finishes once the graph is free")
        .expect("the write did not panic")
}

async fn stored(state: &Arc<RwLock<ServerState>>, node: &str) -> bool {
    stored_in_graph(state, GRAPH, node).await
}

async fn stored_in_graph(state: &Arc<RwLock<ServerState>>, graph: &str, node: &str) -> bool {
    let state = state.read().await;
    let entry = state.registry.get(graph).expect("the graph exists");
    entry.core.has_node(node)
}

// spec: MEDULLA-IDENTITY-R760.29
#[tokio::test(flavor = "multi_thread")]
async fn a_write_that_waited_stores_nothing_for_a_caller_that_lost_a_right() {
    let state = durable_state().await;
    hold_roles(&state, &[MEMBER, "editor"]).await;
    // The writer still reaches the graph, by fewer roles than it was admitted on.
    let refused = sent_and_waited(&state, add("n1"), &[MEMBER]).await;
    let text = refused.refusal_text().unwrap_or_default();
    assert!(
        text.starts_with("WRITE_CONFLICT: the caller lost the role 'editor'"),
        "{text}"
    );
    assert!(!stored(&state, "n1").await);
    // The write sent again is judged on what is stored now, and does not meet itself.
    let again = send_method(&state, context(WRITER, &["*"]), add("n1")).await;
    assert_eq!(again.refusal_text(), None);
    assert!(stored(&state, "n1").await);

    // Without any role the graph itself is refused, at once and again.
    for _ in 0..2 {
        hold_roles(&state, &[MEMBER]).await;
        let refused = sent_and_waited(&state, add("n2"), &[]).await;
        let text = refused.refusal_text().unwrap_or_default();
        assert!(text.starts_with("ACCESS_DENIED"), "{text}");
        assert!(!text.contains("Sent again"), "the right is gone: {text}");
        let again = send_method(&state, context(WRITER, &["*"]), add("n2")).await;
        let text = again.refusal_text().unwrap_or_default();
        assert!(text.starts_with("ACCESS_DENIED"), "{text}");
    }
    assert!(!stored(&state, "n2").await);
}

// spec: MEDULLA-IDENTITY-R760.29
#[tokio::test(flavor = "multi_thread")]
async fn a_statement_that_waited_is_held_to_the_same_rights() {
    let state = durable_state().await;
    let create = || Method::CypherQuery {
        query: "CREATE (n:Note {id: 'c1'})".to_string(),
        mode: medulla_protocol_types::protocol::CypherMode::Write,
        view: None,
    };
    hold_roles(&state, &[MEMBER, "editor"]).await;
    let refused = sent_and_waited(&state, create(), &[MEMBER]).await;
    let text = refused.refusal_text().unwrap_or_default();
    assert!(
        text.starts_with("WRITE_CONFLICT: the caller lost the role 'editor'"),
        "{text}"
    );
    let gained = sent_and_waited(&state, create(), &[MEMBER, "editor"]).await;
    assert_eq!(gained.refusal_text(), None, "a role more refuses nothing");
}

// spec: MEDULLA-IDENTITY-R760.29
#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_lost_a_right_between_its_steps_says_what_is_stored_and_can_be_repeated() {
    use medulla_protocol_types_result_contract::result_contract::transactions::MultiGraphBatchReport;

    let state = durable_state().await;
    hold_roles(&state, &[MEMBER, "editor"]).await;
    let graphs = ["kept-one", "kept-two"];
    for graph_name in graphs {
        let created = Method::CreateGraph {
            graph_name: graph_name.to_string(),
            graph_type: medulla_protocol_types_result_contract::support_04::GraphType::Tenant,
        };
        let created = send_method(&state, context(WRITER, &["*"]), created).await;
        assert_eq!(created.refusal_text(), None);
        for action in [RbacAction::Read, RbacAction::Write] {
            state.write().await.isolation.add_grant(Grant {
                role: MEMBER.to_string(),
                resource: ResourceSelector::Graph(graph_name.to_string()),
                action,
                effect: GrantEffect::Allow,
            });
        }
    }
    let operations = rmp_serde::to_vec_named(&serde_json::json!([
        {"op": "add_node", "id": "step", "properties": {"type": "Note"}}
    ]))
    .expect("encode");
    let batches = graphs.map(|graph| (graph, operations.clone()));
    let write = || Method::MultiGraphBatchUpdate {
        batches_msgpack: rmp_serde::to_vec_named(&batches).expect("encode"),
    };
    let report = |response: Response| -> MultiGraphBatchReport {
        assert_eq!(response.refusal_text(), None);
        match response.result {
            Some(ResultPayload::Json(value)) => serde_json::from_value(value).expect("a report"),
            other => panic!("expected a report, got {other:?}"),
        }
    };
    let stopped = report(
        waited_for(
            &state,
            ("kept-two", Some(("kept-one", "step"))),
            write(),
            &[MEMBER],
        )
        .await,
    );
    assert!(stopped.results.contains_key("kept-one"), "{stopped:?}");
    let refusal = &stopped.errors["kept-two"];
    assert!(refusal.contains("lost the role 'editor'"), "{refusal}");
    assert!(!stored_in_graph(&state, "kept-two", "step").await);

    hold_roles(&state, &[MEMBER, "editor"]).await;
    let repeated = report(send_method(&state, context(WRITER, &["*"]), write()).await);
    assert!(repeated.errors.is_empty(), "{repeated:?}");
    for graph in graphs {
        let state = state.read().await;
        let core = &state.registry.get(graph).expect("the graph exists").core;
        assert_eq!(core.node_count(), 1, "{graph} holds the step once");
    }
}
