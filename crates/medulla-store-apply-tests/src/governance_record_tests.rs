//! The row applier decides who writes a governance record, whatever way a commit came in
//! (MEDULLA-IDENTITY-R760.8): these commits enter at the store, past every earlier check.

use super::*;
use medulla_mutation_types::governance_record::RecordWrites;
use medulla_mutation_types::mutation_scope::{DurabilityDomain, MutationSurface};
use medulla_protocol_types::mutation_batch::{
    MutationBatch, MutationBatchCommit, MutationOperation, VersionExpectation,
};
use medulla_protocol_types::protocol::Method;
use medulla_store_apply::redb_store::mutation_fixtures::{batch, commit_at, open};

fn pack(value: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&value).unwrap()
}

fn add(id: &str, row: serde_json::Value) -> Method {
    Method::AddNode {
        node_id: id.into(),
        properties_msgpack: pack(row),
    }
}

fn edge(source: &str, target: &str) -> Method {
    Method::AddEdge {
        source_id: source.into(),
        target_id: target.into(),
        properties_msgpack: pack(serde_json::json!({"relationship": "about"})),
    }
}

fn operations(value: serde_json::Value) -> Method {
    Method::BatchUpdate {
        operations_msgpack: pack(value),
    }
}

/// Commit `methods` at `version`, marked `records`, or as a batch that was never marked.
fn commit(
    shard: &Shard,
    name: &str,
    version: u64,
    methods: Vec<Method>,
    records: Option<RecordWrites>,
) -> Result<MutationBatchCommit, String> {
    let mut batch: MutationBatch = batch(name, name);
    batch.version_expectation = VersionExpectation::Graph(version);
    batch.operations = methods
        .into_iter()
        .enumerate()
        .map(|(ordinal, method)| MutationOperation {
            ordinal: ordinal as u32,
            surface: MutationSurface::Transaction,
            domain: DurabilityDomain::GraphRows,
            method,
        })
        .collect();
    batch
        .reseal_envelope(medulla_method_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .unwrap();
    if let Some(records) = records {
        batch.mark_record_writes(records);
    }
    commit_at(shard, &batch, None)
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn a_commit_that_is_not_admitted_writes_no_record_on_any_row_method() {
    let path = medulla_store::redb_store::temp_path("medulla-governance-record", "rows");
    let shard = open(&path);
    let seed = vec![
        add("rule-1", serde_json::json!({"type": "ApprovalRule"})),
        add("note-1", serde_json::json!({"type": "Note"})),
        add("note-2", serde_json::json!({"type": "Note"})),
        edge("rule-1", "note-1"),
    ];
    // The same rows are refused without the mark, and a refusal leaves the version as it is.
    assert!(commit(&shard, "unmarked-seed", 3, seed.clone(), None)
        .unwrap_err()
        .contains("POLICY_DENIED"));
    commit(&shard, "seed", 3, seed, Some(RecordWrites::ADMITTED)).unwrap();

    let writes = [
        add("new", serde_json::json!({"type": "ApprovalReceipt"})),
        add("approval-receipt:x", serde_json::json!({"type": "Note"})),
        add("rule-1", serde_json::json!({"type": "Note"})),
        Method::CompareAndSetNodeFields {
            node_id: "rule-1".into(),
            conditions_msgpack: pack(serde_json::json!({})),
            updates_msgpack: pack(serde_json::json!({"text": "changed"})),
        },
        Method::CompareAndSetNodeFields {
            node_id: "note-1".into(),
            conditions_msgpack: pack(serde_json::json!({})),
            updates_msgpack: pack(serde_json::json!({"type": "ApprovalRule"})),
        },
        Method::RemoveNode {
            node_id: "rule-1".into(),
        },
        edge("note-1", "rule-1"),
        Method::RemoveEdge {
            source_id: "rule-1".into(),
            target_id: "note-1".into(),
            relationship: None,
        },
        operations(serde_json::json!([
            {"op": "add_node", "id": "new", "properties": {"type": "ApprovalRule"}}
        ])),
        operations(serde_json::json!([
            {"op": "upsert_node", "id": "rule-1", "properties": {"text": "changed"}}
        ])),
        operations(serde_json::json!([{"op": "remove_node", "id": "rule-1"}])),
        operations(serde_json::json!([
            {"op": "add_edge", "source": "note-1", "target": "rule-1", "properties": {}}
        ])),
        operations(serde_json::json!([
            {"op": "remove_edge", "source": "rule-1", "target": "note-1"}
        ])),
        Method::ClearGraph,
    ];
    for (number, method) in writes.into_iter().enumerate() {
        for records in [None, Some(RecordWrites::REFUSED)] {
            let name = format!("refused-{number}-{}", records.is_some());
            let error = commit(&shard, &name, 4, vec![method.clone()], records)
                .expect_err("the applier refuses the record");
            assert!(error.contains("POLICY_DENIED"), "{number}: {error}");
        }
    }

    // Nothing changed: the next version is still free, and an ordinary row still commits.
    let note = add("note-2", serde_json::json!({"type": "Note", "text": "new"}));
    commit(&shard, "ordinary", 4, vec![note], None).unwrap();
    let removal = Method::RemoveNode {
        node_id: "rule-1".into(),
    };
    commit(
        &shard,
        "admitted-removal",
        5,
        vec![removal],
        Some(RecordWrites::ADMITTED),
    )
    .unwrap();
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn no_encoded_commit_states_that_it_may_write_records() {
    let mut marked = batch("marked", "marked");
    let plain = rmp_serde::to_vec_named(&marked).unwrap();
    marked.mark_record_writes(RecordWrites::ADMITTED);
    let encoded = rmp_serde::to_vec_named(&marked).unwrap();
    assert_eq!(encoded, plain);
    let decoded: MutationBatch = rmp_serde::from_slice(&encoded).unwrap();
    assert_eq!(decoded.record_writes(), RecordWrites::REFUSED);
}
