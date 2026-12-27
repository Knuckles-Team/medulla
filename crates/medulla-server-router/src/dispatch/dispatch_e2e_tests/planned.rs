//! MEDULLA-DURABLE-KERNEL-R956: a write that is planned from stored rows commits on the rows as
//! they are when it is its turn. Each test queues another write in front of the planned one.

use super::super::test_support::{durable_provisioned_state, send, verified};
use medulla_identity_core_types::acl::{Grant, GrantEffect, RbacAction};
use medulla_kernel::test_rendezvous::RENDEZVOUS_TIMEOUT;
use medulla_mutation_types::branch::{branch_target_graph, BranchRef};
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_server_api::state::ServerState;
use std::sync::Arc;
use tokio::sync::RwLock;

type State = Arc<RwLock<ServerState>>;

const WRITER: &str = "usr:planner";
const GRAPH: &str = "__commons__";
const TENANT: &str = "tenant-shared";

fn state() -> State {
    let state = durable_provisioned_state(&[WRITER]);
    let dir = medulla_server_api::api::dispatch_support::unique_temp_dir("medulla-planned");
    let store = medulla_persistence::redb_backend::RedbBackend::open(
        dir.to_string_lossy().into_owned(),
        256,
    );
    let backend = Arc::new(store.expect("open the test backend"));
    {
        let mut state = state.try_write().expect("a new state");
        state.persistence = Some(backend);
        state.persist_dir = Some(dir.to_string_lossy().into_owned());
    }
    state
}

async fn call(state: &State, method: Method) -> Response {
    send(
        state,
        verified(
            WRITER,
            medulla_server_api_knob_config::authority_context::TEST_MEMBER_SCOPES,
            &[],
        ),
        method,
    )
    .await
}

async fn done(state: &State, method: Method) -> serde_json::Value {
    let name = method.tag_name();
    value_of(name, call(state, method).await)
}

fn value_of(name: String, answer: Response) -> serde_json::Value {
    assert_eq!(answer.refusal_text(), None, "{name}");
    match answer.result {
        Some(ResultPayload::Json(value)) => value,
        Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice(&bytes).expect("a JSON answer"),
        _ => serde_json::Value::Null,
    }
}

fn node(id: &str, properties: serde_json::Value) -> Method {
    Method::AddNode {
        node_id: id.to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&properties).expect("encode"),
    }
}

async fn row(state: &State, id: &str) -> Option<serde_json::Value> {
    let state = state.read().await;
    let entry = state.registry.get(GRAPH).expect("the shared graph");
    let blob = entry.core.get_node_properties(id)?;
    Some(medulla_types::msgpack::decode_property_value(&blob).expect("a stored row"))
}

/// Send `planned` so that it plans on the rows as they are now, and commits right after `first`.
async fn overtaken_by(state: &State, first: Method, planned: Method) -> serde_json::Value {
    let name = planned.tag_name();
    let mut answers = queued(state, vec![first, planned]).await;
    let planned = answers.pop().expect("the planned write answered");
    assert_eq!(answers[0].refusal_text(), None, "the write in front");
    value_of(name, planned)
}

/// Let `writes` wait for the graph in this order, then free it, and return their answers.
async fn queued(state: &State, writes: Vec<Method>) -> Vec<Response> {
    let held = medulla_server_api_knob_config::routed_write_coalescer::lock_graph(GRAPH).await;
    let site = format!("lock_graph:{GRAPH}");
    let mut sent = Vec::new();
    for (before, method) in (0..).zip(writes) {
        let state = Arc::clone(state);
        let mut write = tokio::spawn(async move { call(&state, method).await });
        tokio::time::timeout(RENDEZVOUS_TIMEOUT, async {
            let waits = || {
                let sites = medulla_observe::locks().snapshot();
                let row = sites.iter().find(|row| row.name == site);
                row.map_or(0, |row| row.waiters)
            };
            while waits() <= before {
                if write.is_finished() {
                    panic!("answered before it waited: {:?}", (&mut write).await);
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the write waits for the graph");
        sent.push(write);
    }
    drop(held);
    let mut answers = Vec::new();
    for write in sent {
        let answer = tokio::time::timeout(RENDEZVOUS_TIMEOUT, write)
            .await
            .expect("the write finishes once the graph is free")
            .expect("the write did not panic");
        answers.push(answer);
    }
    answers
}

// spec: MEDULLA-INGEST-WORKER-R910.7
/// The batch reads the version when it is its turn and frees the graph while it is prepared, so
/// the write behind it commits before the batch does.
#[tokio::test(flavor = "multi_thread")]
async fn a_batch_that_was_overtaken_while_it_was_prepared_commits() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = state();
    let request = serde_json::json!({
        "connector": "action-source", "kind": "action_records", "mode": "delta",
        "strict_schema": false,
        "records": [], "relationships": [], "withdrawals": [],
        "extension": {"action_records": [{
            "idempotency_key": "call-1", "action_kind": "tool_call", "actor": WRITER,
            "used_facts": [], "no_inputs": "a fixed fee",
        }]},
        "provider_checkpoint": {
            "stream": "action", "position": {"page": 1},
            "watermark": "2026-11-13T00:00:00Z",
        },
        "expected_previous_checkpoint": null,
    });
    let batch = Method::SourceIngest {
        request: Box::new(serde_json::from_value(request).expect("a valid batch")),
        full: true,
    };
    let behind = node("behind", serde_json::json!({"type": "Note"}));
    let answers = queued(&state, vec![batch, behind]).await;
    for answer in &answers {
        assert_eq!(answer.refusal_text(), None, "{answer:?}");
    }
    assert!(row(&state, "behind").await.is_some());
    let state = state.read().await;
    let core = &state.registry.get(GRAPH).expect("the shared graph").core;
    let records = core.get_nodes_by_label("ActionRecord", 10);
    assert_eq!(records.len(), 1, "one record: {records:?}");
}

// spec: MEDULLA-DURABLE-KERNEL-R956
#[cfg(feature = "modality-serving")]
#[tokio::test(flavor = "multi_thread")]
async fn a_deletion_takes_the_chunk_that_was_derived_while_it_waited() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = state();
    done(
        &state,
        node("doc:1", serde_json::json!({"type": "Document"})),
    )
    .await;
    let derived = Method::BatchUpdate {
        operations_msgpack: rmp_serde::to_vec_named(&serde_json::json!([
            {"op": "add_node", "id": "doc:1:chunk", "properties": {"type": "DocumentChunk"}},
            {"op": "add_edge", "source": "doc:1:chunk", "target": "doc:1",
             "properties": {"relationship": "chunkOf"}},
        ]))
        .expect("encode"),
    };
    let request = medulla_query_types::document_ops::DocumentDeleteRequest {
        tenant: TENANT.to_string(),
        document_id: "doc:1".to_string(),
        max_nodes: None,
    };
    let deletion = Method::DocumentDelete {
        request: Box::new(request),
    };
    overtaken_by(&state, derived, deletion).await;
    assert_eq!(row(&state, "doc:1").await, None);
    assert_eq!(row(&state, "doc:1:chunk").await, None);
}

// spec: MEDULLA-DURABLE-KERNEL-R956
#[tokio::test(flavor = "multi_thread")]
async fn a_cleanup_keeps_a_node_that_was_put_on_hold_while_it_waited() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let policy = r#"{"age_ms":1,"batch":100,"holds":["legal_hold"]}"#;
    medulla_h_graph_gateway::graph_ops::retention_cleanup::install_policy_spec(policy.to_string())
        .expect("no test asked for the policy before");
    let state = state();
    let old = |id: &str| node(id, serde_json::json!({"type": "Document", "updated_at": 1}));
    done(&state, old("aged:1")).await;
    done(&state, old("aged:2")).await;
    let hold = serde_json::json!({
        "type": "Document", "updated_at": 1, "metadata": {"legal_hold": true}
    });
    let request = medulla_mutation_types::retention_cleanup::RetentionCleanupRunRequest {
        graph: GRAPH.to_string(),
        dry_run: false,
        cursor: None,
    };
    let cleanup = Method::RetentionCleanupRun { request };
    let report = overtaken_by(&state, node("aged:1", hold), cleanup).await;
    assert_eq!(report["held_legal_hold"], 1, "{report}");
    assert!(row(&state, "aged:1").await.is_some(), "{report}");
    assert_eq!(row(&state, "aged:2").await, None, "{report}");
}

// spec: MEDULLA-DURABLE-KERNEL-R956
#[tokio::test(flavor = "multi_thread")]
async fn a_trust_flag_keeps_what_was_written_on_its_asset_while_it_waited() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = state();
    let asset = "urn:asset:1";
    done(&state, node(asset, serde_json::json!({"type": "Dataset"}))).await;
    let shared = serde_json::json!({"type": "Dataset", "steward": "team:data"});
    let flag = Method::Stewardship {
        op: Box::new(
            medulla_catalog_source_types::stewardship::StewardshipOp::SetTrustFlag {
                asset: asset.to_string(),
                flag: "warning".to_string(),
                reason: "late".to_string(),
            },
        ),
    };
    overtaken_by(&state, node(asset, shared), flag).await;
    let stored = row(&state, asset).await.expect("the asset");
    assert_eq!(stored["steward"], "team:data", "{stored}");
    assert_eq!(stored["flag"], serde_json::json!(["warning"]), "{stored}");
}

// spec: MEDULLA-FEDERATED-QUERY-R749.4
#[tokio::test(flavor = "multi_thread")]
async fn a_branch_the_caller_cannot_write_makes_no_graph() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = state();
    let branch = BranchRef {
        tenant: TENANT.to_string(),
        graph: GRAPH.to_string(),
        name: "feature/closed".to_string(),
    };
    let created = Method::CreateBranch {
        tenant: branch.tenant.clone(),
        graph: branch.graph.clone(),
        name: branch.name.clone(),
        base_engine_version: None,
    };
    done(&state, created).await;
    let written = Method::BranchWrite {
        tenant: branch.tenant.clone(),
        graph: branch.graph.clone(),
        branch: branch.name.clone(),
        mutation: Box::new(node("n", serde_json::json!({"type": "Note"}))),
    };
    let refused = call(&state, written).await;
    let text = refused.refusal_text().unwrap_or_default();
    assert!(text.starts_with("ACCESS_DENIED: "), "{text}");
    let target = branch_target_graph(&branch);
    assert!(!state.read().await.registry.exists(&target), "{target}");
}

/// A new branch `name` of the shared graph that every member writes.
async fn cut_a_branch(state: &State, name: &str) -> BranchRef {
    let branch = BranchRef {
        tenant: TENANT.to_string(),
        graph: GRAPH.to_string(),
        name: name.to_string(),
    };
    let created = Method::CreateBranch {
        tenant: branch.tenant.clone(),
        graph: branch.graph.clone(),
        name: branch.name.clone(),
        base_engine_version: None,
    };
    done(state, created).await;
    let of_the_branch =
        medulla_identity_core_types::acl::ResourceSelector::Graph(branch_target_graph(&branch));
    for action in [RbacAction::Read, RbacAction::Write] {
        state.write().await.isolation.add_grant(Grant {
            role: "shared-graph-member".to_string(),
            resource: of_the_branch.clone(),
            action,
            effect: GrantEffect::Allow,
        });
    }
    branch
}

fn on_the_branch(branch: &BranchRef, mutation: Method) -> Method {
    Method::BranchWrite {
        tenant: branch.tenant.clone(),
        graph: branch.graph.clone(),
        branch: branch.name.clone(),
        mutation: Box::new(mutation),
    }
}

fn into_main(branch: BranchRef) -> Method {
    Method::BranchMerge {
        tenant: branch.tenant,
        graph: branch.graph,
        source: branch.name,
        target: medulla_mutation_types::branch::RESERVED_BRANCH_NAME.to_string(),
        merge_base: None,
        policy: None,
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R956
#[tokio::test(flavor = "multi_thread")]
async fn a_merge_into_main_sees_the_row_that_main_changed_while_it_waited() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = state();
    let version = |value: &str| node("n", serde_json::json!({"type": "Note", "text": value}));
    done(&state, version("base")).await;
    let branch = cut_a_branch(&state, "feature/planned").await;
    done(&state, on_the_branch(&branch, version("branch"))).await;
    let merge = into_main(branch);
    let receipt = overtaken_by(&state, version("main"), merge).await;
    let conflicts = receipt["conflicts"].as_array().map_or(0, Vec::len);
    assert_eq!(conflicts, 1, "both sides changed the row: {receipt}");
    let stored = row(&state, "n").await.expect("the row");
    assert_eq!(stored["text"], "main", "{stored}");
}

// spec: MEDULLA-BRANCH-MERGE-R012
#[tokio::test(flavor = "multi_thread")]
async fn a_merge_into_main_sees_the_edge_that_main_wrote_while_it_waited() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = state();
    let note = |id: &str| node(id, serde_json::json!({"type": "Note"}));
    let edge = |value: &str| {
        let image = serde_json::json!({"relationship": "knows", "text": value});
        Method::AddEdge {
            source_id: "a".to_string(),
            target_id: "b".to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&image).expect("an edge"),
        }
    };
    done(&state, note("a")).await;
    done(&state, note("b")).await;
    let branch = cut_a_branch(&state, "feature/edge").await;
    for written in [note("a"), note("b"), edge("branch")] {
        done(&state, on_the_branch(&branch, written)).await;
    }
    let receipt = overtaken_by(&state, edge("main"), into_main(branch)).await;
    let conflicts = receipt["conflicts"].as_array().map_or(0, Vec::len);
    assert_eq!(conflicts, 1, "both sides wrote the edge: {receipt}");
    let held = {
        let state = state.read().await;
        let entry = state.registry.get(GRAPH).expect("the shared graph");
        entry.core.get_edge_properties("a", "b")
    };
    let texts: Vec<_> = held
        .iter()
        .map(|image| medulla_types::msgpack::decode_property_value(image).expect("an edge"))
        .map(|image| image["text"].clone())
        .collect();
    assert_eq!(texts, ["main"]);
}
