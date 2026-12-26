//! A whole graph image replaces every row past the row rules, so only the replay of an admitted
//! commit applies one (MEDULLA-IDENTITY-R763.2).

use super::*;
use medulla_mutation_types::governance_record::RecordWrites;
use medulla_mutation_types::mutation_scope::{DurabilityDomain, MutationSurface};
use medulla_protocol_types::mutation_batch::{
    MutationOperation, MutationStateDescriptor, VersionExpectation,
};
use medulla_protocol_types::protocol::Method;
use medulla_store_apply::redb_store::mutation_fixtures::{batch, open};
use sha2::{Digest, Sha256};

/// Commit an image of the named rows over `graph-a` at `version`.
fn commit_image(
    shard: &Shard,
    name: &str,
    version: u64,
    rows: &[(&str, serde_json::Value)],
    records: RecordWrites,
) -> Result<(), String> {
    let core = medulla_graph_core::graph::GraphCore::new();
    for (id, row) in rows {
        core.add_node(id.to_string(), rmp_serde::to_vec_named(row).unwrap());
    }
    let state = core.snapshot().to_msgpack().unwrap();
    let mut mutation = batch(name, name);
    mutation.version_expectation = VersionExpectation::Graph(version);
    mutation.operations = vec![MutationOperation {
        ordinal: 0,
        surface: MutationSurface::Query,
        domain: DurabilityDomain::GraphSnapshot,
        method: Method::ApplyMutation {
            event_type: "authoritative_state_operation".to_string(),
            query: "sha256:opaque".to_string(),
            idempotency_key: None,
        },
    }]
    .into();
    mutation.authoritative_state = Some(MutationStateDescriptor {
        algorithm: "sha256".to_string(),
        digest: hex::encode(Sha256::digest(&state)),
        source_graph_version: version,
        target_graph_version: version + 1,
    });
    mutation
        .reseal_envelope(medulla_method_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .unwrap();
    mutation.mark_record_writes(records);
    #[cfg(feature = "security")]
    let mut audit = medulla_store::redb_store::audit::AuditTailCache::new();
    commit_mutation_batch_state(
        shard,
        StateCommitInput {
            graph_fname: "graph-a",
            batch: &mutation,
            authoritative_state_msgpack: &state,
            result_msgpack: None,
            committed_at_ms: 101,
            audited: true,
            write_count: None,
            origin_method: None,
        },
        DurableCrypto::none(),
        #[cfg(feature = "security")]
        &mut audit,
    )
    .map(|_| ())
}

// spec: MEDULLA-IDENTITY-R763.2
#[test]
fn an_image_commits_only_as_the_replay_of_an_admitted_commit() {
    let path = medulla_store::redb_store::temp_path("medulla-graph-image", "admitted");
    let shard = open(&path);
    let planted = serde_json::json!({
        "node_type": "WorkItem", "status": "ready",
        "work_item_submitter": {"principal": "principal:other", "tenant": "tenant-a"}
    });
    let plain = || serde_json::json!({"a": 1});
    for (name, row, records) in [
        ("planted", planted.clone(), RecordWrites::REFUSED),
        ("plain", plain(), RecordWrites::REFUSED),
        ("system", plain(), RecordWrites::ADMITTED),
    ] {
        let error = commit_image(&shard, name, 3, &[("row", row)], records).unwrap_err();
        assert!(error.starts_with("POLICY_DENIED"), "{name}: {error}");
        assert!(
            read_one_node(&shard, "graph-a", "row", DurableCrypto::none())
                .unwrap()
                .is_none()
        );
    }
    commit_image(
        &shard,
        "replay",
        3,
        &[("row", planted)],
        RecordWrites::AS_STORED,
    )
    .unwrap();
    let kept = read_one_node(&shard, "graph-a", "row", DurableCrypto::none())
        .unwrap()
        .expect("the replayed row");
    let kept: serde_json::Value = decode_durable(&kept).unwrap();
    assert_eq!(kept["work_item_submitter"]["principal"], "principal:other");
}
