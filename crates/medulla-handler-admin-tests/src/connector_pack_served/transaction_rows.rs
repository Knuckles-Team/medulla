//! A transaction sees and changes only what its caller may, and owns the rows it creates.

use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_contracts::support_04::{GraphType, Response, ResultPayload};
use medulla_protocol_types::protocol::Method;
use serde_json::{json, Value};

use super::agent_library_projection::{
    member_role, register, tenant_graph, MEMBER, SCOPES, SECOND_MEMBER,
};
use medulla_handler_admin_test_harness::connector_pack_served::Served;

/// The private row of [`MEMBER`].
const PRIVATE: &str = "private";
/// A row of [`SECOND_MEMBER`].
const MINE: &str = "mine";

fn pack(value: Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&value).unwrap()
}

fn unpack(blob: &[u8]) -> Value {
    medulla_types::msgpack::decode_property_value(blob).unwrap()
}

fn add(id: &str, row: Value) -> Method {
    Method::AddNode {
        node_id: id.to_string(),
        properties_msgpack: pack(row),
    }
}

/// Two members of one tenant, each with a private row.
async fn seeded(served: &Served) {
    seeded_with(served, &[(MEMBER, PRIVATE), (SECOND_MEMBER, MINE)]).await;
}

/// A graph that holds one private row for each writer and id of `rows`.
async fn seeded_with(served: &Served, rows: &[(&str, &str)]) {
    register(served, MEMBER, vec![member_role()]).await;
    register(served, SECOND_MEMBER, vec![member_role()]).await;
    let create = Method::CreateGraph {
        graph_name: tenant_graph(),
        graph_type: GraphType::Tenant,
    };
    accepted("create", &served.call("create", create).await);
    for (agent, id) in rows.iter().copied() {
        let row = json!({"type": "Note", "_shared_scope": "private", "text": id});
        let written = direct(served, agent, &format!("seed:{id}"), add(id, row)).await;
        accepted(id, &written);
    }
}

fn accepted(label: &str, response: &Response) {
    assert!(response.error.is_none(), "{label}: {response:?}");
}

/// An idempotency key holds no space, so the ones of `key` are replaced.
async fn direct(served: &Served, agent: &str, key: &str, method: Method) -> Response {
    let key = key.replace(' ', "-");
    served
        .call_as_on(&tenant_graph(), agent, SCOPES, &key, method)
        .await
}

async fn core(served: &Served) -> Arc<GraphCore> {
    let state = served.state.read().await;
    let entry = state.registry.get(&tenant_graph()).expect("the graph");
    entry.core.clone()
}

/// Commit the operations that `stage` makes for a transaction id, as `agent`.
async fn transact(
    served: &Served,
    agent: &str,
    key: &str,
    stage: impl FnOnce(&str) -> Vec<Method>,
) -> Response {
    let begin = Method::BeginTxn {
        graph: Some(tenant_graph()),
        isolation: None,
    };
    let begun = direct(served, agent, &format!("{key}:begin"), begin).await;
    let Some(ResultPayload::String(txn_id)) = begun.result else {
        panic!("{key}: {begun:?}");
    };
    for (index, method) in stage(&txn_id).into_iter().enumerate() {
        let staged = direct(served, agent, &format!("{key}:stage:{index}"), method).await;
        accepted(key, &staged);
    }
    let commit = Method::Commit {
        txn_id,
        idempotency_key: Some(key.replace(' ', "-")),
    };
    direct(served, agent, &format!("{key}:commit"), commit).await
}

fn node(txn: &str, id: &str, row: Value) -> Method {
    Method::TxnAddNode {
        txn_id: txn.to_string(),
        node_id: id.to_string(),
        properties_msgpack: pack(row),
        graph: None,
    }
}

fn edge(txn: &str, source: &str, target: &str) -> Method {
    Method::TxnAddEdge {
        txn_id: txn.to_string(),
        source_id: source.to_string(),
        target_id: target.to_string(),
        properties_msgpack: pack(json!({"relationship": "ABOUT"})),
        graph: None,
    }
}

/// The operations of `case` on the row `id`.
fn staged(case: &str, txn: &str, id: &str) -> Vec<Method> {
    let txn_id = txn.to_string();
    let node_id = id.to_string();
    let vector = Method::TxnAddEmbedding {
        txn_id: txn_id.clone(),
        node_id: node_id.clone(),
        embedding: vec![1.0, 0.0, 0.0],
        graph: None,
    };
    let remove = Method::TxnRemoveNode {
        txn_id: txn_id.clone(),
        node_id: node_id.clone(),
        graph: None,
    };
    match case {
        "remove" => vec![remove],
        "remove in a cross-modal commit" => vec![remove, vector],
        "embedding" => vec![vector],
        "change" => vec![Method::TxnCas {
            txn_id,
            node_id,
            conditions_msgpack: pack(json!({})),
            updates_msgpack: pack(json!({"text": "changed"})),
            graph: None,
        }],
        "blob" => vec![Method::TxnBlobRef {
            txn_id,
            node_id,
            digest: "a".repeat(64),
            graph: None,
        }],
        "remove an edge" => vec![Method::TxnRemoveEdge {
            txn_id,
            source_id: MINE.to_string(),
            target_id: node_id,
            graph: None,
        }],
        "edge to" => vec![edge(txn, MINE, id)],
        "edge from" => vec![edge(txn, id, MINE)],
        "edge from a new row" => vec![
            node(txn, &format!("new:{case}"), json!({"type": "Note"})),
            edge(txn, &format!("new:{case}"), id),
        ],
        other => panic!("{other}"),
    }
}

// spec: MEDULLA-IDENTITY-R760.9
/// Every write of a transaction to a row its caller cannot read does and answers what the same
/// write does for a row that does not exist.
#[tokio::test]
async fn a_transaction_answers_for_an_unreadable_row_as_for_a_missing_one() {
    let served = Served::new();
    served.with_sealed_graph_persistence().await;
    seeded(&served).await;
    let core = core(&served).await;
    let before = core.get_node_properties(PRIVATE).expect("the private row");
    for case in [
        "remove",
        "remove in a cross-modal commit",
        "embedding",
        "change",
        "blob",
        "remove an edge",
        "edge to",
        "edge from",
        "edge from a new row",
    ] {
        // The same write to a row of its own is one the caller may make.
        let own = format!("own:{case}");
        let row = json!({"type": "Note", "_shared_scope": "private"});
        let seed = direct(&served, SECOND_MEMBER, &own, add(&own, row)).await;
        accepted(case, &seed);
        if case != "remove in a cross-modal commit" {
            let key = format!("{case}:own");
            let answer = transact(&served, SECOND_MEMBER, &key, |txn| staged(case, txn, &own));
            accepted(case, &answer.await);
        }

        let mut answers = Vec::new();
        for id in ["absent-row", PRIVATE] {
            let key = format!("{case}:{id}");
            let answer = transact(&served, SECOND_MEMBER, &key, |txn| staged(case, txn, id)).await;
            let text = format!("{:?}", (answer.result, answer.error, answer.error_detail));
            answers.push(text.replace(id, "ID"));
        }
        assert_eq!(answers[0], answers[1], "{case}");
        assert!(!answers[0].contains("ENGINE_UNAVAILABLE"), "{answers:?}");
        let after = core.get_node_properties(PRIVATE);
        assert_eq!(after.as_ref(), Some(&before), "{case}");
        assert!(core.get_edge_properties(MINE, PRIVATE).is_empty(), "{case}");
        assert!(core.get_edge_properties(PRIVATE, MINE).is_empty(), "{case}");
        assert!(
            core.semantic_store.read().get_embedding(PRIVATE).is_none(),
            "{case}"
        );
    }
}

// spec: MEDULLA-IDENTITY-R760.5
/// A transaction neither replaces a row of another member nor creates one in its name.
#[tokio::test]
async fn a_transaction_takes_and_names_no_row_of_another_member() {
    let served = Served::new();
    served.with_sealed_graph_persistence().await;
    seeded(&served).await;
    let core = core(&served).await;
    let before = core.get_node_properties(PRIVATE);

    let replace = transact(&served, SECOND_MEMBER, "replace", |txn| {
        vec![node(txn, PRIVATE, json!({"type": "Note", "text": "taken"}))]
    })
    .await;
    let refusal = replace.refusal_text().unwrap_or_default();
    assert!(refusal.contains("does not exist"), "{replace:?}");
    assert_eq!(core.get_node_properties(PRIVATE), before);

    let forged = transact(&served, SECOND_MEMBER, "forged", |txn| {
        vec![node(
            txn,
            "forged",
            json!({"type": "Note", "_owner_id": MEMBER}),
        )]
    })
    .await;
    let refusal = forged.refusal_text().unwrap_or_default();
    assert!(refusal.contains("ACCESS_DENIED"), "{forged:?}");
    assert!(!core.has_node("forged"));
}

/// The rows the store holds for the graph of the members.
async fn stored(served: &Served) -> std::collections::BTreeMap<String, Value> {
    let backend = served.state.read().await.persistence.clone().unwrap();
    let (snapshot, _) = backend
        .read_authoritative_graph_snapshot(&medulla_kernel::persist::sanitize(&tenant_graph()))
        .await
        .unwrap()
        .expect("the durable graph");
    let rows = snapshot.nodes.iter();
    rows.map(|(id, row)| (id.clone(), unpack(row))).collect()
}

// spec: MEDULLA-IDENTITY-R760.6
/// Whatever a member creates a node with, the store holds its plain agent id as the owner.
#[tokio::test]
async fn every_way_to_create_a_node_stores_the_agent_id_of_its_writer() {
    let served = Served::new();
    served.with_sealed_graph_persistence().await;
    seeded(&served).await;
    let row = || pack(json!({"type": "Note"}));
    let ways = [
        ("node", add("way:node", json!({"type": "Note"}))),
        (
            "node if absent",
            Method::CreateNodeIfAbsent {
                node_id: "way:absent".into(),
                properties_msgpack: row(),
            },
        ),
        (
            "batch",
            Method::BatchUpdate {
                operations_msgpack: pack(json!([{
                    "op": "add_node", "id": "way:batch", "properties": {"type": "Note"},
                }])),
            },
        ),
        (
            "Cypher",
            Method::CypherQuery {
                query: "CREATE (n:Note {id: 'way:cypher'})".into(),
                mode: medulla_protocol_types::protocol::CypherMode::Write,
                view: None,
            },
        ),
        (
            "SPARQL",
            Method::ApplyMutation {
                event_type: "TRIPLE_INSERT".into(),
                query: "INSERT DATA { <urn:way:sparql> <urn:way:text> \"one\" }".into(),
                idempotency_key: None,
            },
        ),
        (
            "triples",
            Method::AddTriples {
                turtle: String::new(),
                ntriples: "<urn:way:triples> <urn:way:text> \"one\" .\n".into(),
                nquads: String::new(),
                trig: String::new(),
                replace_named: false,
            },
        ),
    ];
    let mut before = stored(&served).await;
    for (way, method) in ways {
        accepted(way, &direct(&served, SECOND_MEMBER, way, method).await);
        let after = stored(&served).await;
        let created: Vec<_> = after
            .iter()
            .filter(|(id, _)| !before.contains_key(*id))
            .collect();
        assert!(!created.is_empty(), "{way} created no node");
        for (id, row) in created {
            assert_eq!(row["_owner_id"], SECOND_MEMBER, "{way}: {id}: {row}");
        }
        before = after;
    }
}

// spec: MEDULLA-IDENTITY-R760.6
/// The live row and the row a restart loads name the same owner: the agent id of the caller. The
/// owner changes and removes its row afterwards.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_row_of_a_transaction_keeps_its_owner_over_a_restart() {
    let served = Served::new();
    served.with_sealed_graph_persistence().await;
    seeded(&served).await;
    let core = core(&served).await;
    let private = || json!({"type": "Note", "_shared_scope": "private"});
    let graph_only = transact(&served, SECOND_MEMBER, "graph", |txn| {
        vec![node(txn, "own:graph", private())]
    });
    accepted("graph", &graph_only.await);
    let cross_modal = transact(&served, SECOND_MEMBER, "modal", |txn| {
        let mut plan = vec![node(txn, "own:modal", private())];
        plan.extend(staged("embedding", txn, "own:modal"));
        plan
    });
    accepted("modal", &cross_modal.await);
    let live = ["own:graph", "own:modal"].map(|id| core.get_node_properties(id).expect(id));

    let stopped = served.state.write().await.persistence.take().unwrap();
    stopped.shutdown();
    drop(stopped);
    served.with_sealed_graph_persistence().await;
    let backend = served.state.read().await.persistence.clone().unwrap();
    let (snapshot, version) = backend
        .read_authoritative_graph_snapshot(&medulla_kernel::persist::sanitize(&tenant_graph()))
        .await
        .unwrap()
        .expect("the durable graph");
    core.install_committed_snapshot(snapshot, version).unwrap();

    for (id, live) in ["own:graph", "own:modal"].into_iter().zip(live) {
        let loaded = core.get_node_properties(id).expect(id);
        assert_eq!(unpack(&loaded), unpack(&live), "{id}");
        assert_eq!(unpack(&loaded)["_owner_id"], SECOND_MEMBER, "{id}");
        let key = format!("change:{id}");
        let change = transact(&served, SECOND_MEMBER, &key, |txn| {
            staged("change", txn, id)
        });
        accepted(id, &change.await);
        let changed = core.get_node_properties(id).expect(id);
        assert_eq!(unpack(&changed)["text"], "changed", "{id}");
        let remove = Method::RemoveNode {
            node_id: id.to_string(),
        };
        let removed = direct(&served, SECOND_MEMBER, &format!("remove:{id}"), remove).await;
        accepted(id, &removed);
        assert!(!core.has_node(id), "{id}");
    }
}

// spec: MEDULLA-IDENTITY-R760.9
/// The commit that the SQL, Bolt and GraphQL sessions call judges the same rows.
#[tokio::test]
async fn a_session_commit_takes_no_row_of_another_member() {
    let served = Served::new();
    served.with_sealed_graph_persistence().await;
    seeded(&served).await;
    let core = core(&served).await;
    let before = core.get_node_properties(PRIVATE);
    let api = medulla_server_ops::api::query_txn::txn_seam(&served.state)
        .await
        .expect("the transaction seam");
    let tenant = medulla_types::tenant_identity::tenant_scope_of(
        medulla_handler_admin_test_harness::connector_pack_served::TENANT,
    );
    let plans = [
        ("replace", add(PRIVATE, json!({"type": "Note"}))),
        ("forge", add("forged", json!({"_owner_id": MEMBER}))),
        ("own", add("own", json!({"type": "Note"}))),
    ];
    for (key, method) in plans {
        let mut txn = medulla_server_api::txn::GraphTxnState::new(
            &core,
            medulla_server_api::txn::NewTxnArgs {
                graph: tenant_graph(),
                tenant_scope: tenant.clone(),
                begin_version: core.version(),
                isolation: medulla_server_api::txn::IsolationLevel::Snapshot,
                predicate: None,
                agent: SECOND_MEMBER.to_string(),
                now_ms: 1,
            },
        );
        txn.stage(&core, method, 1);
        let answer = api
            .commit_cross_modal_txn_with_nonce(
                &served.state,
                1,
                Some(SECOND_MEMBER),
                key,
                txn,
                None,
            )
            .await;
        assert_eq!(answer.is_ok(), key == "own", "{key}: {answer:?}");
    }
    assert_eq!(core.get_node_properties(PRIVATE), before);
    assert!(!core.has_node("forged"));
    let own = core.get_node_properties("own").expect("the own row");
    assert_eq!(unpack(&own)["_owner_id"], SECOND_MEMBER);
}

/// What a plan write-back and a belief anchored at `anchor` answer to the second member, in a
/// graph that holds `rows`.
async fn derived_from(anchor: &str, rows: &[(&str, &str)]) -> Vec<Response> {
    let served = Served::new();
    served.with_sealed_graph_persistence().await;
    seeded_with(&served, rows).await;
    let begin = Method::BeginTxn {
        graph: Some(tenant_graph()),
        isolation: None,
    };
    let begun = direct(&served, SECOND_MEMBER, "derive:begin", begin).await;
    let Some(ResultPayload::String(txn)) = begun.result else {
        panic!("{begun:?}");
    };
    let notes = medulla_query_types::wire::Op::Scan {
        label: "Note".into(),
    };
    let writeback = Method::TxnPlanWriteback {
        txn_id: txn.clone(),
        plan: medulla_query_types::wire::Plan::new(vec![notes]),
        anchor_id: anchor.to_string(),
        relationship: "ABOUT".into(),
        graph: None,
    };
    let belief = Method::TxnMaterializeBelief {
        txn_id: txn,
        node_id: anchor.to_string(),
        graph: None,
    };
    vec![
        direct(&served, SECOND_MEMBER, "derive:plan", writeback).await,
        direct(&served, SECOND_MEMBER, "derive:belief", belief).await,
    ]
}

// spec: MEDULLA-IDENTITY-R760.9
/// A derived write anchored at a row the caller may not read answers as in a graph without it.
#[tokio::test]
async fn a_derived_write_answers_for_an_unreadable_anchor_as_for_a_missing_one() {
    let own = (SECOND_MEMBER, MINE);
    for answer in derived_from(MINE, &[own]).await {
        accepted("own anchor", &answer);
    }
    let hidden = derived_from(PRIVATE, &[(MEMBER, PRIVATE), own]).await;
    let missing = derived_from(PRIVATE, &[own]).await;
    for (hidden, missing) in hidden.into_iter().zip(missing) {
        assert_eq!(missing.error.as_deref(), Some("NODE_NOT_FOUND"));
        assert_eq!(
            (hidden.error, hidden.error_detail),
            (missing.error, missing.error_detail)
        );
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R897
/// One server commits a transaction over several graphs in each of them.
#[tokio::test]
async fn a_transaction_over_several_graphs_commits_in_each_on_one_server() {
    let served = Served::new();
    served.with_sealed_graph_persistence().await;
    let graphs = ["span-a", "span-b", "span-c", "span-d"];
    for graph in graphs {
        let create = Method::CreateGraph {
            graph_name: graph.to_string(),
            graph_type: GraphType::Global,
        };
        accepted(
            graph,
            &served.call(&format!("create:{graph}"), create).await,
        );
    }
    let send = |key: String, method: Method| {
        let served = &served;
        async move {
            let admin = medulla_handler_admin_test_harness::connector_pack_served::ADMIN;
            served
                .call_as_on(graphs[0], admin, &["*"], &key, method)
                .await
        }
    };
    let begin = Method::BeginTxn {
        graph: Some(graphs[0].to_string()),
        isolation: None,
    };
    let begun = send("span:begin".into(), begin).await;
    let Some(ResultPayload::String(txn_id)) = begun.result else {
        panic!("{begun:?}");
    };
    for graph in graphs {
        let add = Method::TxnAddNode {
            txn_id: txn_id.clone(),
            node_id: "spanning".to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&json!({"type": "Note"})).unwrap(),
            graph: (graph != graphs[0]).then(|| graph.to_string()),
        };
        accepted(graph, &send(format!("span:add:{graph}"), add).await);
    }
    let commit = Method::Commit {
        txn_id,
        idempotency_key: Some("span:commit".to_string()),
    };
    accepted("commit", &send("span:commit".into(), commit).await);
    let state = served.state.read().await;
    for graph in graphs {
        let entry = state.registry.get(graph).expect("the graph");
        assert!(entry.core.has_node("spanning"), "{graph}");
    }
}

// spec: MEDULLA-IDENTITY-R760.9
/// A read inside an open transaction sees the rows its caller may read.
#[tokio::test]
async fn an_open_transaction_reads_only_the_rows_of_its_caller() {
    let served = Served::new();
    served.with_sealed_graph_persistence().await;
    seeded(&served).await;
    let begin = Method::BeginTxn {
        graph: Some(tenant_graph()),
        isolation: None,
    };
    let begun = direct(&served, SECOND_MEMBER, "read:begin", begin).await;
    let Some(ResultPayload::String(txn)) = begun.result else {
        panic!("{begun:?}");
    };
    let calls = std::sync::atomic::AtomicU64::new(0);
    let send = |method: Method| {
        let call = calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let served = &served;
        async move { direct(served, SECOND_MEMBER, &format!("read:{call}"), method).await }
    };
    let notes = || Method::TxnUql {
        txn_id: txn.clone(),
        text: "MATCH (:Note)".into(),
        params: Default::default(),
    };
    let ids = |answer: &Response| medulla_server::decode_uql_ids(answer);

    assert_eq!(ids(&send(notes()).await), [MINE]);

    // A row laid over a hidden one shows nothing, neither itself nor what the hidden one holds.
    let shared = json!({"type": "Note", "_shared_scope": "org"});
    accepted("own", &send(node(&txn, "staged", shared.clone())).await);
    accepted("over", &send(node(&txn, PRIVATE, shared)).await);
    let mut seen = ids(&send(notes()).await);
    seen.sort();
    assert_eq!(seen, [MINE, "staged"]);
}
