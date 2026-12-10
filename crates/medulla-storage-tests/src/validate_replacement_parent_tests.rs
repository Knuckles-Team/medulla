use medulla_mutation_types::mutation_scope::MutationOutboxRecord;
use medulla_mutation_types::{
    mutation_scope::CommittedVersion, mutation_scope::IncarnationId, mutation_scope::LogicalName,
    mutation_scope::MutationOutboxIntent, mutation_scope::MutationScopeIdentity,
    mutation_scope::ScopeTenantId,
};
use medulla_protocol_types::mutation_batch::MutationBatch;
use medulla_protocol_types::mutation_batch::MutationBatchRecord;
use medulla_protocol_types::mutation_batch::MutationBatchStatus;
use medulla_protocol_types::{
    mutation_batch::RepositoryEnrichmentTopUp, mutation_batch::REPOSITORY_ENRICHMENT_PENDING_TOPIC,
};
use medulla_storage::recovery::validate::*;

#[test]
fn replacement_outbox_is_bound_to_its_zero_operation_committed_parent() {
    let identity = MutationScopeIdentity::graph(
        ScopeTenantId::new("tenant-a").unwrap(),
        LogicalName::new("graph-a").unwrap(),
        IncarnationId::new("incarnation:replacement-parent").unwrap(),
    );
    let old = MutationOutboxRecord {
        schema_version: medulla_mutation_types::mutation_scope::MUTATION_BATCH_VERSION,
        batch_id: "old-source".into(),
        ordinal: 0,
        identity: identity.clone(),
        committed_version: CommittedVersion::Graph {
            source: 4,
            target: 5,
        },
        commit_sequence: Some(5),
        intent: MutationOutboxIntent {
            topic: REPOSITORY_ENRICHMENT_PENDING_TOPIC.into(),
            key: "old-source".into(),
            payload: vec![1],
            headers: Default::default(),
        },
        created_at_ms: 10,
    };
    let batch = MutationBatch::repository_enrichment_top_up(RepositoryEnrichmentTopUp {
        old_delivery: &old,
        policy_sequence: 2,
        revision_idempotency_key: "revision-2",
        replacement_intent: MutationOutboxIntent {
            topic: REPOSITORY_ENRICHMENT_PENDING_TOPIC.into(),
            key: "new-source".into(),
            payload: vec![2],
            headers: Default::default(),
        },
        replacement_batch_id: "new-source",
        serving_principal:
            "principal:sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        graph_version: 5,
        placement_epoch: 3,
        fencing_token: 7,
        created_at_ms: 11,
    })
    .unwrap();
    let committed = CommittedVersion::Graph {
        source: 5,
        target: 6,
    };
    let parent = MutationBatchRecord {
        identity,
        batch,
        status: MutationBatchStatus::Committed,
        committed_version: committed,
        result_msgpack: None,
        committed_at_ms: 12,
    };
    parent.validate().unwrap();
    let row = MutationOutboxRecord {
        schema_version: medulla_mutation_types::mutation_scope::MUTATION_BATCH_VERSION,
        batch_id: "new-source".into(),
        ordinal: 0,
        identity: parent.identity.clone(),
        committed_version: committed,
        commit_sequence: Some(6),
        intent: parent.batch.outbox[0].clone(),
        created_at_ms: 11,
    };
    assert!(outbox_row_is_bound(&row, &parent, "new-source", 0));
    let mut forged = row.clone();
    forged.intent.payload.push(3);
    assert!(!outbox_row_is_bound(&forged, &parent, "new-source", 0));
    assert!(!outbox_row_is_bound(&row, &parent, "old-source", 0));
    assert!(!outbox_row_is_bound(&row, &parent, "new-source", 1));
}
