//! MEDULLA-DURABLE-KERNEL-R080.2: served `SupersedeEdge` refuses a missing or
//! closed prior edge with its registered code and leaves history unchanged.
//! MEDULLA-DURABLE-KERNEL-R078: the engine stamps transaction time and refuses an
//! inverted valid interval.
//! MEDULLA-DURABLE-KERNEL-R078.1: a node takes its transaction time from its commit, once.
#![cfg(all(feature = "server", feature = "security"))]

use crate::common;
use crate::test_support;

use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::{GraphType, Response};

const SECRET: &str = "bitemporal-served-secret";

fn state() -> test_support::SharedState {
    test_support::durable_state(SECRET, common::current_isolation())
}

async fn call(state: &test_support::SharedState, id: u64, graph: &str, method: Method) -> Response {
    test_support::dispatch(state, test_support::request(SECRET, id, graph, method)).await
}

async fn create_graph(state: &test_support::SharedState, id: u64, name: &str) -> Response {
    call(
        state,
        id,
        name,
        Method::CreateGraph {
            graph_name: name.to_string(),
            graph_type: GraphType::Global,
        },
    )
    .await
}

fn supersede_edge_method() -> Method {
    Method::SupersedeEdge {
        source_id: "a".to_string(),
        target_id: "b".to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({
            "relationship": "DISLIKES",
            "valid_from": 200,
            "tx_from": 250,
            "supersedes": "a:b:LIKES",
        }))
        .unwrap(),
        prior_source: "a".to_string(),
        prior_target: "b".to_string(),
        prior_relationship: "LIKES".to_string(),
        valid_at: 200,
        tx_now: 250,
    }
}

async fn edge_snapshot(
    state: &test_support::SharedState,
    graph: &str,
) -> (Vec<Vec<u8>>, Vec<String>, usize) {
    let core = state
        .read()
        .await
        .registry
        .get(graph)
        .expect("test graph must remain resident")
        .core
        .clone();
    (
        core.get_edge_properties("a", "b"),
        core.get_ledger(),
        core.edge_count(),
    )
}

async fn add_node(state: &test_support::SharedState, id: u64, graph: &str, node_id: &str) {
    let response = call(
        state,
        id,
        graph,
        Method::AddNode {
            node_id: node_id.to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({})).unwrap(),
        },
    )
    .await;
    assert!(response.error.is_none(), "AddNode {node_id}: {response:?}");
}

// spec: MEDULLA-DURABLE-KERNEL-R080.2
/// Verifies MEDULLA-DURABLE-KERNEL-R080.2: Supersession refuses a missing or closed prior edge.
#[tokio::test]
async fn second_supersession_refuses_with_edge_already_closed_and_history_is_unchanged() {
    let state = state();
    let graph = "bitemporal-r0802";
    assert!(create_graph(&state, 1, graph).await.error.is_none());
    add_node(&state, 2, graph, "a").await;
    add_node(&state, 3, graph, "b").await;

    let missing = call(&state, 4, graph, supersede_edge_method()).await;
    assert!(
        missing
            .refusal_text()
            .is_some_and(|text| text.starts_with("EDGE_NOT_FOUND")),
        "missing prior must refuse with EDGE_NOT_FOUND: {missing:?}"
    );
    let (empty, _, empty_count) = edge_snapshot(&state, graph).await;
    assert!(empty.is_empty(), "no successor may be added on refusal");
    assert_eq!(empty_count, 0);

    let prior = call(
        &state,
        5,
        graph,
        Method::AddEdge {
            source_id: "a".to_string(),
            target_id: "b".to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({
                "relationship": "LIKES",
                "valid_from": 100,
                "tx_from": 100,
            }))
            .unwrap(),
        },
    )
    .await;
    assert!(prior.error.is_none(), "AddEdge: {prior:?}");

    let first = call(&state, 6, graph, supersede_edge_method()).await;
    assert!(first.error.is_none(), "first SupersedeEdge: {first:?}");
    let after_first = edge_snapshot(&state, graph).await;
    assert_eq!(after_first.0.len(), 2, "prior stays beside the successor");

    let second = call(&state, 7, graph, supersede_edge_method()).await;
    assert!(
        second
            .refusal_text()
            .is_some_and(|text| text.starts_with("EDGE_ALREADY_CLOSED")),
        "closed prior must refuse with EDGE_ALREADY_CLOSED: {second:?}"
    );
    assert_eq!(edge_snapshot(&state, graph).await, after_first);
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn edge_blob(value: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&value).unwrap()
}

fn stamps(blob: &[u8]) -> serde_json::Value {
    medulla_types::msgpack::decode_property_value(blob).unwrap()
}

// spec: MEDULLA-DURABLE-KERNEL-R078
#[tokio::test]
async fn engine_stamps_tx_time_and_refuses_an_inverted_interval() {
    let state = state();
    let graph = "bitemporal-r078";
    assert!(create_graph(&state, 1, graph).await.error.is_none());
    add_node(&state, 2, graph, "a").await;
    add_node(&state, 3, graph, "b").await;

    let before = now_ms();
    for (id, props) in [
        (
            4,
            serde_json::json!({"relationship": "LIKES", "valid_from": 100, "tx_from": 1}),
        ),
        (
            5,
            serde_json::json!({"relationship": "KNOWS", "tx_from": 1}),
        ),
    ] {
        let added = call(
            &state,
            id,
            graph,
            Method::AddEdge {
                source_id: "a".to_string(),
                target_id: "b".to_string(),
                properties_msgpack: edge_blob(props),
            },
        )
        .await;
        assert!(added.error.is_none(), "AddEdge: {added:?}");
    }
    // The caller's tx_now is replaced by the engine clock before the method is logged.
    let invalidated = call(
        &state,
        6,
        graph,
        Method::InvalidateEdge {
            source_id: "a".to_string(),
            target_id: "b".to_string(),
            relationship: "LIKES".to_string(),
            invalid_at: 500,
            tx_now: 7,
        },
    )
    .await;
    assert!(
        invalidated.error.is_none(),
        "InvalidateEdge: {invalidated:?}"
    );
    let after = now_ms();

    let (blobs, ledger, edge_count) = edge_snapshot(&state, graph).await;
    let likes = stamps(&blobs[0]);
    let knows = stamps(&blobs[1]);
    let within = |value: &serde_json::Value| {
        let t = value.as_u64().expect("stamp is a number");
        (before..=after).contains(&t)
    };
    assert_eq!(likes["valid_from"], 100, "caller valid_from is kept");
    assert!(within(&likes["tx_from"]), "engine tx_from: {likes}");
    assert_eq!(likes["valid_until"], 500);
    assert!(within(&likes["tx_to"]), "engine tx_to: {likes}");
    assert_eq!(
        knows["valid_from"], knows["tx_from"],
        "valid_from defaults to tx_now"
    );
    assert!(within(&knows["tx_from"]), "engine tx_from: {knows}");

    // An inverted interval refuses and writes nothing.
    let inverted = call(
        &state,
        7,
        graph,
        Method::AddEdge {
            source_id: "a".to_string(),
            target_id: "b".to_string(),
            properties_msgpack: edge_blob(serde_json::json!({
                "relationship": "TRUSTS", "valid_from": 900, "valid_until": 800,
            })),
        },
    )
    .await;
    assert!(
        inverted
            .refusal_text()
            .is_some_and(|text| text.starts_with("VALIDITY_INVERTED")),
        "inverted AddEdge: {inverted:?}"
    );
    let too_early = call(
        &state,
        8,
        graph,
        Method::InvalidateEdge {
            source_id: "a".to_string(),
            target_id: "b".to_string(),
            relationship: "KNOWS".to_string(),
            invalid_at: 0,
            tx_now: 0,
        },
    )
    .await;
    assert!(
        too_early
            .refusal_text()
            .is_some_and(|text| text.starts_with("VALIDITY_INVERTED")),
        "inverted InvalidateEdge: {too_early:?}"
    );
    let (_, ledger_after, count_after) = edge_snapshot(&state, graph).await;
    assert_eq!((ledger_after, count_after), (ledger.clone(), edge_count));

    // Replaying the logged methods over a fresh core reproduces every stamp.
    let replayed = medulla_graph_core::graph::GraphCore::new();
    for node in ["a", "b"] {
        replayed.add_node(node.to_string(), edge_blob(serde_json::json!({})));
    }
    for entry in &ledger {
        let parts: Vec<&str> = entry.split('|').collect();
        match parts.as_slice() {
            ["ADD_EDGE", source, target, hex] => medulla_server_api::mutation_apply::apply(
                &replayed,
                &Method::AddEdge {
                    source_id: source.to_string(),
                    target_id: target.to_string(),
                    properties_msgpack: hex::decode(hex).unwrap(),
                },
            )
            .unwrap(),
            ["INVALIDATE_EDGE", source, target, relationship, invalid_at, tx_now] => {
                medulla_server_api::mutation_apply::apply(
                    &replayed,
                    &Method::InvalidateEdge {
                        source_id: source.to_string(),
                        target_id: target.to_string(),
                        relationship: relationship.to_string(),
                        invalid_at: invalid_at.parse().unwrap(),
                        tx_now: tx_now.parse().unwrap(),
                    },
                )
                .unwrap()
            }
            // A commit writes the changed edges of a pair as their removal and their new rows.
            ["REMOVE_EDGE", source, target] => {
                replayed.remove_edge(source.to_string(), target.to_string());
            }
            _ => {}
        }
    }
    assert_eq!(replayed.get_edge_properties("a", "b"), blobs);
}

const DOC: &str = "doc";

fn node_method(properties: serde_json::Value) -> Method {
    Method::AddNode {
        node_id: DOC.to_string(),
        properties_msgpack: edge_blob(properties),
    }
}

fn upsert_method(node_id: &str, properties: serde_json::Value) -> Method {
    Method::BatchUpdate {
        operations_msgpack: edge_blob(serde_json::json!([
            {"op": "upsert_node", "id": node_id, "properties": properties}
        ])),
    }
}

/// Send `method` under idempotency key `key` with the engine clock stopped at `at`. Every
/// attempt is a fresh signed request, so a repeated key is a retry of the same operation.
async fn call_at(
    state: &test_support::SharedState,
    graph: &str,
    at: u64,
    key: &str,
    method: Method,
) -> Response {
    static ATTEMPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let attempt = ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let request = common::signed_request_with_key(
        SECRET,
        attempt,
        graph,
        method,
        &format!("bitemporal-{}-{attempt}", std::process::id()),
        key,
    );
    medulla_kernel::kernel::dispatch_support::with_engine_clock_frozen_at(
        at,
        test_support::dispatch(state, request),
    )
    .await
}

/// The stored bytes of a node, which its resident and its durable row share.
async fn node_blob(
    state: &test_support::SharedState,
    graph: &str,
    node_id: &str,
) -> Option<Vec<u8>> {
    let (core, backend) = {
        let guard = state.read().await;
        (
            guard.registry.get(graph).expect("test graph").core.clone(),
            guard.persistence.clone().expect("a durable store"),
        )
    };
    let durable = backend
        .read_node_blocking(&medulla_kernel::persist::sanitize(graph), node_id)
        .expect("read the durable row");
    assert_eq!(core.get_node_properties(node_id), durable, "{node_id}");
    durable
}

fn refused_by_the_boundary(response: &Response) -> bool {
    response.error.as_deref() == Some("PARAMETER_INVALID")
        && response
            .error_detail
            .as_deref()
            .is_some_and(|detail| detail.contains("transaction time is assigned by the engine"))
}

// spec: MEDULLA-DURABLE-KERNEL-R078.1
#[tokio::test]
async fn a_node_takes_the_commit_transaction_time_once() {
    let state = state();
    let graph = "bitemporal-r0781";
    assert!(create_graph(&state, 1, graph).await.error.is_none());
    let start = now_ms();

    // Every carrier of a node write stamps its commit's time, and a retry of the same
    // operation answers the first outcome and leaves the first bytes.
    let plain = serde_json::json!({"type": "Doc", "text": "one", "valid_from": 5});
    let carriers = [
        ("add", DOC, node_method(plain.clone())),
        (
            "create",
            "created",
            Method::CreateNodeIfAbsent {
                node_id: "created".to_string(),
                properties_msgpack: edge_blob(plain.clone()),
            },
        ),
        ("upsert", "upserted", upsert_method("upserted", plain)),
    ];
    for (key, node_id, method) in carriers {
        let first = call_at(&state, graph, start, key, method.clone()).await;
        assert!(first.error.is_none(), "{key}: {first:?}");
        let stored = node_blob(&state, graph, node_id).await.expect("stored");
        let row = stamps(&stored);
        assert_eq!(row["tx_from"], start, "{key}: {row}");
        assert_eq!(row["valid_from"], 5, "{key}: valid time is the caller's");

        let retry = call_at(&state, graph, start + 5_000, key, method).await;
        assert!(retry.error.is_none(), "{key} retry: {retry:?}");
        assert_eq!(
            format!("{:?}", retry.result),
            format!("{:?}", first.result),
            "{key}: a retry returns the original outcome"
        );
        assert_eq!(node_blob(&state, graph, node_id).await, Some(stored));
    }

    // A new write of the node is a new transaction.
    let again = node_method(serde_json::json!({"type": "Doc", "text": "two"}));
    let rewritten = call_at(&state, graph, start + 7_000, "add-again", again).await;
    assert!(rewritten.error.is_none(), "{rewritten:?}");
    let row = stamps(&node_blob(&state, graph, DOC).await.expect("stored"));
    assert_eq!(row["tx_from"], start + 7_000);

    // An identical rewrite of a sealed record leaves its bytes, transaction time included.
    let sealed = || Method::AddNode {
        node_id: "sealed".to_string(),
        properties_msgpack: edge_blob(serde_json::json!({
            "type": "AnalysisSnapshot", "analysisDigest": "sha256:ab", "record": "{}",
        })),
    };
    let created = call_at(&state, graph, start, "seal", sealed()).await;
    assert!(created.error.is_none(), "{created:?}");
    let record = node_blob(&state, graph, "sealed").await.expect("stored");
    let same = call_at(&state, graph, start + 9_000, "seal-again", sealed()).await;
    assert!(same.error.is_none(), "identical rewrite: {same:?}");
    assert_eq!(node_blob(&state, graph, "sealed").await, Some(record));

    // A caller sets valid time only: naming transaction time refuses and stores nothing.
    for key in ["tx_from", "tx_to"] {
        let named = serde_json::json!({"type": "Doc", key: 1});
        for (carrier, method) in [
            (
                "add",
                Method::AddNode {
                    node_id: "refused".to_string(),
                    properties_msgpack: edge_blob(named.clone()),
                },
            ),
            (
                "create",
                Method::CreateNodeIfAbsent {
                    node_id: "refused".to_string(),
                    properties_msgpack: edge_blob(named.clone()),
                },
            ),
            ("upsert", upsert_method("refused", named.clone())),
        ] {
            let request_key = format!("refused-{carrier}-{key}");
            let refused = call_at(&state, graph, start, &request_key, method).await;
            assert!(
                refused_by_the_boundary(&refused),
                "{request_key}: {refused:?}"
            );
            assert_eq!(node_blob(&state, graph, "refused").await, None);
        }
        let updated = call_at(
            &state,
            graph,
            start,
            &format!("refused-cas-{key}"),
            Method::CompareAndSetNodeFields {
                node_id: DOC.to_string(),
                conditions_msgpack: edge_blob(serde_json::json!({})),
                updates_msgpack: edge_blob(serde_json::json!({key: 1})),
            },
        )
        .await;
        assert!(refused_by_the_boundary(&updated), "{key}: {updated:?}");
    }
    let row = stamps(&node_blob(&state, graph, DOC).await.expect("stored"));
    assert_eq!(row["tx_from"], start + 7_000, "a refusal changes nothing");
}

// spec: MEDULLA-DURABLE-KERNEL-R078.1
#[cfg(feature = "redb")]
#[tokio::test(flavor = "multi_thread")]
async fn restore_and_replay_keep_node_tx_from_byte_for_byte() {
    use medulla_persistence::AsRedb;

    let graph = "bitemporal-r0781-restore";
    let (dir, backend, state) = test_support::durable_graph_state(
        SECRET,
        "bitemporal-served-encryption-key",
        "bitemporal-restore",
        common::current_isolation(),
        graph,
    )
    .await;
    let start = now_ms();
    for (key, at, method) in [
        (
            "one",
            start,
            node_method(serde_json::json!({"type": "Doc"})),
        ),
        (
            "two",
            start + 1_000,
            upsert_method("upserted", serde_json::json!({"type": "Doc"})),
        ),
    ] {
        let written = call_at(&state, graph, at, key, method).await;
        assert!(written.error.is_none(), "{key}: {written:?}");
    }

    // An imported change set carries committed history: its transaction time is neither
    // stamped over nor refused.
    let version = {
        let guard = state.read().await;
        let version = guard.registry.get(graph).expect("graph").core.version();
        version
    };
    let imported = call_at(
        &state,
        graph,
        start + 2_000,
        "import",
        crate::write_conflict_two_writers::envelope(
            "bitemporal-import",
            "imported",
            serde_json::json!({"type": "Document", "tx_from": 42}),
            version,
        ),
    )
    .await;
    assert!(imported.error.is_none(), "import: {imported:?}");

    let mut committed = Vec::new();
    for (node_id, recorded) in [(DOC, start), ("upserted", start + 1_000), ("imported", 42)] {
        let blob = node_blob(&state, graph, node_id).await.expect("stored");
        assert_eq!(stamps(&blob)["tx_from"], recorded, "{node_id}");
        committed.push((node_id, blob));
    }

    // Replaying the committed writes over a fresh core gives the same bytes.
    let replayed = medulla_graph_core::graph::GraphCore::new();
    for (node_id, blob) in &committed {
        medulla_server_api::mutation_apply::apply(
            &replayed,
            &Method::AddNode {
                node_id: node_id.to_string(),
                properties_msgpack: blob.clone(),
            },
        )
        .unwrap();
        assert_eq!(replayed.get_node_properties(node_id).as_ref(), Some(blob));
    }

    // A backup restored into a fresh directory holds the same bytes.
    let bundle = dir.with_extension("bundle");
    let restored_dir = dir.with_extension("restored");
    let shards = {
        let live = backend.as_redb().expect("redb backend");
        live.backup(&bundle, "test-engine", 1_700_000_000, "bitemporal", &[])
            .expect("backup");
        live.shard_count()
    };
    medulla_persistence_shardops::backup::restore_bundle(&bundle, &restored_dir, shards, None)
        .expect("restore");
    let restored = test_support::open_redb_backend_sharded(
        restored_dir.to_string_lossy().into_owned(),
        shards,
    )
    .expect("open the restored store");
    for (node_id, blob) in &committed {
        assert_eq!(
            restored
                .read_node_blocking(&medulla_kernel::persist::sanitize(graph), node_id)
                .expect("read the restored row")
                .as_ref(),
            Some(blob),
            "{node_id}"
        );
    }
    restored.shutdown();
    for path in [&dir, &bundle, &restored_dir] {
        let _ = std::fs::remove_dir_all(path);
    }
}
