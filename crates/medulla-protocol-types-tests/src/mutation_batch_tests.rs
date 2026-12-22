use medulla_mutation_types::mutation_scope::*;
use medulla_protocol_types::mutation_batch::*;
use medulla_protocol_types::protocol::Method;
use std::collections::BTreeMap;

const TEST_ACTOR: &str =
    "principal:sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// An operation envelope for a test batch on `identity`.
///
/// Built through the one public constructor, so a fixture cannot become a
/// second minting path: every field it does not name is this deployment's
/// documented constant, exactly as a producer with no verified request
/// carrier gets.
pub(crate) fn test_envelope(
    identity: &MutationScopeIdentity,
    request_id: u64,
    idempotency_key: &str,
) -> MutationEnvelope {
    MutationEnvelope::for_scope(
        CompiledScope {
            identity,
            actor: TEST_ACTOR,
            serving_principal: TEST_ACTOR,
            request_id,
            idempotency_key,
            nonce: medulla_types_contract::contract::Nonce::from_bytes([request_id as u8; 32]),
            now_ms: 10,
        },
        medulla_protocol_types::protocol_fixtures::change_envelope::compiled_batch_operation(),
    )
    .unwrap()
}

/// Grant the reserved-system capability an `Unversioned` batch requires.
pub(crate) fn grant_unversioned_capability(batch: &mut MutationBatch) {
    let MutationEnvelope::Operation(envelope) = &mut batch.envelope else {
        panic!("a maintenance batch has no caller capability to grant");
    };
    envelope
        .verified_capabilities
        .insert(MutationCapability::UnversionedSystemMutation);
}

fn graph_identity() -> MutationScopeIdentity {
    MutationScopeIdentity::graph(
        ScopeTenantId::new("tenant-a").unwrap(),
        LogicalName::new("graph-a").unwrap(),
        IncarnationId::new("incarnation:test:mutation-batch").unwrap(),
    )
}

fn batch() -> MutationBatch {
    let mut batch = MutationBatch {
        graph_owner_tenant: None,
        schema_version: MUTATION_BATCH_VERSION,
        batch_id: "batch-1".into(),
        envelope: test_envelope(&graph_identity(), 7, "idem-1"),
        identity: graph_identity(),
        placement_epoch: 3,
        version_expectation: VersionExpectation::Graph(9),
        fencing_token: Some(4),
        authoritative_state: None,
        operations: vec![MutationOperation {
            ordinal: 0,
            surface: MutationSurface::Transaction,
            domain: DurabilityDomain::GraphRows,
            method: Method::RemoveNode {
                node_id: "n".into(),
            },
        }],
        outbox: Vec::new(),
        created_at_ms: 10,
    };
    // Mint the envelope over the FINAL body, exactly as the compile path
    // does: `validate` refuses an envelope that covers other bytes.
    batch
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals");
    batch
}

#[test]
fn validates_contiguous_non_empty_batch() {
    batch().validate().unwrap();
    let mut invalid = batch();
    invalid.operations[0].ordinal = 1;
    invalid
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals its envelope over its final body");
    assert!(invalid.validate().unwrap_err().contains("not contiguous"));
}

#[test]
fn roundtrip_keeps_identity_fences_and_operation() {
    let original = batch();
    let bytes = rmp_serde::to_vec_named(&original).unwrap();
    let decoded: MutationBatch = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(decoded.schema_version, 1);
    assert_eq!(decoded.identity, original.identity);
    assert_eq!(decoded.version_expectation, VersionExpectation::Graph(9));
    assert_eq!(decoded.operations[0].domain, DurabilityDomain::GraphRows);
}

#[test]
fn prototype_wire_shape_is_quarantined_without_defaults_or_aliases() {
    let mut value = serde_json::to_value(batch()).unwrap();
    value["tenant"] = serde_json::json!("tenant-a");
    value["graph"] = serde_json::json!("graph-a");
    value["graph_incarnation_id"] = serde_json::json!("incarnation:prototype");
    assert!(serde_json::from_value::<MutationBatch>(value).is_err());

    let mut old = batch();
    old.schema_version = u16::MAX;
    assert!(old.validate().unwrap_err().contains("unsupported"));
}

#[test]
fn semantic_domain_serde_rejects_component_aliases() {
    assert_eq!(
        serde_json::to_value(DurabilityDomain::SemanticIndex).unwrap(),
        serde_json::json!("semantic_index")
    );
    for alias in ["semantic", "vector_index", "ann_index", "text_index"] {
        assert!(
            serde_json::from_value::<DurabilityDomain>(serde_json::json!(alias)).is_err(),
            "accepted non-canonical semantic domain {alias:?}"
        );
    }
}

#[test]
fn authoritative_state_requires_one_checked_graph_step() {
    let mut state_backed = batch();
    state_backed.authoritative_state = Some(MutationStateDescriptor {
        algorithm: "sha256".into(),
        digest: "0".repeat(64),
        source_graph_version: 9,
        target_graph_version: 11,
    });
    state_backed
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals its envelope over its final body");
    assert!(state_backed
        .validate()
        .unwrap_err()
        .contains("exactly source version plus one"));

    let state = state_backed.authoritative_state.as_mut().unwrap();
    state.source_graph_version = u64::MAX;
    state.target_graph_version = u64::MAX;
    state_backed.version_expectation = VersionExpectation::Graph(u64::MAX);
    state_backed
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals its envelope over its final body");
    assert!(state_backed.validate().unwrap_err().contains("overflow"));
}

#[test]
fn authoritative_state_accepts_current_and_persisted_legacy_row_deltas() {
    let mut state_backed = batch();
    state_backed.authoritative_state = Some(MutationStateDescriptor {
        algorithm: "sha256-row-delta-schema-sources".into(),
        digest: "0".repeat(64),
        source_graph_version: 9,
        target_graph_version: 10,
    });
    state_backed
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals its envelope over its final body");
    state_backed.validate().unwrap();
    state_backed.authoritative_state.as_mut().unwrap().algorithm = "sha256-row-delta-v2".into();
    state_backed
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals its envelope over its final body");
    state_backed.validate().unwrap();
    // The staged-commit digest chain of MEDULLA-DURABLE-KERNEL-R879.1.
    state_backed.authoritative_state.as_mut().unwrap().algorithm = "row-delta-segmented-v1".into();
    state_backed
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals its envelope over its final body");
    state_backed.validate().unwrap();
    state_backed.authoritative_state.as_mut().unwrap().algorithm =
        "sha256-row-delta-prototype".into();
    state_backed
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals its envelope over its final body");
    assert!(state_backed.validate().is_err());
}

/// The scope and the domain are two independent axes: the domain names the
/// operation family, the scope names the storage authority. A graph scope
/// must therefore carry the graph-authoritative families -- lifecycle,
/// control-plane, cross-modal, multi-graph -- because their version IS the
/// graph's OCC counter and no other counter exists for them. It must still
/// reject a store-authoritative domain, which has its own counter.
///
/// Both halves are asserted here. Accepting the first without the second
/// would silently let a blob or SQL write ride a graph's version.
#[test]
fn graph_scope_carries_graph_authoritative_domains_and_rejects_store_owned_ones() {
    for domain in [
        DurabilityDomain::GraphRows,
        DurabilityDomain::GraphSnapshot,
        DurabilityDomain::RdfDataset,
        DurabilityDomain::Lifecycle,
        DurabilityDomain::ControlPlane,
        DurabilityDomain::CrossModal,
        DurabilityDomain::MultiGraph,
        // Store-authoritative by DEFAULT, but legitimately graph-routed too:
        // `compile_methods` commits whatever it is handed through the graph
        // kernel, and broker state owns no store of its own.
        DurabilityDomain::SqlCatalog,
        DurabilityDomain::Broker,
    ] {
        let mut accepted = batch();
        accepted.operations[0].domain = domain;
        accepted
            .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
                [1_u8; 32],
            ))
            .expect("a fixture batch reseals its envelope over its final body");
        assert!(
            accepted.validate().is_ok(),
            "graph scope rejected graph-authoritative domain {domain:?}"
        );
    }

    for domain in [
        DurabilityDomain::BlobStore,
        DurabilityDomain::KvStore,
        DurabilityDomain::TimeSeries,
        DurabilityDomain::AnalyticsJob,
    ] {
        let mut rejected = batch();
        rejected.operations[0].domain = domain;
        rejected
            .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
                [1_u8; 32],
            ))
            .expect("a fixture batch reseals its envelope over its final body");
        let error = rejected
            .validate()
            .expect_err("graph scope accepted store-authoritative domain {domain:?}");
        assert!(
            error.contains("store-authoritative"),
            "unexpected rejection for {domain:?}: {error}"
        );
    }
}

/// RF-RULING-007. The blanket refusal of every `Native(SemanticIndex)` batch
/// is DELETED, not relaxed. It was vacuous and load-bearing at once: no
/// producer ever built a batch on that domain (`canonical.rs` classified
/// `AddEmbedding` into the graph domains), so it rejected nothing, while
/// making the semantic owner tables unreachable through the mutation kernel
/// at all -- the concrete blocker under the `medulla-ann` cutover.
///
/// A semantic write is now served on its own native scope, exactly like
/// every other store-authoritative domain.
#[test]
fn a_semantic_index_batch_is_served_on_its_own_native_scope() {
    let mut semantic = batch();
    semantic.identity = MutationScopeIdentity::native(
        ScopeTenantId::new("tenant-a").unwrap(),
        DurabilityDomain::SemanticIndex,
        LogicalName::new("binding-a").unwrap(),
        IncarnationId::new("incarnation:semantic:1").unwrap(),
    )
    .unwrap();
    semantic.version_expectation = VersionExpectation::Native(9);
    semantic.operations[0].domain = DurabilityDomain::SemanticIndex;
    semantic
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals its envelope over its final body");
    semantic.validate().unwrap();
}

/// What replaces the deleted guard at this layer: a semantic operation is
/// refused unless the batch's scope IS the semantic authority it names.
///
/// Both directions are asserted, because accepting either one alone would
/// let a semantic write ride some other authority's version counter:
/// a graph scope may not carry the store-authoritative semantic family, and
/// a native scope on a different domain may not carry it either. The
/// remaining half of the cross-binding proof -- that a handle bound to one
/// `(tenant, binding, generation)` cannot write another's rows -- is not
/// expressible here (an operation carries no binding) and is asserted at
/// admission, where the bound serving scope exists.
#[test]
fn a_semantic_operation_is_refused_outside_a_semantic_scope() {
    let mut graph_scoped = batch();
    graph_scoped.operations[0].domain = DurabilityDomain::SemanticIndex;
    graph_scoped
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals its envelope over its final body");
    assert!(graph_scoped
        .validate()
        .unwrap_err()
        .contains("store-authoritative"));

    let mut foreign_native = batch();
    foreign_native.identity = MutationScopeIdentity::native(
        ScopeTenantId::new("tenant-a").unwrap(),
        DurabilityDomain::KvStore,
        LogicalName::new("binding-a").unwrap(),
        IncarnationId::new("incarnation:kv:1").unwrap(),
    )
    .unwrap();
    foreign_native.version_expectation = VersionExpectation::Native(9);
    foreign_native.operations[0].domain = DurabilityDomain::SemanticIndex;
    foreign_native
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals its envelope over its final body");
    assert!(foreign_native
        .validate()
        .unwrap_err()
        .contains("does not match its operation"));
}

#[test]
fn unauthorized_unversioned_is_rejected() {
    let mut unversioned = batch();
    unversioned.identity = MutationScopeIdentity::native(
        ScopeTenantId::system(),
        DurabilityDomain::ControlPlane,
        LogicalName::new("cluster-bootstrap").unwrap(),
        IncarnationId::new("incarnation:bootstrap:1").unwrap(),
    )
    .unwrap();
    unversioned.operations[0].domain = DurabilityDomain::ControlPlane;
    unversioned
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals its envelope over its final body");
    unversioned.version_expectation = VersionExpectation::Unversioned;
    assert!(unversioned
        .validate()
        .unwrap_err()
        .contains("verified capability"));

    grant_unversioned_capability(&mut unversioned);
    unversioned.validate().unwrap();

    unversioned.identity = MutationScopeIdentity::native(
        ScopeTenantId::new("tenant-a").unwrap(),
        DurabilityDomain::ControlPlane,
        LogicalName::new("cluster-bootstrap").unwrap(),
        IncarnationId::new("incarnation:bootstrap:1").unwrap(),
    )
    .unwrap();
    assert!(unversioned.validate().is_err());
}

fn outbox(
    identity: MutationScopeIdentity,
    committed_version: CommittedVersion,
) -> MutationOutboxRecord {
    MutationOutboxRecord {
        schema_version: MUTATION_BATCH_VERSION,
        batch_id: "batch-1".into(),
        ordinal: 0,
        identity,
        committed_version,
        commit_sequence: None,
        intent: MutationOutboxIntent {
            topic: "engine.projection.rebuild".into(),
            key: "batch-1".into(),
            payload: Vec::new(),
            headers: BTreeMap::new(),
        },
        created_at_ms: 10,
    }
}

#[test]
fn outbox_requires_committed_version_matching_scope() {
    let graph = outbox(
        graph_identity(),
        CommittedVersion::Graph {
            source: 9,
            target: 10,
        },
    );
    graph.validate().unwrap();
    assert!(outbox(
        graph_identity(),
        CommittedVersion::Native {
            source: 9,
            target: 10,
        }
    )
    .validate()
    .is_err());
}

/// A batch whose method has declared field order different from its sorted key
/// order (`StoredQueryCall`: name, version, args vs args, name, version), so the
/// two payload byte forms give two different digests for one identical batch.
fn stored_query_call_batch() -> MutationBatch {
    let mut batch = MutationBatch {
        graph_owner_tenant: None,
        schema_version: MUTATION_BATCH_VERSION,
        batch_id: "batch-sq-1".into(),
        envelope: test_envelope(&graph_identity(), 7, "idem-sq-1"),
        identity: graph_identity(),
        placement_epoch: 3,
        version_expectation: VersionExpectation::Graph(9),
        fencing_token: Some(4),
        authoritative_state: None,
        operations: vec![MutationOperation {
            ordinal: 0,
            surface: MutationSurface::Query,
            domain: DurabilityDomain::GraphRows,
            method: Method::StoredQueryCall {
                name: "q".into(),
                version: None,
                args: BTreeMap::new(),
            },
        }],
        outbox: Vec::new(),
        created_at_ms: 10,
    };
    batch
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals");
    batch
}

/// A record minted by a release through v3.3.5 carries the digest of the form
/// that release minted with: the method's msgpack bytes as they are. The stored
/// record validates under that form -- the MEDULLA-DURABLE-KERNEL-R070.3 ruling
/// applied to the payload byte form: stored records validate under the form they
/// were minted with, new writes stay strict.
#[test]
fn a_record_minted_under_the_direct_msgpack_form_still_validates() {
    let mut batch = stored_query_call_batch();
    let record_form = medulla_protocol_types::mutation_batch::canonical_payload_digest_in_direct_msgpack_form_for_test(
        &batch.identity,
        &batch.operations,
        &batch.outbox,
        batch.authoritative_state.as_ref(),
    )
    .unwrap();
    let strict = medulla_protocol_types::mutation_batch::canonical_payload_digest(
        &batch.identity,
        &batch.operations,
        &batch.outbox,
        batch.authoritative_state.as_ref(),
    )
    .unwrap();
    assert_ne!(
        record_form, strict,
        "the fixture's method must separate the two forms"
    );
    let MutationEnvelope::Operation(envelope) = &mut batch.envelope else {
        panic!("an operation batch has an operation envelope");
    };
    envelope.canonical_payload_digest = record_form;
    batch.validate().unwrap();
}

/// An edit after the mint matches NEITHER form: the envelope still covers the
/// pre-edit body, so the batch is refused under both the strict and the record
/// form.
#[test]
fn a_record_edited_after_sealing_matches_neither_form() {
    let mut batch = stored_query_call_batch();
    batch.operations[0].method = Method::StoredQueryCall {
        name: "edited".into(),
        version: None,
        args: BTreeMap::new(),
    };
    assert!(batch
        .validate()
        .unwrap_err()
        .contains("canonical payload digest"));
}

/// [`batch`] with one node write carrying `properties`, sealed over the final body.
fn node_write_batch(properties: serde_json::Value) -> MutationBatch {
    let mut batch = batch();
    batch.operations[0].method = Method::AddNode {
        node_id: "n".into(),
        properties_msgpack: rmp_serde::to_vec_named(&properties).unwrap(),
    };
    batch
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals");
    batch
}

fn payload_digest(batch: &MutationBatch) -> medulla_types_contract::contract::Digest256 {
    canonical_payload_digest(
        &batch.identity,
        &batch.operations,
        &batch.outbox,
        batch.authoritative_state.as_ref(),
    )
    .unwrap()
}

/// The engine stamps each attempt with its own clock, so two attempts of one operation agree on
/// everything but `tx_from`, and a changed property is still another operation.
// spec: MEDULLA-DURABLE-KERNEL-R078.1
#[test]
fn a_node_write_has_one_digest_whatever_its_transaction_time() {
    let plain = node_write_batch(serde_json::json!({"type": "Doc", "text": "one"}));
    for tx_from in [10, 20] {
        let stamped =
            node_write_batch(serde_json::json!({"type": "Doc", "text": "one", "tx_from": tx_from}));
        assert_eq!(payload_digest(&stamped), payload_digest(&plain));
        stamped.validate().unwrap();
    }
    let edited = node_write_batch(serde_json::json!({"type": "Doc", "text": "two", "tx_from": 10}));
    assert_ne!(payload_digest(&edited), payload_digest(&plain));
    let valid_time =
        node_write_batch(serde_json::json!({"type": "Doc", "text": "one", "valid_from": 10}));
    assert_ne!(payload_digest(&valid_time), payload_digest(&plain));
}

/// A record minted before the digest left the transaction time out covers it, and still
/// validates as stored; the time it covers is its own, not another one.
// spec: MEDULLA-DURABLE-KERNEL-R078.1
#[test]
fn a_record_whose_digest_covers_the_transaction_time_still_validates() {
    let covering = |tx_from: u64| {
        let mut batch = node_write_batch(serde_json::json!({"type": "Doc", "tx_from": tx_from}));
        let digest = canonical_payload_digest_with_node_tx_from_for_test(
            &batch.identity,
            &batch.operations,
            &batch.outbox,
            batch.authoritative_state.as_ref(),
        )
        .unwrap();
        assert_ne!(digest, payload_digest(&batch));
        let MutationEnvelope::Operation(envelope) = &mut batch.envelope else {
            panic!("an operation batch has an operation envelope");
        };
        envelope.canonical_payload_digest = digest;
        batch
    };
    let mut record = covering(10);
    record.validate().unwrap();
    record.operations = covering(20).operations;
    assert!(record
        .validate()
        .unwrap_err()
        .contains("canonical payload digest"));
}
