use medulla_protocol_types::protocol::Method;

use medulla_mutation_types::mutation_scope::*;
use medulla_protocol_types::mutation_batch::*;

fn graph_batch(identity: MutationScopeIdentity) -> MutationBatch {
    let mut batch = MutationBatch {
        graph_owner_tenant: None,
        schema_version: MUTATION_BATCH_VERSION,
        batch_id: "commit-validation".to_string(),
        envelope: crate::mutation_batch_tests::test_envelope(&identity, 7, "commit-validation-key"),
        identity,
        placement_epoch: 0,
        version_expectation: VersionExpectation::Graph(4),
        fencing_token: None,
        authoritative_state: None,
        operations: vec![MutationOperation {
            ordinal: 0,
            surface: MutationSurface::Graph,
            domain: DurabilityDomain::GraphRows,
            method: Method::RemoveNode {
                node_id: "node-a".to_string(),
            },
        }]
        .into(),
        outbox: Default::default(),
        created_at_ms: 10,
    };
    batch
        .reseal_envelope(medulla_method_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals its envelope over its final body");
    batch
}

fn graph_commit(status: MutationBatchStatus) -> MutationBatchCommit {
    let identity = MutationScopeIdentity::graph(
        ScopeTenantId::new("tenant-a").unwrap(),
        LogicalName::new("graph-a").unwrap(),
        IncarnationId::new("incarnation:commit-validation").unwrap(),
    );
    MutationBatchCommit {
        record: MutationBatchRecord {
            batch: graph_batch(identity.clone()),
            identity: identity.clone(),
            status,
            committed_version: if status == MutationBatchStatus::Committed {
                CommittedVersion::Graph {
                    source: 4,
                    target: 5,
                }
            } else {
                CommittedVersion::None
            },
            result_msgpack: None,
            committed_at_ms: 11,
        },
        identity,
        replayed: false,
    }
}

#[test]
fn commit_envelope_requires_a_complete_committed_record() {
    graph_commit(MutationBatchStatus::Committed)
        .validate()
        .unwrap();

    let error = graph_commit(MutationBatchStatus::Prepared)
        .validate()
        .unwrap_err();
    assert!(error.contains("must contain a committed receipt"));

    let mut wrong_version = graph_commit(MutationBatchStatus::Committed);
    wrong_version.record.committed_version = CommittedVersion::Native {
        source: 4,
        target: 5,
    };
    assert!(wrong_version.validate().is_err());

    let mut wrong_identity = graph_commit(MutationBatchStatus::Committed);
    wrong_identity.identity = MutationScopeIdentity::graph(
        ScopeTenantId::new("tenant-b").unwrap(),
        LogicalName::new("graph-a").unwrap(),
        IncarnationId::new("incarnation:commit-validation").unwrap(),
    );
    assert!(wrong_identity.validate().is_err());
}

#[test]
fn repository_top_up_has_one_reserved_outbox_parent_without_graph_operations() {
    let parent = graph_commit(MutationBatchStatus::Committed);
    let old = MutationOutboxRecord {
        schema_version: MUTATION_BATCH_VERSION,
        batch_id: parent.record.batch.batch_id.clone(),
        ordinal: 0,
        identity: parent.identity.clone(),
        committed_version: parent.record.committed_version,
        commit_sequence: Some(5),
        intent: MutationOutboxIntent {
            topic: REPOSITORY_ENRICHMENT_PENDING_TOPIC.into(),
            key: "old-source".into(),
            payload: vec![1, 2, 3],
            headers: Default::default(),
        },
        created_at_ms: 10,
    };
    let replacement = MutationOutboxIntent {
        topic: REPOSITORY_ENRICHMENT_PENDING_TOPIC.into(),
        key: "new-source".into(),
        payload: vec![4, 5, 6],
        headers: Default::default(),
    };
    let input = RepositoryEnrichmentTopUp {
        old_delivery: &old,
        policy_sequence: 3,
        revision_idempotency_key: "top-up-revision-3",
        replacement_intent: replacement,
        replacement_batch_id: "new-source",
        serving_principal: parent.record.batch.serving_principal(),
        graph_version: 5,
        placement_epoch: 3,
        fencing_token: 4,
        created_at_ms: 11,
    };
    let batch = MutationBatch::repository_enrichment_top_up(input).unwrap();
    assert!(batch.operations.is_empty());
    assert!(batch.is_repository_enrichment_top_up());
    batch.validate_write_budget().unwrap();

    let mut forged = batch.clone();
    forged.outbox[0]
        .headers
        .insert("actor".into(), "forged".into());
    assert!(forged.validate().is_err());
    let mut forged = batch.clone();
    forged.outbox[0].topic = "another.topic".into();
    assert!(forged.validate().is_err());
    let mut forged = batch.clone();
    forged.envelope = parent.record.batch.envelope;
    assert!(forged.validate().is_err());
    let mut forged = batch.clone();
    forged.outbox.clear();
    assert!(forged.validate().is_err());
    let mut forged = batch;
    forged.placement_epoch = 0;
    assert!(forged.validate().is_err());
}
