//! PB1 + X10: the projection worker is the first Agent Library outbox
//! consumer, a pack is dark until its projection applies, and the operator
//! surface reads and rewinds the worker's stream.

#[cfg(feature = "redb")]
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use std::sync::atomic::AtomicBool;

#[cfg(feature = "redb")]
use medulla_server_blob::blob::BlobStateExt;

use medulla_agent_types::{
    agent_component::AgentComponentKind, agent_component::AgentComponentOp,
    agent_component::AgentComponentSearchPage, agent_component::AgentComponentSearchRequest,
};
use medulla_catalog_types::{
    connector_pack::PackAnnotations, connector_pack::PackEntryKind,
    connector_pack::CONNECTOR_PACK_IMPORT_TOPIC,
};
use medulla_method_contract::contract::ResourceId;
use medulla_mutation_types::{
    mutation_outbox::MutationOutboxOp, mutation_outbox::MutationOutboxStatusView,
    mutation_outbox::NativeOutboxScope, mutation_outbox::NativeOutboxStore,
    mutation_outbox::OutboxDeadLetterPage, mutation_outbox::OutboxRewindReceipt,
    mutation_outbox::OutboxTarget, mutation_outbox::RewindTarget,
};

use medulla_handler_admin::connector_pack_projection::worker::sweep;
use medulla_handler_admin::connector_pack_projection::worker::CONSUMER;
use medulla_handler_admin_test_harness::connector_pack_served::{
    bind, build_pack, imported, imported_as, ok, tool, Content, Served, ADMIN, SECOND_APPROVER,
    TENANT,
};
use medulla_persistence_catalog_ledgers::connector_pack::projection::ConnectorPackProjectionExt;
use medulla_persistence_catalog_ledgers::connector_pack::projection::ConnectorPackProjectionRetryExt;
use medulla_persistence_catalog_ledgers::connector_pack::ConnectorPackCatalogExt;
use medulla_protocol_types::protocol::Method;

const CONNECTOR: &str = "pack-outbox";

async fn outbox(
    served: &Served,
    key: &str,
    op: MutationOutboxOp,
) -> medulla_protocol_contracts::support_04::Response {
    served
        .call(key, Method::MutationOutbox { op: Box::new(op) })
        .await
}

fn target() -> OutboxTarget {
    OutboxTarget::NativeStore {
        store: NativeOutboxStore::AgentLibrary,
        tenant_id: TENANT.to_string(),
        scope: NativeOutboxScope::Tenant,
    }
}

async fn searchable_ids(served: &Served) -> Vec<String> {
    let page: AgentComponentSearchPage = ok(
        "Search",
        served
            .call(
                &format!(
                    "search:{}",
                    served.state.read().await.persist_dir.clone().unwrap()
                ),
                Method::AgentComponent {
                    op: AgentComponentOp::Search {
                        request: AgentComponentSearchRequest {
                            tenant_id: TENANT.to_string(),
                            task: None,
                            capabilities: Vec::new(),
                            kinds: vec![AgentComponentKind::Tool],
                            read_only: false,
                            limit: None,
                            cursor: None,
                            server_name: None,
                            upstream_name: None,
                        },
                    },
                },
            )
            .await,
    );
    page.entries
        .into_iter()
        .map(|entry| entry.component_id)
        .collect()
}

// spec: MEDULLA-TYPED-PACKS-R052
// A store written before the import topic was renamed still holds the old
// consumer subscribed to the retired topic. The worker must project on the
// current topic regardless; before the consumer identity changed, every sweep
// failed with "outbox consumer is already subscribed to another topic".
// spec: MEDULLA-TYPED-PACKS-R006
#[tokio::test]
async fn a_store_holding_the_retired_topic_subscription_still_projects() {
    let served = Served::new();
    bind(&served, CONNECTOR, ADMIN).await;
    let store = served.state.write().await.ensure_agent_library().unwrap();
    store
        .outbox_subscribe(
            TENANT,
            "connector-pack-projection",
            "eg.connector-pack.import.v1",
        )
        .unwrap();
    imported(
        &served,
        &build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Tool a.")]),
        None,
    )
    .await;
    let subscribed = AtomicBool::new(false);
    assert!(
        sweep(&served.state, &subscribed).await.unwrap(),
        "the import row is consumed despite the retired subscription"
    );
}

// The projection consumer is not a pack-specific stand-in: it is driven
// through the general Agent Library MutationOutbox (status/rewind) that
// MEDULLA-TYPED-PACKS-R054/R055 already land on main, so this capability was
// shipped only once that general outbox authority existed.
#[tokio::test]
async fn the_worker_consumes_an_import_and_the_operator_can_rewind_it() {
    let served = Served::new();
    bind(&served, CONNECTOR, ADMIN).await;
    imported(
        &served,
        &build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Tool a.")]),
        None,
    )
    .await;
    let subscribed = AtomicBool::new(false);
    assert!(
        sweep(&served.state, &subscribed).await.unwrap(),
        "the import row is consumed"
    );
    assert!(
        !sweep(&served.state, &subscribed).await.unwrap(),
        "and only once"
    );
    let status: MutationOutboxStatusView = ok(
        "Status",
        outbox(
            &served,
            "outbox:status",
            MutationOutboxOp::Status {
                target: target(),
                consumer: CONSUMER.to_string(),
            },
        )
        .await,
    );
    assert!(status.standing.live);
    assert_eq!((status.standing.delivered, status.standing.pending), (1, 0));
    let rewound: OutboxRewindReceipt = ok(
        "Rewind",
        outbox(
            &served,
            "outbox:rewind",
            MutationOutboxOp::Rewind {
                target: target(),
                consumer: CONSUMER.to_string(),
                to: RewindTarget::Start,
            },
        )
        .await,
    );
    assert!(rewound.completed);
    assert_eq!(rewound.deleted_deliveries, 1);
    assert!(
        sweep(&served.state, &subscribed).await.unwrap(),
        "a rewound row is delivered again"
    );
}

// spec: MEDULLA-TYPED-PACKS-R009
#[tokio::test]
async fn a_pack_without_schema_is_visible_at_once_and_one_with_schema_after_projection() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    bind(&served, CONNECTOR, ADMIN).await;
    imported(
        &served,
        &build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Tool a.")]),
        None,
    )
    .await;
    assert!(searchable_ids(&served)
        .await
        .contains(&"mcp:pack-outbox/tool/a".to_string()));

    let schema = "schema-pack";
    bind(&served, schema, ADMIN).await;
    let ontology = Content {
        kind: PackEntryKind::Ontology,
        uri: format!("ontology://{schema}/core.ttl"),
        name: "core.ttl".to_string(),
        media_type: "text/turtle",
        body: b"<https://example.org/Thing> a <http://www.w3.org/2002/07/owl#Class> ; <http://www.w3.org/2000/01/rdf-schema#subClassOf> <https://knuckles-team.github.io/ontology/core#DomainEntity> .\n".to_vec(),
        input_schema: None,
        annotations: PackAnnotations::default(),
        references: Vec::new(),
    };
    imported(
        &served,
        &build_pack(schema, &[tool(schema, "b", "Tool b."), ontology]),
        None,
    )
    .await;
    let tool_b = "mcp:schema-pack/tool/b".to_string();
    assert!(
        !searchable_ids(&served).await.contains(&tool_b),
        "a pack with schema is dark until its projection applies"
    );
    let subscribed = AtomicBool::new(false);
    while sweep(&served.state, &subscribed).await.unwrap() {}
    if !searchable_ids(&served).await.contains(&tool_b) {
        // A failed projection is recorded on the head with its cause.
        let store = served.state.write().await.ensure_agent_library().unwrap();
        let status = store
            .connector_pack_status(TENANT, &ResourceId::new(schema).unwrap())
            .unwrap();
        panic!(
            "the projection did not flip the head visible: {:?}",
            status.projection
        );
    }
}

// spec: MEDULLA-TYPED-PACKS-R006, MEDULLA-TYPED-PACKS-R093.2
#[tokio::test]
async fn an_admin_forced_reproject_redrives_a_stale_projection_without_losing_later_work() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let schema = "schema-pack-reproject";
    bind(&served, schema, ADMIN).await;
    let ontology = Content {
        kind: PackEntryKind::Ontology,
        uri: format!("ontology://{schema}/core.ttl"),
        name: "core.ttl".to_string(),
        media_type: "text/turtle",
        body: b"_:b0 <https://example.org/member> <https://example.org/first> .\n".to_vec(),
        input_schema: None,
        annotations: PackAnnotations::default(),
        references: Vec::new(),
    };
    let mut other_ontology = ontology.clone();
    other_ontology.uri = format!("ontology://{schema}/other.ttl");
    other_ontology.name = "other.ttl".to_string();
    other_ontology.body =
        b"_:b0 <https://example.org/member> <https://example.org/second> .\n".to_vec();
    let first = medulla_handler_admin_test_harness::connector_pack_served::imported(
        &served,
        &build_pack(
            schema,
            &[
                tool(schema, "b", "Tool b."),
                ontology.clone(),
                other_ontology.clone(),
            ],
        ),
        None,
    )
    .await;
    let tool_b = "mcp:schema-pack-reproject/tool/b".to_string();
    assert!(
        !searchable_ids(&served).await.contains(&tool_b),
        "a pack with schema stays dark until its projection applies"
    );
    // The administrator forces a Reproject directly, without ever running the
    // worker's sweep: a never-run projection is re-driven on demand.
    let key = "reproject:schema-pack-reproject";
    let _: medulla_catalog_types::connector_pack::PackImportReceipt = ok(
        "Reproject",
        served
            .pack(
                key,
                medulla_catalog_types::connector_pack::ConnectorPackOp::Reproject {
                    request: medulla_catalog_types::connector_pack::ConnectorPackReprojectRequest {
                        context: medulla_handler_admin_test_harness::connector_pack_served::context(
                            key,
                        ),
                        connector: ResourceId::new(schema).unwrap(),
                    },
                },
            )
            .await,
    );
    assert!(
        searchable_ids(&served).await.contains(&tool_b),
        "the forced Reproject flips the head visible"
    );
    // Read the durable backend, not a helper composition or the resident cache.
    let sources = projected_schema(&served, schema).await;
    let source = sources.dynamic.get(&format!("pack:{schema}")).unwrap();
    let triples =
        medulla_rdf::mapping::parse_turtle(source.ontology_ttl.as_deref().unwrap()).unwrap();
    assert_eq!(triples.len(), 2);
    let identities: std::collections::BTreeSet<_> = triples
        .iter()
        .map(|triple| {
            triple
                .to_string()
                .split_whitespace()
                .next()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(
        identities.len(),
        2,
        "each member's _:b0 must remain distinct"
    );
    assert!(identities.iter().all(|identity| identity.starts_with("_:")));
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let connector = ResourceId::new(schema).unwrap();
    let before = store.connector_pack_status(TENANT, &connector).unwrap();
    let key = "reproject:schema-pack-reproject:fresh";
    let _: medulla_catalog_types::connector_pack::PackImportReceipt = ok(
        "Reproject",
        served
            .pack(
                key,
                medulla_catalog_types::connector_pack::ConnectorPackOp::Reproject {
                    request: medulla_catalog_types::connector_pack::ConnectorPackReprojectRequest {
                        context: medulla_handler_admin_test_harness::connector_pack_served::context(
                            key,
                        ),
                        connector: connector.clone(),
                    },
                },
            )
            .await,
    );
    let repeated = projected_schema(&served, schema).await;
    assert_eq!(repeated.composed_digest(), sources.composed_digest());
    assert_eq!(repeated, sources);
    assert_eq!(
        store
            .connector_pack_status(TENANT, &connector)
            .unwrap()
            .head,
        before.head,
        "fresh-key reproject preserves pack and catalog identity"
    );
    // Later work: a second import lands after the forced Reproject and still
    // becomes visible once its own projection runs -- the forced reproject did
    // not lose or block it.
    let tool_c = "mcp:schema-pack-reproject/tool/c".to_string();
    medulla_handler_admin_test_harness::connector_pack_served::imported(
        &served,
        &build_pack(
            schema,
            &[
                tool(schema, "b", "Tool b."),
                tool(schema, "c", "Tool c."),
                ontology,
                other_ontology,
            ],
        ),
        Some(medulla_handler_admin_test_harness::connector_pack_served::head_of(&first)),
    )
    .await;
    let subscribed = AtomicBool::new(false);
    while sweep(&served.state, &subscribed).await.unwrap() {}
    assert!(
        searchable_ids(&served).await.contains(&tool_c),
        "later work after the forced reproject still projects"
    );
}

#[tokio::test]
async fn every_native_store_is_reachable_through_its_scope_selector() {
    let served = Served::new();
    let status = |store, scope| MutationOutboxOp::Status {
        target: OutboxTarget::NativeStore {
            store,
            tenant_id: TENANT.to_string(),
            scope,
        },
        consumer: "operator-probe".to_string(),
    };
    let sql = medulla_handler_admin_test_harness::connector_pack_served::refused(
        "unknown SQL resource",
        outbox(
            &served,
            "outbox:sql",
            status(
                NativeOutboxStore::SqlCatalog,
                NativeOutboxScope::SqlResource {
                    resource: "never-written".to_string(),
                },
            ),
        )
        .await,
    );
    assert_eq!(sql, "OUTBOX_OWNER_UNKNOWN");
    let unknown = medulla_handler_admin_test_harness::connector_pack_served::refused(
        "unknown semantic binding",
        outbox(
            &served,
            "outbox:semantic",
            status(
                NativeOutboxStore::SemanticIndex,
                NativeOutboxScope::SemanticBinding {
                    binding_id: "never-admitted".to_string(),
                },
            ),
        )
        .await,
    );
    assert_eq!(unknown, "OUTBOX_OWNER_UNKNOWN");
    let mismatched = medulla_handler_admin_test_harness::connector_pack_served::refused(
        "tenant scope on a semantic index",
        outbox(
            &served,
            "outbox:mismatch",
            status(NativeOutboxStore::SemanticIndex, NativeOutboxScope::Tenant),
        )
        .await,
    );
    assert_eq!(mismatched, "OUTBOX_SCOPE_MISMATCH");
}

async fn projected_schema(
    served: &Served,
    connector: &str,
) -> std::sync::Arc<medulla_graph_schema_sources::GraphSchemaSources> {
    let graph = medulla_catalog_types::connector_pack::ids::pack_projection_graph_name(
        TENANT,
        &ResourceId::new(connector).unwrap(),
    )
    .unwrap();
    let backend = served.state.read().await.persistence.clone().unwrap();
    backend
        .read_authoritative_graph_snapshot(&medulla_kernel::persist::sanitize(&graph))
        .await
        .unwrap()
        .unwrap()
        .0
        .schema_sources
}

// spec: MEDULLA-TYPED-PACKS-R074
/// A projection failure sets a durable failed status on the outbox row and
/// keeps the row visible for dead-letter inspection and retry: the worker
/// rejects the row with its stable failure code, the operator's status and
/// dead-letter view show it, and a rewind re-delivers it so the worker can
/// retry.
#[tokio::test]
async fn failed_projection_records_durable_failed_status() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let schema = "schema-pack-failed";
    bind(&served, schema, ADMIN).await;
    let ontology = Content {
        kind: PackEntryKind::Ontology,
        uri: format!("ontology://{schema}/core.ttl"),
        name: "core.ttl".to_string(),
        media_type: "text/turtle",
        body: b"<https://example.org/Thing> a <http://www.w3.org/2002/07/owl#Class> ; <http://www.w3.org/2000/01/rdf-schema#subClassOf> <https://knuckles-team.github.io/ontology/core#DomainEntity> .\n".to_vec(),
        input_schema: None,
        annotations: PackAnnotations::default(),
        references: Vec::new(),
    };
    imported(
        &served,
        &build_pack(schema, &[tool(schema, "b", "Tool b."), ontology]),
        None,
    )
    .await;
    assert!(
        !searchable_ids(&served)
            .await
            .contains(&"mcp:schema-pack-failed/tool/b".to_string()),
        "the schema pack is dark until its projection applies"
    );
    // Withdraw the schema body after the import committed: release its engine
    // holder and sweep the CAS, so the projection's body read fails.
    {
        let (blob, store) = {
            let state = served.state.read().await;
            let blob = state.blob_cursors().cloned().unwrap();
            let store = state.agent_library().clone().unwrap();
            (blob, store)
        };
        let plan = store
            .prepare_connector_pack_projection(TENANT, &ResourceId::new(schema).unwrap())
            .unwrap();
        let body = plan
            .bodies
            .iter()
            .find(|body| body.kind == PackEntryKind::Ontology)
            .unwrap();
        let caller = medulla_server_request_context::carrier::CarrierAuthority::from_verified(
            &medulla_server_request_identity::authority_context::VerifiedRequestContext::verified_for_test(
                ADMIN,
            ),
        )
        .unwrap();
        let method = medulla_protocol_types::protocol::Method::BlobUnref {
            digest: body.engine_manifest_digest.clone(),
        };
        let (batch, now) = medulla_server_ops::api::ingest::compile_blob_batch(
            blob.store.as_ref(),
            7,
            &caller,
            &method,
        )
        .unwrap();
        let change = medulla_server_blob::blob::store::HolderChange::release(
            &body.engine_manifest_digest,
            medulla_server_blob::blob::store::HolderId::new(
                &medulla_server_blob::blob::engine_bodies::engine_body_holder(
                    TENANT,
                    &body.body_sha256,
                ),
            )
            .unwrap(),
        )
        .unwrap();
        blob.store.holder_batch(&change, &batch, now).unwrap();
        // The default sweep keeps unheld blobs for a day of grace; this
        // reclamation pass is immediate, so the body read fails right away.
        let gc_method = medulla_protocol_types::protocol::Method::BlobGc;
        let (gc_batch, gc_now) = medulla_server_ops::api::ingest::compile_blob_batch(
            blob.store.as_ref(),
            8,
            &caller,
            &gc_method,
        )
        .unwrap();
        let request = medulla_server_blob::blob::store::SweepRequest::new(
            medulla_server_blob::blob::store::GcOwnerScope::AllOwners,
            medulla_server_blob::blob::store::BlobRetentionPolicy::new(
                0,
                medulla_server_blob::blob::store::DEFAULT_UPLOAD_TTL_MS,
            )
            .unwrap(),
        );
        let reclaimed = blob.store.sweep_batch(&request, &gc_batch, gc_now).unwrap();
        assert!(
            blob.store
                .get_manifest(&body.engine_manifest_digest)
                .unwrap()
                .is_none(),
            "the withdrawn body must be gone: {reclaimed:?}"
        );
    }
    // The worker's sweep claims the row; the projection's body read fails; the
    // worker rejects the row instead of advancing.
    let subscribed = AtomicBool::new(false);
    assert!(
        sweep(&served.state, &subscribed).await.unwrap(),
        "the failed projection is still work for the sweep"
    );
    let status: MutationOutboxStatusView = ok(
        "Status",
        outbox(
            &served,
            "outbox:status",
            MutationOutboxOp::Status {
                target: target(),
                consumer: CONSUMER.to_string(),
            },
        )
        .await,
    );
    assert_eq!(status.standing.dead_lettered, 1, "{status:?}");
    assert_eq!(status.standing.pending, 0, "{status:?}");
    // The head records the failure's stable code and cause, not a bare error.
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let failed = store
        .connector_pack_status(TENANT, &ResourceId::new(schema).unwrap())
        .unwrap()
        .projection;
    match &failed {
        medulla_catalog_types::connector_pack::PackProjectionState::Failed { code, detail } => {
            assert_eq!(code, "BODY_MISSING", "{failed:?}");
            assert!(detail.as_deref().unwrap().contains("BODY_MISSING"));
        }
        other => panic!("the head must record the failed projection: {other:?}"),
    }
    // The failed row stays visible for dead-letter inspection...
    let letters: OutboxDeadLetterPage = ok(
        "DeadLetters",
        outbox(
            &served,
            "outbox:letters",
            MutationOutboxOp::DeadLetters {
                target: target(),
                consumer: CONSUMER.to_string(),
                after: None,
                limit: 4,
            },
        )
        .await,
    );
    assert_eq!(letters.items.len(), 1, "{letters:?}");
    assert_eq!(
        letters.items.as_slice()[0].topic,
        CONNECTOR_PACK_IMPORT_TOPIC
    );
    // ...and a rewind re-delivers it, so the worker can retry.
    let rewound: OutboxRewindReceipt = ok(
        "Rewind",
        outbox(
            &served,
            "outbox:rewind",
            MutationOutboxOp::Rewind {
                target: target(),
                consumer: CONSUMER.to_string(),
                to: RewindTarget::Start,
            },
        )
        .await,
    );
    assert!(rewound.completed);
    assert_eq!(rewound.deleted_deliveries, 1);
    assert!(
        sweep(&served.state, &subscribed).await.unwrap(),
        "the rewound row is claimed again for retry"
    );
}

// spec: MEDULLA-TYPED-PACKS-R096.1
/// A retryable projection rejection never leaves the head dark without a
/// state: the head reports `failed` with the stable code, the worker acks the
/// row (no dead letter) and moves the failure into the pack's own retry state
/// (MEDULLA-TYPED-PACKS-R096.2), and the failed state stays visible until a
/// served reproject succeeds.
#[tokio::test]
async fn rejected_projection_is_visible_and_retried() {
    use medulla_handler_admin::admin::connector_pack::reproject::test_access::{
        is_retryable_projection_error, INJECT_BLOB_UNAVAILABLE, RETRYABLE_PROJECTION_CODES,
    };
    for code in RETRYABLE_PROJECTION_CODES {
        assert!(is_retryable_projection_error(&format!("{code}: cause")));
    }
    assert!(!is_retryable_projection_error("BODY_MISSING: gone"));
    assert!(!is_retryable_projection_error("PACK_PROJECTION_FAILED"));

    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let schema = "schema-pack-retryable";
    bind(&served, schema, ADMIN).await;
    let ontology = Content {
        kind: PackEntryKind::Ontology,
        uri: format!("ontology://{schema}/core.ttl"),
        name: "core.ttl".to_string(),
        media_type: "text/turtle",
        body: b"<https://example.org/Thing> a <http://www.w3.org/2002/07/owl#Class> ; <http://www.w3.org/2000/01/rdf-schema#subClassOf> <https://knuckles-team.github.io/ontology/core#DomainEntity> .\n".to_vec(),
        input_schema: None,
        annotations: PackAnnotations::default(),
        references: Vec::new(),
    };
    imported(
        &served,
        &build_pack(schema, &[tool(schema, "b", "Tool b."), ontology]),
        None,
    )
    .await;
    medulla_kernel::lock_recovery::LockRecovery::lock_or_panic(
        &INJECT_BLOB_UNAVAILABLE,
        "injected blob failure",
    )
    .insert(schema.to_string(), 1);
    let subscribed = AtomicBool::new(false);
    sweep(&served.state, &subscribed).await.unwrap();
    let status: MutationOutboxStatusView = ok(
        "Status",
        outbox(
            &served,
            "outbox:status:retryable",
            MutationOutboxOp::Status {
                target: target(),
                consumer: CONSUMER.to_string(),
            },
        )
        .await,
    );
    assert_eq!(
        status.standing.dead_lettered, 0,
        "a retryable rejection moves to the retry state, not the dead letters: {status:?}"
    );
    let tool_b = format!("mcp:{schema}/tool/b");
    assert!(
        !searchable_ids(&served).await.contains(&tool_b),
        "a dark head never reads as applied"
    );
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let failed = store
        .connector_pack_status(TENANT, &ResourceId::new(schema).unwrap())
        .unwrap()
        .projection;
    match &failed {
        medulla_catalog_types::connector_pack::PackProjectionState::Failed { code, detail } => {
            assert_eq!(code, "PACK_PROJECTION_BLOB_UNAVAILABLE", "{failed:?}");
            assert!(detail.is_some());
        }
        other => panic!("the head must record the failed projection: {other:?}"),
    }
    // The served reproject clears the failed state.
    let key = "reproject:schema-pack-retryable";
    let _: medulla_catalog_types::connector_pack::PackImportReceipt = ok(
        "Reproject",
        served
            .pack(
                key,
                medulla_catalog_types::connector_pack::ConnectorPackOp::Reproject {
                    request: medulla_catalog_types::connector_pack::ConnectorPackReprojectRequest {
                        context: medulla_handler_admin_test_harness::connector_pack_served::context(
                            key,
                        ),
                        connector: ResourceId::new(schema).unwrap(),
                    },
                },
            )
            .await,
    );
    assert!(searchable_ids(&served).await.contains(&tool_b));
}

pub(super) fn ontology_entry(schema: &str) -> Content {
    Content {
        kind: PackEntryKind::Ontology,
        uri: format!("ontology://{schema}/core.ttl"),
        name: "core.ttl".to_string(),
        media_type: "text/turtle",
        body: b"<https://example.org/Thing> a <http://www.w3.org/2002/07/owl#Class> ; <http://www.w3.org/2000/01/rdf-schema#subClassOf> <https://knuckles-team.github.io/ontology/core#DomainEntity> .\n".to_vec(),
        input_schema: None,
        annotations: PackAnnotations::default(),
        references: Vec::new(),
    }
}

// spec: MEDULLA-TYPED-PACKS-R096.2
/// A pack whose projection keeps failing never delays a healthy pack queued
/// behind it: the one sweep resolves both rows, the healthy head turns
/// visible, and the failing pack retries from its own state until the knob's
/// attempts are used up. The terminal failure keeps its code, the head stays
/// dark, and attach refuses at once with that code.
#[tokio::test]
async fn a_failing_pack_never_delays_a_healthy_pack_and_ends_terminal() {
    use medulla_connector_pack_records::connector_pack_rows::projection_retry::RetryKnobs;
    use medulla_handler_admin::admin::connector_pack::reproject::test_access::INJECT_BLOB_UNAVAILABLE;
    use medulla_handler_admin::connector_pack_projection::worker::test_access::{
        sweep_at, RetryAt,
    };

    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let (failing, healthy) = ("schema-pack-failing", "schema-pack-healthy");
    for schema in [failing, healthy] {
        bind(&served, schema, ADMIN).await;
    }
    medulla_kernel::lock_recovery::LockRecovery::lock_or_panic(
        &INJECT_BLOB_UNAVAILABLE,
        "injected blob failure",
    )
    .insert(failing.to_string(), u32::MAX);
    // The failing pack's row is ahead of the healthy one on the ordered outbox.
    for schema in [failing, healthy] {
        imported(
            &served,
            &build_pack(
                schema,
                &[tool(schema, "b", "Tool b."), ontology_entry(schema)],
            ),
            None,
        )
        .await;
    }
    // Time is the test's own: every sweep is judged by the clock it is handed,
    // and the retry backoff is walked past explicitly.
    let knobs = RetryKnobs {
        max_attempts: 3,
        backoff_ms: 10,
    };
    let at = |now_ms: u64| RetryAt { now_ms, knobs };
    let started_ms = 1_000_000u64;
    let subscribed = AtomicBool::new(false);
    sweep_at(&served.state, &subscribed, at(started_ms))
        .await
        .unwrap();
    let ids = searchable_ids(&served).await;
    assert!(
        ids.contains(&format!("mcp:{healthy}/tool/b")),
        "the healthy pack projects in the same sweep: {ids:?}"
    );
    assert!(!ids.contains(&format!("mcp:{failing}/tool/b")));

    let store = served.state.write().await.ensure_agent_library().unwrap();
    let connector = ResourceId::new(failing).unwrap();
    let retry_state = || {
        store
            .connector_pack_projection_retry(TENANT, &connector)
            .unwrap()
    };
    let first = retry_state().expect("the failure moved into the pack's retry state");
    assert_eq!(first.attempt, 1);
    assert!(!first.is_terminal());
    assert_eq!(
        first.next_attempt_ms,
        started_ms + knobs.backoff_ms,
        "the first retry waits one backoff from the sweep's own clock"
    );
    // The failing row was resolved: nothing is left pending or leased on the
    // outbox, whatever the retry clock says.
    let status: MutationOutboxStatusView = ok(
        "Status",
        outbox(
            &served,
            "outbox:status-after-failure",
            MutationOutboxOp::Status {
                target: target(),
                consumer: CONSUMER.to_string(),
            },
        )
        .await,
    );
    assert_eq!(status.standing.pending, 0, "{status:?}");
    assert!(status.head.is_none(), "{status:?}");

    // Sweeps that run before the backoff ends retry nothing; the sweep at the
    // moment it ends runs exactly one more attempt, until attempts are used up.
    let mut due_ms = first.next_attempt_ms;
    for attempt in 2..=knobs.max_attempts {
        assert!(
            !sweep_at(&served.state, &subscribed, at(due_ms - 1))
                .await
                .unwrap(),
            "no retry is due one tick before the backoff ends"
        );
        assert_eq!(retry_state().unwrap().attempt, attempt - 1);
        assert!(
            sweep_at(&served.state, &subscribed, at(due_ms))
                .await
                .unwrap(),
            "the retry runs when its backoff ends"
        );
        let state = retry_state().unwrap();
        assert_eq!(state.attempt, attempt);
        assert_eq!(state.code, "PACK_PROJECTION_BLOB_UNAVAILABLE");
        assert_eq!(
            state.is_terminal(),
            attempt == knobs.max_attempts,
            "{state:?}"
        );
        due_ms = state.next_attempt_ms;
    }
    // The healthy pack was never delayed by any of it.
    assert!(searchable_ids(&served)
        .await
        .contains(&format!("mcp:{healthy}/tool/b")));
    assert!(
        !sweep_at(&served.state, &subscribed, at(due_ms + 1_000_000))
            .await
            .unwrap(),
        "a terminal failure is never retried again"
    );
    let refused = store
        .resolve_visible_connector_schema_head(TENANT, &connector)
        .unwrap_err();
    assert!(
        refused.starts_with("PACK_PROJECTION_BLOB_UNAVAILABLE: "),
        "attach refuses with the recorded code: {refused}"
    );
    assert!(!searchable_ids(&served)
        .await
        .contains(&format!("mcp:{failing}/tool/b")));
    medulla_kernel::lock_recovery::LockRecovery::lock_or_panic(
        &INJECT_BLOB_UNAVAILABLE,
        "injected blob failure",
    )
    .remove(failing);
}

// spec: MEDULLA-TYPED-PACKS-R096.4
/// A projection that never ends holds up nobody: the other packs become visible beside it, its
/// row settles once when its time is over, and nothing stays leased or pending. The pack retries
/// from its own state, and the work that was given up settles nothing when it could go on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_projection_that_never_ends_is_given_up_and_settled_once() {
    use medulla_connector_pack_records::connector_pack_rows::projection_retry::RetryKnobs;
    use medulla_handler_admin::connector_pack_projection::worker::test_access::{
        sweep_within, RetryAt,
    };

    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let (stuck, others) = ("a-stuck-pack", ["b-other-pack", "c-other-pack"]);
    for schema in std::iter::once(stuck).chain(others) {
        bind(&served, schema, ADMIN).await;
        let entries = [tool(schema, "b", "Tool b."), ontology_entry(schema)];
        imported(&served, &build_pack(schema, &entries), None).await;
    }
    let connector = ResourceId::new(stuck).unwrap();
    let graph =
        medulla_catalog_types::connector_pack::ids::pack_projection_graph_name(TENANT, &connector)
            .unwrap();
    // Whoever writes the graph of the pack waits for this lane, and nobody ever gives it back.
    let lane = medulla_server_request_context::routed_write_coalescer::lock_graph(&graph).await;

    let knobs = RetryKnobs {
        max_attempts: 3,
        backoff_ms: 10,
    };
    let at = move |now_ms: u64| RetryAt { now_ms, knobs };
    let longest = std::time::Duration::from_secs(20);
    let (state, subscribed) = (served.state.clone(), AtomicBool::new(false));
    // The worker is a task of its own, so its writes say that they are the engine's.
    let sweeping = medulla_server_api::request_scope::engine_work(CONSUMER, async move {
        sweep_within(&state, &subscribed, at(1_000), longest)
            .await
            .unwrap();
        subscribed
    });
    let sweeping = tokio::spawn(sweeping);
    let shown = |ids: &[String], schema: &str| ids.contains(&format!("mcp:{schema}/tool/b"));
    loop {
        let ids = searchable_ids(&served).await;
        if others.iter().all(|schema| shown(&ids, schema)) {
            break;
        }
        for (name, held) in super::overview::all(&served).await {
            let failed = held.failed_detail;
            assert!(name == stuck || failed.is_none(), "{name}: {failed:?}");
        }
        assert!(!sweeping.is_finished(), "the others wait for the stuck one");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let subscribed = sweeping.await.unwrap();

    let store = served.state.write().await.ensure_agent_library().unwrap();
    let retry = || store.connector_pack_projection_retry(TENANT, &connector);
    let given_up = retry().unwrap().expect("the pack carries the failure");
    assert_eq!((given_up.attempt, given_up.is_terminal()), (1, false));
    assert_eq!(given_up.code, "PACK_PROJECTION_STORE_BUSY");
    let overview = super::overview::page(&served, None, None).await;
    let mut rows = overview.connectors.into_iter();
    let row = rows.find(|row| row.connector == connector).unwrap();
    let held = row.held.unwrap();
    assert_eq!(held.failed_attempt.as_ref(), Some(&given_up.code));
    assert_eq!(held.next_attempt_ms, Some(given_up.next_attempt_ms));
    let settled = |key: &'static str| {
        let served = &served;
        async move {
            let op = MutationOutboxOp::Status {
                target: target(),
                consumer: CONSUMER.to_string(),
            };
            let view: MutationOutboxStatusView = ok("Status", outbox(served, key, op).await);
            assert_eq!(view.standing.pending, 0, "{view:?}");
            assert!(view.head.is_none(), "{view:?}");
            (view.standing.delivered, view.standing.dead_lettered)
        }
    };
    let before = settled("outbox:given-up").await;

    drop(lane);
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(
        settled("outbox:gone-on").await,
        before,
        "nobody settles the row again"
    );
    assert!(!shown(&searchable_ids(&served).await, stuck));
    assert_eq!(retry().unwrap().unwrap().attempt, 1);
    // The retry that is due projects it.
    assert!(sweep_within(
        &served.state,
        &subscribed,
        at(given_up.next_attempt_ms),
        longest
    )
    .await
    .unwrap());
    assert!(shown(&searchable_ids(&served).await, stuck));
    assert_eq!(settled("outbox:projected").await, before);
}

/// Three ontology documents, each under the bound of one body and together over the bound of
/// a graph's schema. Each comment is under the bound of one literal.
fn ontologies_over_the_bound(schema: &str) -> Vec<Content> {
    ontologies(schema, 30_000)
}

/// Three ontology documents of one class each, whose comments repeat a word `length` times.
fn ontologies(schema: &str, length: usize) -> Vec<Content> {
    ["one", "two", "three"]
        .into_iter()
        .map(|name| {
            let comments: Vec<String> = (0..10)
                .map(|number| format!("\"{number} {}\"", name.repeat(length)))
                .collect();
            Content {
                uri: format!("ontology://{schema}/{name}.ttl"),
                name: format!("{name}.ttl"),
                body: format!(
                    "<https://example.org/{name}> a <http://www.w3.org/2002/07/owl#Class> ; \
                     <http://www.w3.org/2000/01/rdf-schema#subClassOf> \
                     <https://knuckles-team.github.io/ontology/core#DomainEntity> ; \
                     <http://www.w3.org/2000/01/rdf-schema#comment> {} .\n",
                    comments.join(", ")
                )
                .into_bytes(),
                ..ontology_entry(schema)
            }
        })
        .collect()
}

// spec: MEDULLA-DURABLE-KERNEL-R064.8
/// The files as they lie while the engine runs are what a crash leaves. A start from them has the
/// rows, the edges, the schema and the version of every graph in memory, and a second start the
/// same, although no graph has kept a line of its log.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_after_a_crash_has_the_graphs_of_the_load() {
    use medulla_server_api::api::persistence::PersistenceBackend;
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let entries = [tool(CONNECTOR, "b", "Tool b."), ontology_entry(CONNECTOR)];
    bind(&served, CONNECTOR, ADMIN).await;
    imported(&served, &build_pack(CONNECTOR, &entries), None).await;
    sweep(&served.state, &AtomicBool::new(false)).await.unwrap();
    assert!(searchable_ids(&served)
        .await
        .contains(&format!("mcp:{CONNECTOR}/tool/b")));

    let left = served.dir.path().join("crashed");
    std::fs::create_dir_all(&left).unwrap();
    for file in std::fs::read_dir(served.dir.path().join("graphs")).unwrap() {
        let file = file.unwrap();
        if file.file_type().unwrap().is_file() {
            std::fs::copy(file.path(), left.join(file.file_name())).unwrap();
        }
    }
    let crypto = medulla_kernel::crypto::AtRestConfig::from_env().unwrap();
    let live: Vec<_> = {
        let state = served.state.read().await;
        let names = state.registry.list().into_iter().map(|(name, _)| name);
        names
            .filter_map(|name| Some((name.clone(), state.registry.get(&name)?.core.clone())))
            .collect()
    };
    // A copy is no store of this engine before it is bound to its own files.
    for file in std::fs::read_dir(&left).unwrap() {
        let copy = file.unwrap().path();
        if copy.extension().is_some_and(|kind| kind == "redb") {
            let source = served.dir.path().join("graphs");
            let source = source.join(copy.file_name().unwrap());
            medulla_storage::rebind_copied_store(&copy, &source).unwrap();
        }
    }
    let mut compared = 0;
    for _ in 0..2 {
        let backend = medulla_persistence::redb_backend::RedbBackend::open_with_crypto(
            left.to_string_lossy().into_owned(),
            64,
            &crypto,
        )
        .unwrap();
        for (name, core) in &live {
            let file = medulla_kernel::persist::sanitize(name);
            let Some((stored, version)) = backend
                .read_authoritative_graph_snapshot(&file)
                .await
                .unwrap()
            else {
                assert_eq!(core.node_count(), 0, "{name} was never stored");
                continue;
            };
            let mut memory = core.snapshot();
            let mut stored_rows = (stored.nodes, stored.edges);
            memory.nodes.sort();
            memory.edges.sort();
            stored_rows.0.sort();
            stored_rows.1.sort();
            assert_eq!(stored_rows, (memory.nodes, memory.edges), "{name}");
            assert_eq!(stored.schema_sources, memory.schema_sources, "{name}");
            assert_eq!(version, core.version(), "{name}");
            assert!(stored.ledger.is_empty(), "{name}");
            compared += 1;
        }
        backend.shutdown();
    }
    // The graph of the pack, after each of the two starts.
    assert_eq!(compared, 2);
}

/// Import `entries` over the current head and run the worker until its outbox is empty.
async fn import_and_project(
    served: &Served,
    schema: &str,
    entries: &[Content],
) -> medulla_catalog_types::connector_pack::PackProjectionState {
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let connector = ResourceId::new(schema).unwrap();
    let status = || store.connector_pack_status(TENANT, &connector).unwrap();
    let expected = status()
        .head
        .map(|head| medulla_catalog_types::connector_pack::PackHeadRef {
            binding_revision: head.binding_revision,
            pack_digest: head.pack_digest,
        });
    imported(served, &build_pack(schema, entries), expected).await;
    let subscribed = AtomicBool::new(false);
    while sweep(&served.state, &subscribed).await.unwrap() {}
    status().projection
}

// spec: MEDULLA-TYPED-PACKS-R009
/// A pack whose schema is too large for its graph keeps its tools: they are found, the status
/// names the code, the size and the bound, and attach still refuses with that code. The next
/// pack with a schema that fits gets its projection.
#[tokio::test]
async fn a_schema_over_its_bound_leaves_the_tools_of_the_pack_visible() {
    use medulla_catalog_types::connector_pack::PackProjectionState;

    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let schema = "schema-pack-large";
    bind(&served, schema, ADMIN).await;
    let mut entries = vec![tool(schema, "b", "Tool b.")];
    entries.extend(ontologies_over_the_bound(schema));
    let projection = import_and_project(&served, schema, &entries).await;
    let (code, detail) = match projection {
        PackProjectionState::Failed { code, detail } => (code, detail),
        other => panic!("the schema is over the bound: {other:?}"),
    };
    assert_eq!(code, "SCHEMA_SOURCES_TOO_LARGE");
    let detail = detail.unwrap();
    let bound = medulla_catalog_schema_types::graph_schema::MAX_SCHEMA_DOCUMENT_BYTES;
    assert!(
        detail.contains(&format!(" bytes, at most {bound}; at ontology://{schema}/")),
        "{detail}"
    );
    let tool_b = format!("mcp:{schema}/tool/b");
    assert!(searchable_ids(&served).await.contains(&tool_b));

    let store = served.state.write().await.ensure_agent_library().unwrap();
    let connector = ResourceId::new(schema).unwrap();
    let refused = store
        .resolve_visible_connector_schema_head(TENANT, &connector)
        .unwrap_err();
    assert!(
        refused.starts_with("SCHEMA_SOURCES_TOO_LARGE: "),
        "what needs the schema refuses with the same code: {refused}"
    );

    // The same classes with short comments: a pack that drops a class waits for an approval.
    let mut fitting = vec![tool(schema, "b", "Tool b.")];
    fitting.extend(ontologies(schema, 1));
    let projection = import_and_project(&served, schema, &fitting).await;
    assert!(
        matches!(projection, PackProjectionState::Applied { .. }),
        "{projection:?}"
    );
    assert!(searchable_ids(&served).await.contains(&tool_b));
    store
        .resolve_visible_connector_schema_head(TENANT, &connector)
        .unwrap();
}

/// An ontology whose Turtle is small and whose composed form, one full statement per line,
/// is over the bound of a graph's schema.
fn ontology_over_the_bound_when_composed(schema: &str) -> Content {
    let bound = medulla_catalog_schema_types::graph_schema::MAX_SCHEMA_DOCUMENT_BYTES;
    let class = format!("https://example.org/{}", "wide".repeat(256));
    let comments = (0..=bound / class.len())
        .map(|index| format!("\"{index}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let body = format!(
        "<{class}> a <http://www.w3.org/2002/07/owl#Class> ; \
         <http://www.w3.org/2000/01/rdf-schema#subClassOf> \
         <https://knuckles-team.github.io/ontology/core#DomainEntity> ; \
         <http://www.w3.org/2000/01/rdf-schema#comment> {comments} .\n"
    );
    assert!(body.len() < bound / 32, "the document itself is small");
    Content {
        body: body.into_bytes(),
        ..ontology_entry(schema)
    }
}

// spec: MEDULLA-TYPED-PACKS-R009
/// A pack whose documents fit and whose composed schema does not: the import is accepted, its
/// tool is found, can be read and can be pinned by a new component, and attach refuses with
/// the code of the size.
#[tokio::test]
async fn a_schema_over_its_bound_when_composed_leaves_the_tools_of_the_pack_usable() {
    use medulla_agent_types::agent_component::ComponentDependency;
    use medulla_catalog_types::connector_pack::PackProjectionState;

    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let schema = "schema-pack-composed";
    bind(&served, schema, ADMIN).await;
    let entries = [
        tool(schema, "b", "Tool b."),
        ontology_over_the_bound_when_composed(schema),
    ];
    let projection = import_and_project(&served, schema, &entries).await;
    let (code, detail) = match projection {
        PackProjectionState::Failed { code, detail } => (code, detail.unwrap()),
        other => panic!("the composed schema is over the bound: {other:?}"),
    };
    assert_eq!(code, "ATTACH_PACK_SCHEMA_TOO_LARGE", "{detail}");
    let bound = medulla_catalog_schema_types::graph_schema::MAX_SCHEMA_DOCUMENT_BYTES;
    assert!(
        detail.contains(&format!(" bytes, at most {bound} (log mark ")),
        "{detail}"
    );

    let tool_b = format!("mcp:{schema}/tool/b");
    assert!(searchable_ids(&served).await.contains(&tool_b));
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let published = store
        .current_component(TENANT, &tool_b)
        .unwrap()
        .expect("the tool is published");
    let mut user =
        medulla_persistence_records::agent_component::test_component_draft(TENANT, "tool:user");
    user.requires = vec![ComponentDependency {
        component_id: tool_b,
        kind: AgentComponentKind::Tool,
        definition_digest: published.definition_digest,
    }];
    publish_native(&served, "native:user", user, None).await;

    let refused = store
        .resolve_visible_connector_schema_head(TENANT, &ResourceId::new(schema).unwrap())
        .unwrap_err();
    assert!(
        refused.starts_with("ATTACH_PACK_SCHEMA_TOO_LARGE: "),
        "what needs the schema refuses with the same code: {refused}"
    );
}

// spec: MEDULLA-TYPED-PACKS-R009, MEDULLA-DECISION-ENGINE-R814.4
/// The size of a schema hides no other fault: a system prompt that names no class or
/// capability is judged first, and its pack stays hidden.
#[tokio::test]
async fn a_schema_over_its_bound_does_not_show_an_unbound_system_prompt() {
    use medulla_catalog_types::connector_pack::{PackProjectionState, PackPromptRole};

    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let schema = "schema-pack-unbound";
    bind(&served, schema, ADMIN).await;
    let prompt = Content {
        kind: PackEntryKind::Prompt,
        uri: format!("prompt://{schema}/unbound"),
        name: "unbound".to_string(),
        media_type: "application/json",
        body: serde_json::json!({
            "schema_version": "1.0",
            "task": "answer",
            "type": "prompt",
            "source": schema,
            "instructions": {"core_directive": "Answer the question."},
        })
        .to_string()
        .into_bytes(),
        input_schema: None,
        annotations: PackAnnotations {
            prompt_role: Some(PackPromptRole::System),
            ..PackAnnotations::default()
        },
        references: Vec::new(),
    };
    let mut entries = vec![tool(schema, "b", "Tool b."), prompt];
    entries.extend(ontologies_over_the_bound(schema));
    let projection = import_and_project(&served, schema, &entries).await;
    assert!(
        matches!(&projection, PackProjectionState::Failed { code, .. } if code == "PROMPT_UNBOUND"),
        "{projection:?}"
    );
    assert!(!searchable_ids(&served)
        .await
        .contains(&format!("mcp:{schema}/tool/b")));
}

/// Publish `draft` as the admin through the served component operation.
async fn publish_native(
    served: &Served,
    key: &str,
    draft: medulla_agent_types::agent_component::AgentComponentDraft,
    body: Option<medulla_agent_types::agent_component::ComponentBody>,
) {
    let mut publish_context =
        medulla_handler_admin_test_harness::connector_pack_served::context(key);
    publish_context.principal =
        medulla_handler_admin_test_harness::connector_pack_served::persistence_id(ADMIN);
    publish_context.caller_principal =
        medulla_handler_admin_test_harness::connector_pack_served::persistence_id(ADMIN);
    publish_context.expected_revision = Some(0);
    let response = served
        .call(
            key,
            Method::AgentComponent {
                op: AgentComponentOp::Publish {
                    request: Box::new(
                        medulla_agent_types::agent_component::AgentComponentPublishRequest {
                            context: publish_context,
                            component: draft,
                            evaluation_receipt_digest: None,
                            body,
                        },
                    ),
                },
            },
        )
        .await;
    assert!(response.error.is_none(), "{key}: {response:?}");
}

// spec: MEDULLA-TYPED-PACKS-R002.12
#[tokio::test]
async fn native_component_event_projects() {
    use medulla_agent_types::agent_component::{
        AgentComponentFacts, ComponentDependency, PromptMode, PROMPT_SCHEMA_REVISION,
    };
    use medulla_catalog_types::connector_pack::ids::native_component_projection_graph_name;
    use medulla_handler_admin::connector_pack_projection::worker::test_access::native_sweep;

    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    publish_native(
        &served,
        "native:tool",
        medulla_persistence_records::agent_component::test_component_draft(TENANT, "tool:dep"),
        None,
    )
    .await;
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let dependency = store
        .current_component(TENANT, "tool:dep")
        .unwrap()
        .expect("the dependency is published");
    let mut prompt = medulla_persistence_records::agent_component::test_component_draft(
        TENANT,
        "prompt:greeting",
    );
    prompt.kind = AgentComponentKind::SystemPrompt;
    // A pinned system prompt publishes with its blueprint body (MEDULLA-TYPED-PACKS-R002.9):
    // the body's SHA-256 is the pin and the content digest.
    let blueprint = r#"{"task":"greet","schema_revision":1}"#;
    let blueprint_sha =
        medulla_method_contract::contract::Digest256::sha256(blueprint.as_bytes()).to_hex();
    prompt.facts = AgentComponentFacts::SystemPrompt {
        prompt_mode: PromptMode::Static,
        token_estimate: 128,
        variables: Vec::new(),
        body_sha256: Some(blueprint_sha.clone()),
        schema_revision: Some(PROMPT_SCHEMA_REVISION),
    };
    prompt.content_digest = format!("sha256:{blueprint_sha}");
    prompt.requires = vec![ComponentDependency {
        component_id: "tool:dep".to_string(),
        kind: AgentComponentKind::Tool,
        definition_digest: dependency.definition_digest.clone(),
    }];
    publish_native(
        &served,
        "native:prompt",
        prompt,
        Some(
            medulla_agent_types::agent_component::ComponentBody::PromptBlueprint(
                blueprint.to_string(),
            ),
        ),
    )
    .await;

    let subscribed = AtomicBool::new(false);
    assert!(
        native_sweep(&served.state, &subscribed).await.unwrap(),
        "the component events are consumed"
    );
    assert!(
        !native_sweep(&served.state, &subscribed).await.unwrap(),
        "and only once"
    );

    let graph = native_component_projection_graph_name(TENANT).unwrap();
    let core = served
        .state
        .read()
        .await
        .registry
        .get(&graph)
        .cloned()
        .expect("the native component graph is resident")
        .core
        .clone();
    let projected: Vec<String> = medulla_rdf::mapping::export_triples(&core, &graph)
        .unwrap()
        .iter()
        .map(ToString::to_string)
        .collect();
    let has = |needle: &str| projected.iter().any(|triple| triple.contains(needle));
    assert!(
        has("prompt-revision:prompt%3Agreeting:1") && has("#PromptRevision"),
        "the prompt revision node is projected: {projected:?}"
    );
    assert!(has(&blueprint_sha), "the body pin is projected");
    assert!(
        has("#requires") && has("#ComponentRef") && has(&dependency.definition_digest),
        "the dependency is linked with its pinned digest: {projected:?}"
    );
    assert!(
        !projected
            .iter()
            .any(|triple| triple.contains("tool%3Adep") && triple.contains("PromptRevision")),
        "a tool revision is never projected as a prompt"
    );

    // An event that names a revision which is gone is rejected once, and holds nothing back.
    use super::agent_library_projection::{consumer_standing, named};
    let kind = AgentComponentKind::SystemPrompt;
    let greeting = store
        .current_component(TENANT, "prompt:greeting")
        .unwrap()
        .unwrap();
    let digest = greeting.definition_digest.as_str();
    let event = vec![
        named("prompt:gone", kind, digest),
        named("prompt:greeting", kind, digest),
    ];
    store.emit_component_event_for_test(
        TENANT,
        &medulla_handler_admin_test_harness::connector_pack_served::persistence_id(ADMIN),
        78,
        event,
    );
    while native_sweep(&served.state, &subscribed).await.unwrap() {}
    let (_, pending, dead) =
        consumer_standing(&served, "native:gone", "native-component-projection").await;
    assert_eq!((pending, dead), (0, 1));
    let again = medulla_rdf::mapping::export_triples(&core, &graph).unwrap();
    assert_eq!(again.len(), projected.len(), "no second node");
}

/// A pack ontology whose projection writes the connector's pack graph.
fn schema_ontology(connector: &str) -> Content {
    Content {
        kind: PackEntryKind::Ontology,
        uri: format!("ontology://{connector}/core.ttl"),
        name: "core.ttl".to_string(),
        media_type: "text/turtle",
        body: b"<https://example.org/Thing> a <http://www.w3.org/2002/07/owl#Class> ; <http://www.w3.org/2000/01/rdf-schema#subClassOf> <https://knuckles-team.github.io/ontology/core#DomainEntity> .\n".to_vec(),
        input_schema: None,
        annotations: PackAnnotations::default(),
        references: Vec::new(),
    }
}

/// Assign or withdraw the pack administration role on the registered `agent_id`, as an
/// operator does.
async fn set_pack_admin(served: &Served, agent_id: &str, held: bool) {
    use medulla_catalog_types::connector_pack::ids::PACK_ADMIN_ROLE;
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
    let mut state = served.state.write().await;
    let mut identity = state
        .isolation
        .get_identity(agent_id)
        .unwrap_or(AgentIdentity {
            agent_id: agent_id.to_string(),
            role: AgentRole::Agent,
            teams: Vec::new(),
            roles: Vec::new(),
        });
    identity.roles.retain(|role| role != PACK_ADMIN_ROLE);
    if held {
        identity.roles.push(PACK_ADMIN_ROLE.to_string());
    }
    state.isolation.try_register_agent(identity).unwrap();
}

/// The regular (non-System) agent the role cases import as.
const ROLE_IMPORTER: &str = "pack-served-role-importer";

// spec: MEDULLA-TYPED-PACKS-R074.1
/// Only a pack administrator's import writes a pack graph: the projection commits as the
/// importer named on the import record, the importer must hold `pack-admin` when the
/// projection runs, and an importer without it ends `ACCESS_DENIED` with its head `failed`.
/// The role's grants, not a System standing or a fixed service actor, are what let a regular
/// agent write the pack graphs; an agent without the role cannot write them.
#[tokio::test]
async fn a_pack_projection_commits_as_an_importer_holding_the_pack_admin_role() {
    use medulla_catalog_types::connector_pack::PackProjectionState;

    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let schema = "pack-admin-schema";
    let connector = ResourceId::new(schema).unwrap();
    set_pack_admin(&served, ROLE_IMPORTER, true).await;
    bind(&served, schema, ROLE_IMPORTER).await;
    let first = imported_as(
        &served,
        ROLE_IMPORTER,
        &build_pack(
            schema,
            &[tool(schema, "a", "Tool a."), schema_ontology(schema)],
        ),
        None,
    )
    .await;
    let store = served.state.write().await.ensure_agent_library().unwrap();
    assert_eq!(
        store
            .prepare_connector_pack_projection(TENANT, &connector)
            .unwrap()
            .importer,
        ROLE_IMPORTER,
        "the import record names the importer's agent id"
    );
    let subscribed = AtomicBool::new(false);
    while sweep(&served.state, &subscribed).await.unwrap() {}
    let applied = store
        .connector_pack_status(TENANT, &connector)
        .unwrap()
        .projection;
    assert!(
        matches!(applied, PackProjectionState::Applied { .. }),
        "a pack administrator's import projects: {applied:?}"
    );

    // Without the role the import itself is refused.
    set_pack_admin(&served, ROLE_IMPORTER, false).await;
    let refused = medulla_handler_admin_test_harness::connector_pack_served::refused(
        "Import",
        medulla_handler_admin_test_harness::connector_pack_served::import_as(
            &served,
            ROLE_IMPORTER,
            &build_pack(
                schema,
                &[
                    tool(schema, "a", "Tool a."),
                    tool(schema, "b", "Tool b."),
                    schema_ontology(schema),
                ],
            ),
            Some(medulla_handler_admin_test_harness::connector_pack_served::head_of(&first)),
        )
        .await,
    );
    assert!(refused.starts_with("ACCESS_DENIED"), "{refused}");

    // An importer that loses the role between its import and the projection is refused at
    // the projection: the head records ACCESS_DENIED.
    set_pack_admin(&served, ROLE_IMPORTER, true).await;
    imported_as(
        &served,
        ROLE_IMPORTER,
        &build_pack(
            schema,
            &[
                tool(schema, "a", "Tool a."),
                tool(schema, "c", "Tool c."),
                schema_ontology(schema),
            ],
        ),
        Some(medulla_handler_admin_test_harness::connector_pack_served::head_of(&first)),
    )
    .await;
    set_pack_admin(&served, ROLE_IMPORTER, false).await;
    while sweep(&served.state, &subscribed).await.unwrap() {}
    let failed = store
        .connector_pack_status(TENANT, &connector)
        .unwrap()
        .projection;
    match &failed {
        PackProjectionState::Failed { code, .. } => assert_eq!(code, "ACCESS_DENIED"),
        other => panic!("the projection ran without the role: {other:?}"),
    }

    // The role's grants decide a regular agent's access to the pack graphs.
    #[cfg(feature = "security")]
    {
        use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
        use medulla_isolation::isolation::AccessLevel;
        use medulla_protocol_contracts::support_04::GraphType;

        let graph = medulla_catalog_types::connector_pack::ids::pack_projection_graph_name(
            TENANT, &connector,
        )
        .unwrap();
        let mut state = served.state.write().await;
        for (agent_id, roles) in [
            (
                "pack-admin-agent",
                vec![medulla_catalog_types::connector_pack::ids::PACK_ADMIN_ROLE.to_string()],
            ),
            ("pack-other-agent", Vec::new()),
        ] {
            state
                .isolation
                .try_register_agent(AgentIdentity {
                    agent_id: agent_id.to_string(),
                    role: AgentRole::Agent,
                    teams: Vec::new(),
                    roles,
                })
                .unwrap();
        }
        let may = |agent: &str, graph: &str, access: AccessLevel| {
            state
                .isolation
                .check_access(agent, graph, GraphType::Global, None, access)
        };
        for target in [graph.as_str(), "__commons__"] {
            assert!(
                may("pack-admin-agent", target, AccessLevel::Read),
                "{target}"
            );
            assert!(
                may("pack-admin-agent", target, AccessLevel::Write),
                "{target}"
            );
            assert!(
                !may("pack-other-agent", target, AccessLevel::Write),
                "{target}"
            );
        }
        assert!(
            !may("pack-admin-agent", "tenant-graph", AccessLevel::Write),
            "the role writes pack graphs and the commons graph only"
        );
    }
}

/// The grants the pack administration role holds on the engine's policy, as the pair of the
/// resource a grant names and whether it is an unconditional allow of read or write.
#[cfg(feature = "security")]
async fn pack_admin_grants(served: &Served) -> Vec<(String, bool)> {
    use medulla_catalog_types::connector_pack::ids::PACK_ADMIN_ROLE;
    use medulla_identity_core_types::acl::{GrantEffect, RbacAction, ResourceSelector};

    let state = served.state.read().await;
    state
        .isolation
        .rbac()
        .grants()
        .iter()
        .filter(|grant| grant.role == PACK_ADMIN_ROLE)
        .map(|grant| {
            let resource = match &grant.resource {
                ResourceSelector::Pattern(pattern) => pattern.clone(),
                ResourceSelector::Graph(graph) => graph.clone(),
                _ => "other".to_string(),
            };
            let plain = grant.effect == GrantEffect::Allow
                && matches!(grant.action, RbacAction::Read | RbacAction::Write);
            (resource, plain)
        })
        .collect()
}

// spec: MEDULLA-TYPED-PACKS-R074.1
/// A registered System identity is a pack administrator without any role: named as the
/// connector's importer it imports and its head projects, on a fresh store with nothing
/// provisioned. A System identity the binding does not name is refused by the binding
/// (`IMPORTER_MISMATCH`), not by the role check.
#[tokio::test]
async fn a_system_identity_imports_and_projects_only_for_the_connector_it_is_bound_to() {
    use medulla_catalog_types::connector_pack::PackProjectionState;

    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let schema = "pack-admin-system-importer";
    let connector = ResourceId::new(schema).unwrap();
    bind(&served, schema, SECOND_APPROVER).await;
    let pack = build_pack(
        schema,
        &[tool(schema, "a", "Tool a."), schema_ontology(schema)],
    );
    assert_eq!(
        super::admin::rejected_codes(ok(
            "Import",
            medulla_handler_admin_test_harness::connector_pack_served::import(&served, &pack, None)
                .await
        )),
        [medulla_catalog_types::connector_pack::PackViolationCode::ImporterMismatch],
        "the binding, not the role check, refuses a System identity it does not name"
    );
    medulla_handler_admin_test_harness::connector_pack_served::imported_as(
        &served,
        SECOND_APPROVER,
        &pack,
        None,
    )
    .await;
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let subscribed = AtomicBool::new(false);
    while sweep(&served.state, &subscribed).await.unwrap() {}
    let applied = store
        .connector_pack_status(TENANT, &connector)
        .unwrap()
        .projection;
    assert!(
        matches!(applied, PackProjectionState::Applied { .. }),
        "a bound System importer's import projects: {applied:?}"
    );
}

// spec: MEDULLA-TYPED-PACKS-R074.1
/// The least-privilege route: a regular agent holding `pack-admin`, named as importer, imports
/// as the first operation on a fresh store (the role is defined by the projection, not before
/// the import) and its head projects; the same agent without the role is refused
/// `ACCESS_DENIED` at the import.
#[tokio::test]
async fn a_role_holding_agent_imports_first_on_a_fresh_store_and_one_without_the_role_is_refused() {
    use medulla_catalog_types::connector_pack::PackProjectionState;

    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let schema = "pack-admin-agent-first";
    let connector = ResourceId::new(schema).unwrap();
    let pack = build_pack(
        schema,
        &[tool(schema, "a", "Tool a."), schema_ontology(schema)],
    );
    bind(&served, schema, ROLE_IMPORTER).await;
    set_pack_admin(&served, ROLE_IMPORTER, false).await;
    let refused = medulla_handler_admin_test_harness::connector_pack_served::refused(
        "Import",
        medulla_handler_admin_test_harness::connector_pack_served::import_as(
            &served,
            ROLE_IMPORTER,
            &pack,
            None,
        )
        .await,
    );
    assert!(refused.starts_with("ACCESS_DENIED"), "{refused}");

    set_pack_admin(&served, ROLE_IMPORTER, true).await;
    medulla_handler_admin_test_harness::connector_pack_served::imported_as(
        &served,
        ROLE_IMPORTER,
        &pack,
        None,
    )
    .await;
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let subscribed = AtomicBool::new(false);
    while sweep(&served.state, &subscribed).await.unwrap() {}
    let applied = store
        .connector_pack_status(TENANT, &connector)
        .unwrap()
        .projection;
    assert!(
        matches!(applied, PackProjectionState::Applied { .. }),
        "the role holder's import projects: {applied:?}"
    );
}

// spec: MEDULLA-TYPED-PACKS-R074.1
/// The pack administration role is defined where every projection passes, not by the worker
/// alone: a forced `ConnectorPack.Reproject` that is the first operation on a fresh engine
/// (no sweep has run, so no role grant exists yet) projects the head, and the role then holds
/// exactly Read and Write on the pack graphs and the commons graph, nothing more.
#[cfg(feature = "security")]
#[tokio::test]
async fn a_forced_reproject_first_on_a_fresh_engine_defines_the_pack_admin_role_and_nothing_more() {
    use medulla_catalog_types::connector_pack::PackProjectionState;

    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let schema = "pack-admin-first-reproject";
    let connector = ResourceId::new(schema).unwrap();
    bind(&served, schema, ADMIN).await;
    imported(
        &served,
        &build_pack(
            schema,
            &[tool(schema, "a", "Tool a."), schema_ontology(schema)],
        ),
        None,
    )
    .await;
    assert!(
        pack_admin_grants(&served).await.is_empty(),
        "no worker has run, so the role is not yet defined"
    );
    let key = "reproject:pack-admin-first-reproject";
    let _: medulla_catalog_types::connector_pack::PackImportReceipt = ok(
        "Reproject",
        served
            .pack(
                key,
                medulla_catalog_types::connector_pack::ConnectorPackOp::Reproject {
                    request: medulla_catalog_types::connector_pack::ConnectorPackReprojectRequest {
                        context: medulla_handler_admin_test_harness::connector_pack_served::context(
                            key,
                        ),
                        connector: connector.clone(),
                    },
                },
            )
            .await,
    );
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let projection = store
        .connector_pack_status(TENANT, &connector)
        .unwrap()
        .projection;
    assert!(
        matches!(projection, PackProjectionState::Applied { .. }),
        "the forced reproject projects the head"
    );
    let mut grants = pack_admin_grants(&served).await;
    grants.sort();
    assert_eq!(
        grants,
        vec![
            ("__commons__".to_string(), true),
            ("__commons__".to_string(), true),
            ("pack__*".to_string(), true),
            ("pack__*".to_string(), true),
        ],
        "the role holds Read and Write on the pack graphs and the commons graph only"
    );
}
