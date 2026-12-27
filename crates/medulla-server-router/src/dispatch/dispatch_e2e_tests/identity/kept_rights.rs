//! MEDULLA-IDENTITY-R760.29: a served write that waited commits on the rights its caller still
//! holds when the write is its turn.

use super::*;
use medulla_identity_core_types::acl::{
    AgentIdentity, AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector,
};
use medulla_kernel::test_rendezvous::RENDEZVOUS_TIMEOUT;
use medulla_server_api_knob_config::authority_context::TEST_MEMBER_SCOPES;

const WRITER: &str = "usr:writer";
const GRAPH: &str = "__commons__";
const MEMBER: &str = "shared-graph-member";

async fn durable_state() -> Arc<RwLock<ServerState>> {
    let state = durable_provisioned_state(&[WRITER]);
    let dir = medulla_server_api::api::dispatch_support::unique_temp_dir("medulla-kept-rights");
    state.write().await.persistence = Some(Arc::new(
        medulla_persistence::redb_backend::RedbBackend::open_with_shards_and_crypto(
            dir.to_string_lossy().into_owned(),
            256,
            1,
            &medulla_kernel::crypto::AtRestConfig::unencrypted()
                .with_txn_recovery_key(b"kept-rights-test-key"),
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

/// Let a member read and write `graph`.
async fn grant(state: &Arc<RwLock<ServerState>>, graph: &str) {
    for action in [RbacAction::Read, RbacAction::Write] {
        state.write().await.isolation.add_grant(Grant {
            role: MEMBER.to_string(),
            resource: ResourceSelector::Graph(graph.to_string()),
            action,
            effect: GrantEffect::Allow,
        });
    }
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
        async move { send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), method).await }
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
        let stored = tokio::time::timeout(RENDEZVOUS_TIMEOUT, async {
            while !stored_in_graph(state, stored_in, node).await {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await;
        if stored.is_err() {
            drop(held);
            panic!("the other steps are not stored: {:?}", sent.await);
        }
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
    let again = send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), add("n1")).await;
    assert_eq!(again.refusal_text(), None);
    assert!(stored(&state, "n1").await);

    // Without any role the graph itself is refused, at once and again.
    for _ in 0..2 {
        hold_roles(&state, &[MEMBER]).await;
        let refused = sent_and_waited(&state, add("n2"), &[]).await;
        let text = refused.refusal_text().unwrap_or_default();
        assert!(text.starts_with("ACCESS_DENIED"), "{text}");
        assert!(!text.contains("Sent again"), "the right is gone: {text}");
        let again = send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), add("n2")).await;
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
        let created = send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), created).await;
        assert_eq!(created.refusal_text(), None);
        grant(&state, graph_name).await;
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
    let repeated = report(send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), write()).await);
    assert!(repeated.errors.is_empty(), "{repeated:?}");
    for graph in graphs {
        let state = state.read().await;
        let core = &state.registry.get(graph).expect("the graph exists").core;
        assert_eq!(core.node_count(), 1, "{graph} holds the step once");
    }

    // Without any role each graph is refused by itself.
    hold_roles(&state, &[]).await;
    let refused = send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), write()).await;
    match refused.refusal_text() {
        Some(text) => assert!(text.starts_with("ACCESS_DENIED"), "{text}"),
        None => {
            let refused = report(refused);
            assert!(refused.results.is_empty(), "{refused:?}");
            for graph in graphs {
                let text = &refused.errors[graph];
                assert!(text.starts_with("ACCESS_DENIED"), "{text}");
            }
        }
    }
}

// spec: MEDULLA-IDENTITY-R760.29
#[tokio::test(flavor = "multi_thread")]
async fn a_graph_is_deleted_on_the_grant_that_ends_with_it_and_kept_when_that_is_withdrawn() {
    let state = durable_state().await;
    let create = |graph: &str| Method::CreateGraph {
        graph_name: graph.to_string(),
        graph_type: medulla_protocol_types_result_contract::support_04::GraphType::Tenant,
    };
    let delete = |graph: &str| Method::DeleteGraph {
        graph_name: graph.to_string(),
    };
    for graph in ["own-one", "own-two"] {
        let created = send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), create(graph)).await;
        assert_eq!(created.refusal_text(), None);
        grant(&state, graph).await;
    }
    // The only right on the graph is the grant that names it, and it ends with the graph.
    let deleted = send_method(
        &state,
        context(WRITER, TEST_MEMBER_SCOPES),
        delete("own-one"),
    )
    .await;
    assert_eq!(deleted.refusal_text(), None);
    assert!(state.read().await.registry.get("own-one").is_none());

    let refused = waited_for(&state, ("own-two", None), delete("own-two"), &[]).await;
    let text = refused.refusal_text().unwrap_or_default();
    assert!(text.starts_with("ACCESS_DENIED"), "{text}");
    assert!(state.read().await.registry.get("own-two").is_some());
}

// spec: MEDULLA-FEDERATED-QUERY-R749.4
#[tokio::test(flavor = "multi_thread")]
async fn a_graph_that_was_written_after_its_clean_up_was_decided_is_kept() {
    use medulla_kernel::kernel::dispatch_support::deleting_at_version;
    const MADE: &str = "urn:kept:made";
    let state = durable_state().await;
    let created = Method::CreateGraph {
        graph_name: MADE.to_string(),
        graph_type: medulla_protocol_types_result_contract::support_04::GraphType::Global,
    };
    let created = send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), created).await;
    assert_eq!(created.refusal_text(), None);
    grant(&state, MADE).await;
    let version = async || {
        let state = state.read().await;
        let entry = state.registry.get(MADE).expect("the graph");
        entry.core.version()
    };
    let decided_at = version().await;
    let operations = rmp_serde::to_vec_named(&serde_json::json!([
        {"op": "add_node", "id": "theirs", "properties": {"type": "Note"}}
    ]))
    .expect("encode");
    let write = Method::MultiGraphBatchUpdate {
        batches_msgpack: rmp_serde::to_vec_named(&[(MADE, operations)]).expect("encode"),
    };
    let written = send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), write).await;
    assert_eq!(written.refusal_text(), None);
    let delete = |at| {
        let method = Method::DeleteGraph {
            graph_name: MADE.to_string(),
        };
        deleting_at_version(
            at,
            send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), method),
        )
    };
    let kept = delete(decided_at).await;
    let text = kept.refusal_text().unwrap_or_default();
    assert!(text.starts_with("WRITE_CONFLICT: "), "{text}");
    assert!(stored_in_graph(&state, MADE, "theirs").await);
    let removed = delete(version().await).await;
    assert_eq!(removed.refusal_text(), None);
    assert!(!state.read().await.registry.exists(MADE));
}

// spec: MEDULLA-IDENTITY-R760.29
#[cfg(feature = "rdf")]
#[tokio::test(flavor = "multi_thread")]
async fn quads_that_waited_are_held_to_the_same_rights() {
    const NAMED: &str = "urn:kept:g";
    let state = durable_state().await;
    let quads = |node: &str| Method::AddTriples {
        turtle: String::new(),
        ntriples: String::new(),
        nquads: format!("<urn:kept:{node}> <urn:kept:p> <urn:kept:o> <urn:kept:g> .\n"),
        trig: String::new(),
        replace_named: false,
    };
    // The request makes the named graph; a member is let into it beforehand.
    grant(&state, NAMED).await;
    hold_roles(&state, &[MEMBER, "editor"]).await;
    let held = send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), quads("held")).await;
    assert_eq!(held.refusal_text(), None);
    let before = state
        .read()
        .await
        .registry
        .get(NAMED)
        .expect("the graph")
        .core
        .node_count();
    assert!(before > 0, "the quad is in the graph it names");
    let refused = waited_for(&state, (NAMED, None), quads("lost"), &[MEMBER]).await;
    let text = refused.refusal_text().unwrap_or_default();
    assert!(
        text.starts_with("WRITE_CONFLICT: the caller lost the role 'editor'"),
        "{text}"
    );
    let after = state
        .read()
        .await
        .registry
        .get(NAMED)
        .expect("the graph")
        .core
        .node_count();
    assert_eq!(after, before);
}

// spec: MEDULLA-FEDERATED-QUERY-R749.4
#[cfg(feature = "sparql-http")]
#[test]
fn quads_into_a_new_graph_the_caller_cannot_write_make_no_graph() {
    // The engine serves a request on a worker with this stack, and an unoptimized build needs it.
    let engine = tokio::runtime::Builder::new_multi_thread()
        .thread_stack_size(medulla_server::ENGINE_WORKER_STACK_BYTES)
        .enable_all()
        .build()
        .expect("the engine workers start");
    let served = engine.spawn(refused_quads_make_no_graph());
    engine.block_on(served).expect("the checks hold");
}

#[cfg(feature = "sparql-http")]
async fn refused_quads_make_no_graph() {
    use medulla_server_api::api::dispatch_support::SPARQL_HTTP_UPDATE_EVENT;
    let quads = |graph: &str| Method::AddTriples {
        turtle: String::new(),
        ntriples: String::new(),
        nquads: format!("<urn:kept:s> <urn:kept:p> <urn:kept:o> <{graph}> .\n"),
        trig: String::new(),
        replace_named: false,
    };
    let update = |graph: &str| Method::ApplyMutation {
        event_type: SPARQL_HTTP_UPDATE_EVENT.to_string(),
        query: format!(
            "INSERT DATA {{ GRAPH <urn:kept:mine> {{ <urn:kept:s> <urn:kept:p> <urn:kept:o> }} \
             GRAPH <{graph}> {{ <urn:kept:s> <urn:kept:p> <urn:kept:o> }} }}"
        ),
        idempotency_key: None,
    };
    let state = durable_state().await;
    grant(&state, "urn:kept:mine").await;
    type Way<'a> = &'a (dyn Fn(&str) -> Method + Sync);
    let ways: [(&str, Way<'_>); 2] = [("urn:kept:quads", &quads), ("urn:kept:update", &update)];
    for (graph, way) in ways {
        // The same answer again: the first one left nothing behind.
        for _ in 0..2 {
            let refused =
                send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), way(graph)).await;
            let text = refused.refusal_text().unwrap_or_default();
            assert!(
                text.contains("SPARQL_UPDATE_FORBIDDEN: ACCESS_DENIED: "),
                "{text}"
            );
            assert!(!text.contains("compensation"), "{text}");
            let state = state.read().await;
            assert!(!state.registry.exists(graph), "{graph} was made");
            assert!(
                !state.registry.exists("urn:kept:mine"),
                "a graph beside it was made"
            );
        }
        grant(&state, graph).await;
        let written = send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), way(graph)).await;
        assert_eq!(written.refusal_text(), None, "{graph}");
    }
}

fn verify() -> Method {
    let request = serde_json::json!({
        "schema_version": "1", "work_item_id": "work-item:absent", "capability": [0],
    });
    Method::VerifyWorkItemClaimCapability {
        request: serde_json::from_value(request).expect("a request"),
    }
}

/// A read that is answered in the turn of the writer is no unnamed work: it is answered, on the
/// rights its caller holds then.
// spec: MEDULLA-IDENTITY-R760.29
#[tokio::test(flavor = "multi_thread")]
async fn a_read_in_the_turn_of_the_writer_is_answered_on_the_rights_held_then() {
    let state = durable_state().await;
    hold_roles(&state, &[MEMBER, "editor"]).await;
    let answer = send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), verify()).await;
    assert_eq!(
        answer.refusal_text().as_deref(),
        Some("ACCESS_DENIED: WorkItem claim capability not verified")
    );
    let refused = sent_and_waited(&state, verify(), &[MEMBER]).await;
    let text = refused.refusal_text().unwrap_or_default();
    assert!(text.contains("the caller lost the role 'editor'"), "{text}");
}

/// The two writes a coordinator of their own answers, in a build with replication before the
/// request reaches the place where every other method is run.
#[cfg(feature = "sparql-http")]
fn coordinated(event_type: &str, node: &str) -> Method {
    use medulla_server_api::api::dispatch_support::SPARQL_HTTP_UPDATE_EVENT;
    let triple = format!("<urn:kept:{node}> <urn:kept:p> <urn:kept:o> .");
    let query = if event_type == SPARQL_HTTP_UPDATE_EVENT {
        format!("INSERT DATA {{ {triple} }}")
    } else {
        serde_json::json!({"media_type": "text/turtle", "mode": "merge", "body": triple})
            .to_string()
    };
    Method::ApplyMutation {
        event_type: event_type.to_string(),
        query,
        idempotency_key: None,
    }
}

// spec: MEDULLA-IDENTITY-R760.29
#[cfg(feature = "sparql-http")]
#[tokio::test(flavor = "multi_thread")]
async fn a_coordinated_rdf_write_is_held_to_the_same_rights() {
    use medulla_server_api::api::dispatch_support::{
        RDF_GRAPH_WRITE_EVENT, SPARQL_HTTP_UPDATE_EVENT,
    };
    for event in [SPARQL_HTTP_UPDATE_EVENT, RDF_GRAPH_WRITE_EVENT] {
        let state = durable_state().await;
        let send = |node| {
            send_method(
                &state,
                context(WRITER, TEST_MEMBER_SCOPES),
                coordinated(event, node),
            )
        };
        let is_stored = async |node: &str| stored(&state, &format!("<urn:kept:{node}>")).await;

        hold_roles(&state, &[MEMBER, "editor"]).await;
        assert_eq!(send("held").await.refusal_text(), None, "{event}");
        assert!(is_stored("held").await, "{event}");

        let refused = sent_and_waited(&state, coordinated(event, "lost"), &[MEMBER]).await;
        let text = refused.refusal_text().unwrap_or_default();
        assert!(
            text.starts_with("WRITE_CONFLICT: the caller lost the role 'editor'"),
            "{event}: {text}"
        );
        assert!(!is_stored("lost").await, "{event}");

        hold_roles(&state, &[MEMBER]).await;
        let refused = sent_and_waited(&state, coordinated(event, "gone"), &[]).await;
        let text = refused.refusal_text().unwrap_or_default();
        assert!(text.contains("ACCESS_DENIED: "), "{event}: {text}");
        assert!(!is_stored("gone").await, "{event}");
        let refused = send("never").await;
        let text = refused.refusal_text().unwrap_or_default();
        assert!(text.contains("ACCESS_DENIED: "), "{event}: {text}");
        assert!(!is_stored("never").await, "{event}");
    }
}

// spec: MEDULLA-IDENTITY-R760.29
/// The writer stops being a System identity at each point between two looks at the state, from
/// the arrival of its request until the write waits for its turn. A record of the governance is
/// written by a System identity only, so none may be stored.
#[tokio::test(flavor = "multi_thread")]
async fn what_was_judged_before_the_rights_changed_is_not_stored() {
    let site = format!("lock_graph:{GRAPH}");
    for turns in 0..200 {
        let state = durable_state().await;
        let stand = |role| AgentIdentity {
            agent_id: WRITER.to_string(),
            role,
            teams: Vec::new(),
            roles: vec![MEMBER.to_string()],
        };
        let system = stand(AgentRole::System);
        let registered = state.write().await.isolation.try_register_agent(system);
        registered.expect("the writer is a System identity");
        let lane = medulla_server_api_knob_config::routed_write_coalescer::lock_graph(GRAPH).await;
        let mut held = Arc::clone(&state).write_owned().await;
        let record = Method::AddNode {
            node_id: "approval-receipt:early".to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({
                "type": "ApprovalReceipt", "node_type": "ApprovalReceipt",
            }))
            .expect("encode"),
        };
        let sent = tokio::spawn({
            let state = Arc::clone(&state);
            async move { send_method(&state, context(WRITER, TEST_MEMBER_SCOPES), record).await }
        });
        for _ in 0..turns {
            held = medulla_kernel::test_rendezvous::one_turn(&state, held).await;
        }
        let changed = held.isolation.try_register_agent(stand(AgentRole::Agent));
        changed.expect("the writer is an agent now");
        let waited = medulla_observe::locks()
            .snapshot()
            .iter()
            .any(|row| row.name == site && row.waiters > 0);
        drop(held);
        drop(lane);
        let answer = tokio::time::timeout(RENDEZVOUS_TIMEOUT, sent)
            .await
            .expect("the write finishes once the graph is free")
            .expect("the write did not panic");
        let text = answer.refusal_text().unwrap_or_default();
        // Judged after the change, or stopped by it.
        assert!(
            text.starts_with("POLICY_DENIED") || text.starts_with("WRITE_CONFLICT"),
            "after {turns} turns: {text}"
        );
        assert!(!stored(&state, "approval-receipt:early").await, "{turns}");
        if waited {
            assert!(turns > 0, "the state was looked at before the write waited");
            return;
        }
    }
    panic!("the write never waited for the graph");
}
