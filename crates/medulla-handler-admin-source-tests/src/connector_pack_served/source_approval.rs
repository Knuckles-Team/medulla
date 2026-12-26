//! R722.2 served source approval and current-contract reset proof.

#[cfg(feature = "redb")]
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use std::collections::BTreeMap;
use std::sync::Arc;

use medulla_catalog_types::{
    connector_pack::PackAnnotations, connector_pack::PackEntryKind,
    connector_pack::PackSourceApproval,
};
use medulla_catalog_types::{
    foreign_read::ForeignReadAbortRequest, foreign_read::ForeignReadAbortResult,
    foreign_read::ForeignReadChunkRequest, foreign_read::ForeignReadChunkResult,
    foreign_read::ForeignReadCompleteRequest, foreign_read::ForeignReadCompleteResult,
    foreign_read::ForeignReadLimits, foreign_read::ForeignReadOpenRequest,
    foreign_read::ForeignReadOpenResult, foreign_read::ForeignReadRow,
    foreign_read::FOREIGN_READ_SCHEMA_VERSION,
};
use medulla_method_contract::contract::Digest256;
use medulla_server_ops::api::query_txn::query_support::canonical_plan_digest;

use medulla_handler_admin_test_harness::connector_pack_served::{
    approve_source, bind, build_pack, context, head_of, imported, ok, refused, tool, Content,
    Served, ADMIN, TENANT,
};
use medulla_persistence_catalog_ledgers::connector_pack::ConnectorPackCatalogExt;

/// The quota a registration without one of its own takes: the resolved
/// `foreign.default_quota.*` knobs, as the register handler resolves them.
fn default_quota() -> medulla_catalog_source_types::consolidation_isolation::SourceQuota {
    let knobs = medulla_server_request_context::knob_config::knobs();
    medulla_catalog_source_types::consolidation_isolation::SourceQuota {
        max_concurrent: u32::try_from(knobs.foreign_default_quota_max_concurrent)
            .unwrap_or(u32::MAX),
        max_rows: knobs.foreign_default_quota_max_rows,
        max_wall_ms: knobs.foreign_default_quota_max_wall_ms,
    }
}

fn ontology(connector: &str, body: String) -> Content {
    Content {
        kind: PackEntryKind::Ontology,
        uri: format!("ontology://{connector}/core.ttl"),
        name: "core.ttl".to_string(),
        media_type: "text/turtle",
        body: body.into_bytes(),
        input_schema: None,
        annotations: PackAnnotations::default(),
        references: Vec::new(),
    }
}

fn source_contract(connector: &str, body: String) -> Content {
    Content {
        kind: PackEntryKind::Resource,
        uri: format!("contract://{connector}"),
        name: "source-contract".to_string(),
        media_type: "text/turtle",
        body: body.into_bytes(),
        input_schema: None,
        annotations: PackAnnotations::default(),
        references: Vec::new(),
    }
}

const CONTRACT: &str = r#"@prefix ac: <https://knuckles-team.github.io/ontology/access#> .
<urn:supplier-contract> a ac:AccessContract ; ac:classIri <urn:Supplier> ;
 ac:sourceId "suppliers" ; ac:accessKind "mcp_tool" ; ac:operation "list_suppliers" ;
 ac:entity "Supplier" ; ac:keyField "id" ."#;

// spec: MEDULLA-FEDERATED-QUERY-R722.2
// spec: MEDULLA-FEDERATED-QUERY-R722.7
#[tokio::test]
async fn approve_source_requires_current_head_and_contract_digest() {
    let connector = "r722-approval";
    let served = Served::new();
    bind(&served, connector, ADMIN).await;
    let initial = build_pack(
        connector,
        &[
            tool(connector, "a", "A."),
            ontology(connector, CONTRACT.to_string()),
        ],
    );
    let first = imported(&served, &initial, None).await;
    let connector_id = medulla_method_contract::contract::ResourceId::new(connector).unwrap();
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let source = store
        .connector_pack_members(TENANT, &connector_id)
        .unwrap()
        .into_iter()
        .find(|member| !member.source_registrations.is_empty())
        .expect("the imported ontology has one source registration");
    let registration = &source.source_registrations[0];
    let contract_iri = registration.contract_iri.clone();
    let resource_uri = registration.resource_uri.clone();
    let contract_digest = source.body_sha256;
    drop(store);

    let first_head = head_of(&first);
    let wrong_key = "connector-pack:wrong-tenant:approve-source";
    let mut wrong_context = context(wrong_key);
    wrong_context.tenant_id = "tenant-other".to_string();
    let wrong_tenant = refused(
        "wrong-tenant source approval",
        served
            .call_as(
                ADMIN,
                &["*"],
                wrong_key,
                medulla_protocol_types::protocol::Method::ConnectorPack {
                    op: Box::new(
                        medulla_catalog_types::connector_pack::ConnectorPackOp::ApproveSource {
                            request:
                                medulla_catalog_types::connector_pack::ConnectorPackSourceApprovalRequest {
                                    context: wrong_context,
                                    connector: connector_id.clone(),
                                    contract_iri: contract_iri.clone(),
                                    resource_uri: resource_uri.clone(),
                                    expected_head: first_head.clone(),
                                    contract_digest,
                                },
                        },
                    ),
                },
            )
            .await,
    );
    assert!(wrong_tenant.contains("ACCESS_DENIED"), "{wrong_tenant}");

    let approved: medulla_catalog_types::connector_pack::ConnectorPackSourceApprovalResult = ok(
        "approve source",
        approve_source(
            &served,
            connector,
            &contract_iri,
            &resource_uri,
            first_head.clone(),
            contract_digest,
        )
        .await,
    );
    assert_eq!(approved.registration.approval, PackSourceApproval::Approved);
    assert_eq!(
        approved.schema_version,
        medulla_catalog_types::connector_pack::CONNECTOR_PACK_SCHEMA_VERSION
    );
    assert_eq!(approved.tenant_id, TENANT);
    assert_eq!(approved.connector, connector_id);
    assert_eq!(approved.head, first_head);
    assert!(!approved.batch_id.is_empty());
    assert!(approved.committed_version > 0);
    let store = served.state.write().await.ensure_agent_library().unwrap();
    assert!(store
        .verify_connector_pack_source_approval(&approved)
        .is_ok());
    let mut changed_receipt = approved.clone();
    changed_receipt.contract_digest = Digest256::from_bytes([0x5a; 32]);
    let refusal = store
        .verify_connector_pack_source_approval(&changed_receipt)
        .expect_err("a receipt with a changed body digest must not bind");
    assert!(refusal.contains("SOURCE_CONTRACT_MISMATCH"), "{refusal}");
    drop(store);
    let replay: medulla_catalog_types::connector_pack::ConnectorPackSourceApprovalResult = ok(
        "replay approved source",
        approve_source(
            &served,
            connector,
            &contract_iri,
            &resource_uri,
            first_head.clone(),
            contract_digest,
        )
        .await,
    );
    assert_eq!(replay, approved);

    // An unrelated member/head change keeps the same source body and contract
    // identity; the approved source must remain approved.
    let unrelated = build_pack(
        connector,
        &[
            tool(connector, "a", "A."),
            tool(connector, "b", "B."),
            ontology(connector, CONTRACT.to_string()),
        ],
    );
    let second = imported(&served, &unrelated, Some(first_head.clone())).await;
    assert_ne!(second.pack_digest, first.pack_digest);
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let current = store
        .connector_pack_members(TENANT, &connector_id)
        .unwrap()
        .into_iter()
        .find(|member| !member.source_registrations.is_empty())
        .expect("unchanged source member remains current");
    assert_eq!(
        current.source_registrations[0].approval,
        PackSourceApproval::Approved
    );
    drop(store);

    // A changed source body gets a new current head and is held again.
    let changed_body = CONTRACT.replace("list_suppliers", "list_customers");
    let changed = build_pack(
        connector,
        &[
            tool(connector, "a", "A."),
            ontology(connector, changed_body),
        ],
    );
    let third = imported(&served, &changed, Some(head_of(&second))).await;
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let changed_member = store
        .connector_pack_members(TENANT, &connector_id)
        .unwrap()
        .into_iter()
        .find(|member| !member.source_registrations.is_empty())
        .expect("changed source member remains current");
    assert_eq!(
        changed_member.source_registrations[0].approval,
        PackSourceApproval::Held
    );
    drop(store);

    let absent = refused(
        "absent source registration",
        approve_source(
            &served,
            connector,
            &contract_iri,
            "ontology://r722-approval/missing.ttl",
            head_of(&third),
            changed_member.body_sha256,
        )
        .await,
    );
    assert!(absent.contains("SOURCE_REGISTRATION_NOT_FOUND"), "{absent}");

    let stale = refused(
        "stale source approval",
        approve_source(
            &served,
            connector,
            &contract_iri,
            &resource_uri,
            head_of(&second),
            contract_digest,
        )
        .await,
    );
    assert!(stale.contains("PACK_HEAD_CONFLICT"), "{stale}");
    let mismatch = refused(
        "changed source digest",
        approve_source(
            &served,
            connector,
            &contract_iri,
            &resource_uri,
            head_of(&third),
            contract_digest,
        )
        .await,
    );
    assert!(mismatch.contains("SOURCE_CONTRACT_MISMATCH"), "{mismatch}");
}

/// The four host-driven lifecycle methods must be reachable through the same
/// authenticated dispatch boundary as pack admission. This proves the
/// registered, approved-source route; FleetSourceExecutor production fetching
/// remains a separate served acceptance leaf.
#[tokio::test]
async fn foreign_read_four_phase_uses_authenticated_dispatch() {
    let connector = "r722-four-phase";
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    bind(&served, connector, ADMIN).await;
    let initial = build_pack(
        connector,
        &[
            tool(connector, "a", "A."),
            source_contract(
                connector,
                format!(
                    r#"@prefix ac: <https://knuckles-team.github.io/ontology/access#> .
<data://{connector}/suppliers#access> a ac:AccessContract ;
 ac:classIri "urn:Supplier" ; ac:sourceId "{connector}/suppliers" ;
 ac:entity "suppliers" ; ac:keyField "id" ; ac:accessKind "mcp_tool" ;
 ac:operation "list_suppliers" ; ac:pagination "none" ."#
                ),
            ),
        ],
    );
    let first = imported(&served, &initial, None).await;
    let connector_id = medulla_method_contract::contract::ResourceId::new(connector).unwrap();
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let member = store
        .connector_pack_members(TENANT, &connector_id)
        .unwrap()
        .into_iter()
        .find(|member| !member.source_registrations.is_empty())
        .expect("source registration");
    let registration = member.source_registrations[0].clone();
    let contract_digest = member.body_sha256;
    drop(store);

    let approved: medulla_catalog_types::connector_pack::ConnectorPackSourceApprovalResult = ok(
        "approve source for four-phase route",
        approve_source(
            &served,
            connector,
            &registration.contract_iri,
            &registration.resource_uri,
            head_of(&first),
            contract_digest,
        )
        .await,
    );

    let source_name = registration.source_id.clone();
    let registered: String = ok(
        "register foreign source",
        served
            .call(
                "r722-four-phase:register",
                medulla_protocol_types::protocol::Method::RegisterForeignSource {
                    name: source_name.clone(),
                    quota: None,
                    source: medulla_query_types::wire::ForeignSourceSpec::Mcp {
                        server: connector.to_string(),
                        tool: "list_suppliers".to_string(),
                        capabilities: Default::default(),
                    },
                    acceleration: None,
                },
            )
            .await,
    );
    assert_eq!(registered, source_name);

    let limits = ForeignReadLimits {
        max_rows: 10,
        max_bytes: 1024,
        chunk_rows: 2,
        chunk_bytes: 512,
        deadline_ms: 10_000,
    };
    let plan =
        medulla_query_types::wire::Plan::new(vec![medulla_query_types::wire::Op::ForeignScan {
            source: Box::new(medulla_query_types::wire::ForeignSourceSpec::Named {
                name: source_name.clone(),
            }),
            join: false,
        }]);
    let plan_digest = canonical_plan_digest(&plan).unwrap();
    let query_digest = plan_digest;
    let opened: ForeignReadOpenResult = ok(
        "authenticated foreign read open",
        served
            .call(
                "r722-four-phase:open",
                medulla_protocol_types::protocol::Method::ForeignReadOpen {
                    request: Box::new(ForeignReadOpenRequest {
                        schema_version: FOREIGN_READ_SCHEMA_VERSION,
                        source_name: source_name.clone(),
                        approval: approved.clone(),
                        plan_digest,
                        query_digest,
                        limits,
                        submission: None,
                    }),
                },
            )
            .await,
    );
    assert_eq!(opened.execution.query_digest, query_digest);
    assert_eq!(opened.next_sequence, 0);
    assert_eq!(opened.source_identity.source_ref, registration.resource_uri);

    let chunked: ForeignReadChunkResult = ok(
        "authenticated foreign read chunk",
        served
            .call(
                "r722-four-phase:chunk",
                medulla_protocol_types::protocol::Method::ForeignReadChunk {
                    request: ForeignReadChunkRequest {
                        execution: opened.execution,
                        sequence: 0,
                        source_identity: opened.source_identity.clone(),
                        rows: vec![ForeignReadRow {
                            id: "supplier-1".to_string(),
                            score: Some(0.5),
                            columns: BTreeMap::from([(
                                "name".to_string(),
                                serde_json::Value::String("Acme".to_string()),
                            )]),
                            provenance: vec!["r722-four-phase:supplier-1".to_string()],
                        }],
                    },
                },
            )
            .await,
    );
    assert_eq!(chunked.accepted_rows, 1);
    assert_eq!(chunked.next_sequence, 1);

    let completed: ForeignReadCompleteResult = ok(
        "authenticated foreign read complete",
        served
            .call(
                "r722-four-phase:complete",
                medulla_protocol_types::protocol::Method::ForeignReadComplete {
                    request: ForeignReadCompleteRequest {
                        execution: opened.execution,
                        sequence: 1,
                    },
                },
            )
            .await,
    );
    assert_eq!(completed.total_rows, 1);

    let response = served
        .call(
            "r722-four-phase:query",
            medulla_protocol_types::protocol::Method::UnifiedQuery {
                plan: plan.clone(),
                foreign_execution: Some(opened.execution),

                foreign_executions: Default::default(),
                code_map: None,
                spec_report: None,
                retrieval: None,
                latency_class: Default::default(),
            },
        )
        .await;
    let raw = match &response.result {
        Some(medulla_protocol_contracts::support_04::ResultPayload::Raw(bytes)) => bytes,
        other => panic!("expected foreign rows, got {other:?}"),
    };
    let rows: Vec<medulla_types::unified_row::UnifiedRow> = rmp_serde::from_slice(raw).unwrap();
    let ranked: Vec<(&str, Option<f32>)> = rows
        .iter()
        .map(|row| (row.id.as_str(), row.score))
        .collect();
    assert_eq!(ranked, vec![("supplier-1", Some(0.5))]);
    let replay = served
        .call(
            "r722-four-phase:query-replay",
            medulla_protocol_types::protocol::Method::UnifiedQuery {
                plan,
                foreign_execution: Some(opened.execution),

                foreign_executions: Default::default(),
                code_map: None,
                spec_report: None,
                retrieval: None,
                latency_class: Default::default(),
            },
        )
        .await;
    assert!(refused("replay", replay).contains("FOREIGN_READ_REPLAY"));

    let abort_query_digest = Digest256::sha256(b"r722-four-phase-abort-query");
    let abort_opened: ForeignReadOpenResult = ok(
        "authenticated foreign read abort open",
        served
            .call(
                "r722-four-phase:abort-open",
                medulla_protocol_types::protocol::Method::ForeignReadOpen {
                    request: Box::new(ForeignReadOpenRequest {
                        schema_version: FOREIGN_READ_SCHEMA_VERSION,
                        source_name,
                        approval: approved,
                        plan_digest,
                        query_digest: abort_query_digest,
                        limits,
                        submission: None,
                    }),
                },
            )
            .await,
    );
    let aborted: ForeignReadAbortResult = ok(
        "authenticated foreign read abort",
        served
            .call(
                "r722-four-phase:abort",
                medulla_protocol_types::protocol::Method::ForeignReadAbort {
                    request: ForeignReadAbortRequest {
                        execution: abort_opened.execution,
                        sequence: 0,
                        reason: "test cleanup".to_string(),
                    },
                },
            )
            .await,
    );
    assert_eq!(aborted.sequence, 0);
    assert_eq!(aborted.reason, "test cleanup");
}

struct BoundRows;

impl medulla_federation_foreign_sources::federation::ForeignSource for BoundRows {
    fn fetch(&self) -> Result<medulla_exec_incremental::rowset::RowSet, String> {
        Ok(medulla_exec_incremental::rowset::RowSet::from_ids([
            "bound-row".to_string(),
        ]))
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R722.3
#[tokio::test]
async fn bind_for_requires_owner_catalog_and_rechecks_approval() {
    let connector = "r722-bind";
    let served = Served::new();
    bind(&served, connector, ADMIN).await;
    let initial = build_pack(
        connector,
        &[
            tool(connector, "a", "A."),
            ontology(connector, CONTRACT.to_string()),
        ],
    );
    let first = imported(&served, &initial, None).await;
    let connector_id = medulla_method_contract::contract::ResourceId::new(connector).unwrap();
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let member = store
        .connector_pack_members(TENANT, &connector_id)
        .unwrap()
        .into_iter()
        .find(|member| !member.source_registrations.is_empty())
        .expect("source registration");
    let registration = member.source_registrations[0].clone();
    let digest = member.body_sha256;
    drop(store);
    let approved: medulla_catalog_types::connector_pack::ConnectorPackSourceApprovalResult = ok(
        "approve source for binding",
        approve_source(
            &served,
            connector,
            &registration.contract_iri,
            &registration.resource_uri,
            head_of(&first),
            digest,
        )
        .await,
    );

    let caller = medulla_server_request_context::carrier::CarrierAuthority::from_verified(
        &medulla_server_request_identity::authority_context::VerifiedRequestContext::verified_for_test(ADMIN),
    )
    .unwrap();
    let spec = medulla_query_types::wire::ForeignSourceSpec::Mcp {
        server: connector.to_string(),
        tool: "list_suppliers".to_string(),
        capabilities: Default::default(),
    };
    let catalog =
        medulla_server_ops::api::query_txn::foreign_catalog::ForeignSourceCatalog::default();
    catalog
        .register(
            &caller,
            registration.source_id.clone(),
            spec.clone(),
            default_quota(),
            None,
        )
        .unwrap();
    let descriptor =
        medulla_server_ops::api::query_txn::foreign_catalog::ForeignSourceBindingDescriptor {
            name: registration.source_id.clone(),
            spec,
            registration: approved.registration.clone(),
            contract_digest: approved.contract_digest,
        };
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let scoped = catalog
        .bind_for(
            &caller,
            store.as_ref(),
            &medulla_isolation::isolation::IsolationLayer::new(),
            &approved,
            &descriptor,
            Arc::new(BoundRows),
        )
        .expect("approved source binds only from its owner's catalog");
    assert_eq!(
        scoped.registry().resolve(&descriptor.name).unwrap().ids(),
        vec!["bound-row"]
    );
    drop(store);

    // A durable approval for one MCP operation must never authorize another
    // operation or a different transport, even when both values are registered
    // in the same owner's catalog.
    for wrong_spec in [
        medulla_query_types::wire::ForeignSourceSpec::Mcp {
            server: connector.to_string(),
            tool: "list_customers".to_string(),
            capabilities: Default::default(),
        },
        medulla_query_types::wire::ForeignSourceSpec::Api {
            operation: "list_suppliers".to_string(),
            capabilities: Default::default(),
        },
    ] {
        let wrong_catalog =
            medulla_server_ops::api::query_txn::foreign_catalog::ForeignSourceCatalog::default();
        wrong_catalog
            .register(
                &caller,
                registration.source_id.clone(),
                wrong_spec.clone(),
                default_quota(),
                None,
            )
            .unwrap();
        let mut wrong_descriptor = descriptor.clone();
        wrong_descriptor.spec = wrong_spec;
        let store = served.state.write().await.ensure_agent_library().unwrap();
        let refusal = match wrong_catalog.bind_for(
            &caller,
            store.as_ref(),
            &medulla_isolation::isolation::IsolationLayer::new(),
            &approved,
            &wrong_descriptor,
            Arc::new(BoundRows),
        ) {
            Ok(_) => panic!("a different source operation must not bind"),
            Err(error) => error,
        };
        assert!(refusal.contains("SOURCE_BINDING_MISMATCH"), "{refusal}");
    }

    let mut held_receipt = approved.clone();
    held_receipt.registration.approval = PackSourceApproval::Held;
    let mut held_descriptor = descriptor.clone();
    held_descriptor.registration.approval = PackSourceApproval::Held;
    let held_refusal = match catalog.bind_for(
        &caller,
        served
            .state
            .write()
            .await
            .ensure_agent_library()
            .unwrap()
            .as_ref(),
        &medulla_isolation::isolation::IsolationLayer::new(),
        &held_receipt,
        &held_descriptor,
        Arc::new(BoundRows),
    ) {
        Ok(_) => panic!("a held registration must not bind"),
        Err(error) => error,
    };
    assert!(
        held_refusal.contains("SOURCE_APPROVAL_NOT_ADMITTED"),
        "{held_refusal}"
    );

    let mut stale_receipt = approved.clone();
    stale_receipt.head.binding_revision += 1;
    let stale_refusal = match catalog.bind_for(
        &caller,
        served
            .state
            .write()
            .await
            .ensure_agent_library()
            .unwrap()
            .as_ref(),
        &medulla_isolation::isolation::IsolationLayer::new(),
        &stale_receipt,
        &descriptor,
        Arc::new(BoundRows),
    ) {
        Ok(_) => panic!("a stale head receipt must not bind"),
        Err(error) => error,
    };
    assert!(
        stale_refusal.contains("PACK_HEAD_CONFLICT"),
        "{stale_refusal}"
    );

    let mut changed_body = approved.clone();
    changed_body.contract_digest = Digest256::from_bytes([0x33; 32]);
    let mut changed_descriptor = descriptor.clone();
    changed_descriptor.contract_digest = changed_body.contract_digest;
    let body_refusal = match catalog.bind_for(
        &caller,
        served
            .state
            .write()
            .await
            .ensure_agent_library()
            .unwrap()
            .as_ref(),
        &medulla_isolation::isolation::IsolationLayer::new(),
        &changed_body,
        &changed_descriptor,
        Arc::new(BoundRows),
    ) {
        Ok(_) => panic!("a receipt naming a changed body must not bind"),
        Err(error) => error,
    };
    assert!(
        body_refusal.contains("SOURCE_CONTRACT_MISMATCH"),
        "{body_refusal}"
    );

    let mut changed_spec = descriptor.clone();
    changed_spec.spec = medulla_query_types::wire::ForeignSourceSpec::Api {
        operation: "different_operation".to_string(),
        capabilities: Default::default(),
    };
    let spec_refusal = match catalog.bind_for(
        &caller,
        served
            .state
            .write()
            .await
            .ensure_agent_library()
            .unwrap()
            .as_ref(),
        &medulla_isolation::isolation::IsolationLayer::new(),
        &approved,
        &changed_spec,
        Arc::new(BoundRows),
    ) {
        Ok(_) => panic!("a descriptor different from the owner catalog must not bind"),
        Err(error) => error,
    };
    assert!(
        spec_refusal.contains("SOURCE_BINDING_MISMATCH"),
        "{spec_refusal}"
    );

    let other = medulla_server_request_context::carrier::CarrierAuthority::from_verified(
        &medulla_server_request_identity::authority_context::VerifiedRequestContext::verified_for_test(
            "other-agent",
        ),
    )
    .unwrap();
    let refused = match catalog.bind_for(
        &other,
        served
            .state
            .write()
            .await
            .ensure_agent_library()
            .unwrap()
            .as_ref(),
        &medulla_isolation::isolation::IsolationLayer::new(),
        &approved,
        &descriptor,
        Arc::new(BoundRows),
    ) {
        Ok(_) => panic!("same-tenant non-owner must not use the owner's catalog entry"),
        Err(error) => error,
    };
    assert!(
        refused.contains("SOURCE_BINDING_NOT_REGISTERED"),
        "{refused}"
    );

    let wrong_tenant = medulla_server_request_context::carrier::CarrierAuthority::from_verified(
        &medulla_server_request_identity::authority_context::VerifiedRequestContext::verified_for_test_in_tenant(
            ADMIN,
            "tenant-other",
        ),
    )
    .unwrap();
    let tenant_refusal = match catalog.bind_for(
        &wrong_tenant,
        served
            .state
            .write()
            .await
            .ensure_agent_library()
            .unwrap()
            .as_ref(),
        &medulla_isolation::isolation::IsolationLayer::new(),
        &approved,
        &descriptor,
        Arc::new(BoundRows),
    ) {
        Ok(_) => panic!("a source approval from another tenant must not bind"),
        Err(error) => error,
    };
    assert!(tenant_refusal.contains("ACCESS_DENIED"), "{tenant_refusal}");
}

/// The request graph that holds the records two approved sources link.
const LINK_GRAPH: &str = "r722links";

/// Approve the `owl:sameAs` link between the record `row_id` of each of the two `sources`: a
/// read of two or more sources joins only across an approved link (MEDULLA-CQ-XSRC-R004.5).
/// Returns the canonical id a joined row answers with, the smaller of the two node ids.
async fn link_shared_record(served: &Served, sources: &[String], row_id: &str) -> String {
    use medulla_catalog_source_types::entity_link_proposal::{
        AttachedApplication, EntityLinkApproval, EntityRef, SAME_AS_RELATIONSHIP,
    };
    use medulla_protocol_types::protocol::Method;
    let created = served
        .call_on(
            LINK_GRAPH,
            "r722-links:create",
            Method::CreateGraph {
                graph_name: LINK_GRAPH.to_string(),
                graph_type: medulla_protocol_contracts::support_04::GraphType::Global,
            },
        )
        .await;
    assert!(created.error.is_none(), "{created:?}");
    let [left, right] = sources else {
        panic!("two sources link one record, got {sources:?}");
    };
    let [left, right] = [left, right].map(|source| EntityRef {
        application: AttachedApplication::new(source.as_str()).unwrap(),
        entity_id: row_id.to_string(),
    });
    for entity in [&left, &right] {
        let added = served
            .call_on(
                LINK_GRAPH,
                &format!("r722-links:add:{}", entity.node_id()),
                Method::AddNode {
                    node_id: entity.node_id(),
                    properties_msgpack: rmp_serde::to_vec_named(
                        &serde_json::json!({ "type": "Entity", "name": "Shared item" }),
                    )
                    .unwrap(),
                },
            )
            .await;
        assert!(added.error.is_none(), "{added:?}");
    }
    let canonical = left.node_id().min(right.node_id());
    let approval: EntityLinkApproval = ok(
        "approve the link",
        served
            .call_on(
                LINK_GRAPH,
                "r722-links:approve",
                Method::ApproveEntityLink { left, right },
            )
            .await,
    );
    assert_eq!(approval.predicate, SAME_AS_RELATIONSHIP);
    assert_eq!(approval.proposal.approved_by.as_deref(), Some(ADMIN));
    canonical
}

/// One admitted query consumes two individually approved source executions, joined
/// across the approved link of their records.
#[tokio::test]
async fn two_approved_sources_join_once_and_duplicate_refuses_atomically() {
    use medulla_method_contract::contract::BoundedVec;
    let connector = "r722-two-sources";
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    bind(&served, connector, ADMIN).await;
    let contract = format!(
        r#"@prefix ac: <https://knuckles-team.github.io/ontology/access#> .
<data://{connector}/first#access> a ac:AccessContract ; ac:classIri "urn:Item" ; ac:sourceId "{connector}/first" ; ac:entity "first" ; ac:keyField "id" ; ac:accessKind "mcp_tool" ; ac:operation "list_first" ; ac:pagination "none" .
<data://{connector}/second#access> a ac:AccessContract ; ac:classIri "urn:Item" ; ac:sourceId "{connector}/second" ; ac:entity "second" ; ac:keyField "id" ; ac:accessKind "mcp_tool" ; ac:operation "list_second" ; ac:pagination "none" ."#
    );
    let pack = build_pack(
        connector,
        &[
            tool(connector, "list_first", "First source."),
            tool(connector, "list_second", "Second source."),
            source_contract(connector, contract),
        ],
    );
    let imported_pack = imported(&served, &pack, None).await;
    let connector_id = medulla_method_contract::contract::ResourceId::new(connector).unwrap();
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let member = store
        .connector_pack_members(TENANT, &connector_id)
        .unwrap()
        .into_iter()
        .find(|member| member.uri == format!("contract://{connector}"))
        .unwrap();
    let registrations = member.source_registrations.clone();
    let contract_digest = member.body_sha256;
    drop(store);
    assert_eq!(registrations.len(), 2);
    let names: Vec<String> = registrations
        .iter()
        .map(|item| item.source_id.clone())
        .collect();
    let joined_id = link_shared_record(&served, &names, "shared-1").await;
    let plan = medulla_query_types::wire::Plan::new(
        names
            .iter()
            .enumerate()
            .map(|(index, name)| medulla_query_types::wire::Op::ForeignScan {
                source: Box::new(medulla_query_types::wire::ForeignSourceSpec::Named {
                    name: name.clone(),
                }),
                join: index != 0,
            })
            .collect(),
    );
    let digest = canonical_plan_digest(&plan).unwrap();
    // The pin 3.3.5 returned for the same plan: its bytes in the writer's key order.
    let digest_3_3_5 = Digest256::sha256(&rmp_serde::to_vec_named(&plan).unwrap());
    assert_ne!(digest, digest_3_3_5);
    let mut executions = Vec::new();
    let mut approvals = Vec::new();
    for registration in &registrations {
        let approved: medulla_catalog_types::connector_pack::ConnectorPackSourceApprovalResult = ok(
            "approve source",
            approve_source(
                &served,
                connector,
                &registration.contract_iri,
                &registration.resource_uri,
                head_of(&imported_pack),
                contract_digest,
            )
            .await,
        );
        approvals.push(approved.clone());
        let _: String = ok(
            "register source",
            served
                .call(
                    &format!("r722-two-sources:register:{}", registration.source_id),
                    medulla_protocol_types::protocol::Method::RegisterForeignSource {
                        name: registration.source_id.clone(),
                        quota: None,
                        source: medulla_query_types::wire::ForeignSourceSpec::Mcp {
                            server: connector.to_string(),
                            tool: registration.operation.clone(),
                            capabilities: Default::default(),
                        },
                        acceleration: None,
                    },
                )
                .await,
        );
        let opened: ForeignReadOpenResult = ok(
            "open",
            served
                .call(
                    &format!("r722-two-sources:open:{}", registration.source_id),
                    medulla_protocol_types::protocol::Method::ForeignReadOpen {
                        request: Box::new(ForeignReadOpenRequest {
                            schema_version: FOREIGN_READ_SCHEMA_VERSION,
                            source_name: registration.source_id.clone(),
                            approval: approved,
                            plan_digest: digest,
                            query_digest: digest,
                            limits: ForeignReadLimits {
                                max_rows: 10,
                                max_bytes: 1024,
                                chunk_rows: 2,
                                chunk_bytes: 512,
                                deadline_ms: 10_000,
                            },
                            submission: None,
                        }),
                    },
                )
                .await,
        );
        let _: ForeignReadChunkResult = ok(
            "chunk",
            served
                .call(
                    &format!("r722-two-sources:chunk:{}", registration.source_id),
                    medulla_protocol_types::protocol::Method::ForeignReadChunk {
                        request: ForeignReadChunkRequest {
                            execution: opened.execution,
                            sequence: 0,
                            source_identity: opened.source_identity,
                            rows: vec![ForeignReadRow {
                                id: "shared-1".into(),
                                score: Some(0.5),
                                columns: BTreeMap::new(),
                                provenance: Vec::new(),
                            }],
                        },
                    },
                )
                .await,
        );
        let _: ForeignReadCompleteResult = ok(
            "complete",
            served
                .call(
                    &format!("r722-two-sources:complete:{}", registration.source_id),
                    medulla_protocol_types::protocol::Method::ForeignReadComplete {
                        request: ForeignReadCompleteRequest {
                            execution: opened.execution,
                            sequence: 1,
                        },
                    },
                )
                .await,
        );
        executions.push(opened.execution);
    }
    let duplicate = served
        .call(
            "r722-two-sources:duplicate",
            medulla_protocol_types::protocol::Method::UnifiedQuery {
                plan: plan.clone(),
                foreign_execution: None,
                foreign_executions: BoundedVec::new(vec![executions[0], executions[0]]).unwrap(),
                code_map: None,
                spec_report: None,
                retrieval: None,
                latency_class: Default::default(),
            },
        )
        .await;
    let duplicate_error = refused("duplicate", duplicate);
    assert!(
        duplicate_error.contains("INVALID_ARGUMENT"),
        "{duplicate_error}"
    );
    let mut wrong_query = executions.clone();
    wrong_query[1].query_digest = Digest256::sha256(b"different-query");
    let mismatch = served
        .call(
            "r722-two-sources:mismatch",
            medulla_protocol_types::protocol::Method::UnifiedQuery {
                plan: plan.clone(),
                foreign_execution: None,
                foreign_executions: BoundedVec::new(wrong_query).unwrap(),
                code_map: None,
                spec_report: None,
                retrieval: None,
                latency_class: Default::default(),
            },
        )
        .await;
    let mismatch_error = refused("mismatch", mismatch);
    assert!(
        mismatch_error.contains("FOREIGN_READ_QUERY_MISMATCH"),
        "{mismatch_error}"
    );
    for (name, plan_digest, query_digest, code) in [
        ("query", digest, digest_3_3_5, "FOREIGN_READ_QUERY_MISMATCH"),
        ("plan", digest_3_3_5, digest, "FOREIGN_READ_PLAN_MISMATCH"),
    ] {
        let opened: ForeignReadOpenResult = ok(
            "open with a 3.3.5 pin",
            served
                .call(
                    &format!("r722-two-sources:open-3.3.5:{name}"),
                    medulla_protocol_types::protocol::Method::ForeignReadOpen {
                        request: Box::new(ForeignReadOpenRequest {
                            schema_version: FOREIGN_READ_SCHEMA_VERSION,
                            source_name: names[0].clone(),
                            approval: approvals[0].clone(),
                            plan_digest,
                            query_digest,
                            limits: ForeignReadLimits {
                                max_rows: 10,
                                max_bytes: 1024,
                                chunk_rows: 2,
                                chunk_bytes: 512,
                                deadline_ms: 10_000,
                            },
                            submission: None,
                        }),
                    },
                )
                .await,
        );
        let refusal = served
            .call(
                &format!("r722-two-sources:query-3.3.5:{name}"),
                medulla_protocol_types::protocol::Method::UnifiedQuery {
                    plan: plan.clone(),
                    foreign_execution: None,
                    foreign_executions: BoundedVec::new(vec![opened.execution, executions[1]])
                        .unwrap(),
                    code_map: None,
                    spec_report: None,
                    retrieval: None,
                    latency_class: Default::default(),
                },
            )
            .await;
        assert_eq!(refusal.error.as_deref(), Some(code), "{refusal:?}");
        let help = refusal.error_detail.as_deref().unwrap_or_default();
        assert!(help.contains("run EXPLAIN again"), "{refusal:?}");
    }
    let result = served
        .call_on(
            LINK_GRAPH,
            "r722-two-sources:query",
            medulla_protocol_types::protocol::Method::UnifiedQuery {
                plan: plan.clone(),
                foreign_execution: None,
                foreign_executions: BoundedVec::new(executions.clone()).unwrap(),
                code_map: None,
                spec_report: None,
                retrieval: None,
                latency_class: Default::default(),
            },
        )
        .await;
    let raw = match &result.result {
        Some(medulla_protocol_contracts::support_04::ResultPayload::Raw(bytes)) => bytes,
        other => panic!("expected joined rows, got {other:?}"),
    };
    let rows: Vec<medulla_types::unified_row::UnifiedRow> = rmp_serde::from_slice(raw).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, joined_id);
    let replay = served
        .call(
            "r722-two-sources:replay",
            medulla_protocol_types::protocol::Method::UnifiedQuery {
                plan,
                foreign_execution: None,
                foreign_executions: BoundedVec::new(executions).unwrap(),
                code_map: None,
                spec_report: None,
                retrieval: None,
                latency_class: Default::default(),
            },
        )
        .await;
    assert!(refused("replay", replay).contains("FOREIGN_READ_REPLAY"));
}

/// One imported pack with one approved, registered source: the receipt and the source name.
#[cfg(feature = "federation-sql")]
struct ApprovedSource {
    receipt: medulla_catalog_types::connector_pack::ConnectorPackSourceApprovalResult,
    source: String,
}

#[cfg(feature = "federation-sql")]
async fn approved_source(served: &Served, connector: &str) -> ApprovedSource {
    bind(served, connector, ADMIN).await;
    let pack = build_pack(
        connector,
        &[
            tool(connector, "a", "A."),
            source_contract(
                connector,
                format!(
                    r#"@prefix ac: <https://knuckles-team.github.io/ontology/access#> .
<data://{connector}/suppliers#access> a ac:AccessContract ;
 ac:classIri "urn:Supplier" ; ac:sourceId "{connector}/suppliers" ;
 ac:entity "suppliers" ; ac:keyField "id" ; ac:accessKind "mcp_tool" ;
 ac:operation "list_suppliers" ; ac:pagination "none" ."#
                ),
            ),
        ],
    );
    let first = imported(served, &pack, None).await;
    let connector_id = medulla_method_contract::contract::ResourceId::new(connector).unwrap();
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let member = store
        .connector_pack_members(TENANT, &connector_id)
        .unwrap()
        .into_iter()
        .find(|member| !member.source_registrations.is_empty())
        .expect("source registration");
    let registration = member.source_registrations[0].clone();
    let contract_digest = member.body_sha256;
    drop(store);
    let receipt = ok(
        "approve source",
        approve_source(
            served,
            connector,
            &registration.contract_iri,
            &registration.resource_uri,
            head_of(&first),
            contract_digest,
        )
        .await,
    );
    let source = registration.source_id.clone();
    let registered: String = ok(
        "register foreign source",
        served
            .call(
                &format!("{connector}:register"),
                medulla_protocol_types::protocol::Method::RegisterForeignSource {
                    name: source.clone(),
                    quota: None,
                    source: medulla_query_types::wire::ForeignSourceSpec::Mcp {
                        server: connector.to_string(),
                        tool: "list_suppliers".to_string(),
                        capabilities: Default::default(),
                    },
                    acceleration: None,
                },
            )
            .await,
    );
    assert_eq!(registered, source);
    ApprovedSource { receipt, source }
}

/// The scope the dedicated source-query issuer requires.
#[cfg(feature = "federation-sql")]
const APPROVE_SCOPE: &str = "source:approve-query";
/// The approving principal also reads the source it approves: `verify_registered_for` requires read
/// authority on the registered binding (MEDULLA-FEDERATED-QUERY-R085.2 admission step 2).
const READ_SCOPE: &str = "kg:read";

#[cfg(feature = "federation-sql")]
fn source_query(
    approved: &ApprovedSource,
    expires_in_ms: u64,
) -> medulla_result_types::source_query::SourceQueryRequest {
    use medulla_result_types::source_query::{
        SourceQueryDialect, SourceQueryLimits, SourceQueryParameter, SourceQueryRequest,
        SourceQueryValue,
    };
    SourceQueryRequest {
        schema_version: 1,
        source_ref: approved.source.clone(),
        source_revision: approved.receipt.committed_version.to_string(),
        schema_digest: approved.receipt.contract_digest.to_hex(),
        snapshot_ref: approved.receipt.head.pack_digest.to_hex(),
        dialect: SourceQueryDialect::Postgres,
        sql: "SELECT id FROM suppliers WHERE name = $1".into(),
        parameters: vec![SourceQueryParameter {
            position: 1,
            value: SourceQueryValue::Text("Acme".into()),
        }],
        limits: SourceQueryLimits {
            max_rows: 10,
            max_bytes: 1_048_576,
            chunk_rows: 5,
            chunk_bytes: 65_536,
            queue_depth: 2,
            queue_bytes: 1_048_576,
            deadline_ms: 10_000,
            max_resident_bytes: 8_388_608,
        },
        requested_expires_at_ms: medulla_server_api::txn::now_ms() + expires_in_ms,
        idempotency_key: "body-key".into(),
    }
}

/// Issue one approval through the served native issuer.
#[cfg(feature = "federation-sql")]
async fn issue_source_query(
    served: &Served,
    approved: &ApprovedSource,
    key: &str,
    expires_in_ms: u64,
) -> medulla_result_types::source_query::ApprovedSourceQuery {
    let issued: medulla_work_types_orchestration::source_query_approval::SourceQueryApprovalIssued = ok(
        "ApproveSourceQuery",
        served
            .call_as(
                ADMIN,
                &[APPROVE_SCOPE, READ_SCOPE],
                key,
                medulla_protocol_types::protocol::Method::ApproveSourceQuery {
                    request: Box::new(
                        medulla_work_types_orchestration::source_query_approval::ApproveSourceQueryRequest {
                            tenant: TENANT.into(),
                            query: source_query(approved, expires_in_ms),
                            admission: None,
                        },
                    ),
                    source_approval: Box::new(approved.receipt.clone()),
                },
            )
            .await,
    );
    assert_eq!(
        issued.outcome,
        medulla_work_types_orchestration::control_lease::ControlLeaseIssueOutcome::Issued
    );
    issued
        .approved
        .expect("an issued approval carries the approved query")
}

/// The check of `approved` against the identities it was issued for.
#[cfg(feature = "federation-sql")]
fn source_query_check(
    approved: &medulla_result_types::source_query::ApprovedSourceQuery,
) -> medulla_result_types::source_query::SourceQueryApprovalCheck {
    medulla_result_types::source_query::SourceQueryApprovalCheck {
        approved_query: approved.clone(),
        observed_source_revision: approved.request.source_revision.clone(),
        observed_schema_digest: approved.request.schema_digest.clone(),
        observed_snapshot_ref: approved.request.snapshot_ref.clone(),
        boundary: medulla_result_types::source_query::SourceQueryBoundary::Start,
    }
}

#[cfg(feature = "federation-sql")]
async fn verify_source_query(
    served: &Served,
    approved: &ApprovedSource,
    key: &str,
    check: medulla_result_types::source_query::SourceQueryApprovalCheck,
) -> medulla_protocol_contracts::support_04::Response {
    // The verifier presents the scopes the approval was issued under: the stored grant binds the
    // carrier authority digest, which covers the scope set (R085.2, R085.3 step 6).
    served
        .call_as(
            ADMIN,
            &[APPROVE_SCOPE, READ_SCOPE],
            key,
            medulla_protocol_types::protocol::Method::VerifySourceQueryApproval {
                request: Box::new(check),
                source_approval: Box::new(approved.receipt.clone()),
            },
        )
        .await
}

/// Revoke the approval's lease at `revision`.
#[cfg(feature = "federation-sql")]
async fn revoke_source_query(served: &Served, approval_id: &str, revision: u64, key: &str) {
    let _: serde_json::Value = ok(
        "TransitionControlLease",
        served
            .call(
                key,
                medulla_protocol_types::protocol::Method::TransitionControlLease {
                    request: medulla_work_types_orchestration::control_lease::TransitionControlLeaseRequest {
                        tenant: TENANT.into(),
                        lease_id: approval_id.to_string(),
                        expected_revision: revision,
                        to: medulla_work_types_orchestration::control_lease::ControlLeaseTarget::Revoked,
                        decided_by: String::new(),
                        pending_call_consumption: None,
                        idempotency_key: key.to_string(),
                    },
                },
            )
            .await,
    );
}

// spec: MEDULLA-FEDERATED-QUERY-R085.3
#[cfg(feature = "federation-sql")]
#[tokio::test]
async fn changed_or_revoked_approval_refuses() {
    use medulla_result_types::source_query::SourceQueryApprovalValidity;
    let connector = "r085-verify";
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let source = approved_source(&served, connector).await;
    let approved = issue_source_query(&served, &source, "r085-verify:issue", 60_000).await;

    // A live approval verifies and the read writes nothing: the lease revision stands.
    let first: SourceQueryApprovalValidity = ok(
        "verify",
        verify_source_query(
            &served,
            &source,
            "r085-verify:ok-1",
            source_query_check(&approved),
        )
        .await,
    );
    let again: SourceQueryApprovalValidity = ok(
        "verify again",
        verify_source_query(
            &served,
            &source,
            "r085-verify:ok-2",
            source_query_check(&approved),
        )
        .await,
    );
    assert_eq!(first.approval_id, approved.approval_id);
    assert_eq!(first.query_id, approved.query_id);
    assert_eq!(first.query_digest, approved.query_digest);
    assert_eq!(
        first.lease_revision, again.lease_revision,
        "verify writes nothing"
    );
    assert_eq!(
        first.valid_until_ms,
        approved.expires_at_ms.min(approved.hard_expires_at_ms)
    );

    // Changing any request field or expiry refuses SOURCE_QUERY_UNAUTHORIZED.
    let mut sql = approved.clone();
    // Still a valid query (one placeholder, one parameter), so the refusal is step 3's
    // digest recompute and not step 2's validation.
    sql.request.sql = "SELECT id FROM suppliers WHERE name <> $1".into();
    let mut expiry = approved.clone();
    expiry.expires_at_ms += 1;
    for (label, changed) in [("sql", sql), ("expiry", expiry)] {
        let error = refused(
            label,
            verify_source_query(
                &served,
                &source,
                &format!("r085-verify:{label}"),
                source_query_check(&changed),
            )
            .await,
        );
        assert!(
            error.contains("SOURCE_QUERY_UNAUTHORIZED"),
            "{label}: {error}"
        );
        assert!(
            !error.contains("SELECT") && !error.contains("Acme"),
            "{error}"
        );
    }

    // A lease that was never issued refuses SOURCE_QUERY_UNAUTHORIZED.
    let mut missing = approved.clone();
    missing.approval_id = "source-query-approval:missing".into();
    missing.query_digest = missing.compute_query_digest().unwrap();
    let error = refused(
        "missing lease",
        verify_source_query(
            &served,
            &source,
            "r085-verify:missing",
            source_query_check(&missing),
        )
        .await,
    );
    assert!(error.contains("SOURCE_QUERY_UNAUTHORIZED"), "{error}");

    // Another principal of the tenant refuses SOURCE_QUERY_UNAUTHORIZED.
    let other = served
        .call_as(
            medulla_handler_admin_test_harness::connector_pack_served::OTHER_PRINCIPAL,
            &["*"],
            "r085-verify:other",
            medulla_protocol_types::protocol::Method::VerifySourceQueryApproval {
                request: Box::new(source_query_check(&approved)),
                source_approval: Box::new(source.receipt.clone()),
            },
        )
        .await;
    let error = refused("other principal", other);
    assert!(error.contains("SOURCE_QUERY_UNAUTHORIZED"), "{error}");

    // A changed observed source revision refuses SOURCE_QUERY_STALE_SOURCE.
    let mut stale = source_query_check(&approved);
    stale.observed_source_revision = "99".into();
    let error = refused(
        "stale",
        verify_source_query(&served, &source, "r085-verify:stale", stale).await,
    );
    assert!(error.contains("SOURCE_QUERY_STALE_SOURCE"), "{error}");

    // A revoked lease refuses SOURCE_QUERY_APPROVAL_REVOKED.
    revoke_source_query(
        &served,
        &approved.approval_id,
        first.lease_revision,
        "r085-verify:revoke",
    )
    .await;
    let error = refused(
        "revoked",
        verify_source_query(
            &served,
            &source,
            "r085-verify:revoked",
            source_query_check(&approved),
        )
        .await,
    );
    assert!(error.contains("SOURCE_QUERY_APPROVAL_REVOKED"), "{error}");

    // An expired lease refuses SOURCE_QUERY_APPROVAL_EXPIRED.
    let short = issue_source_query(&served, &source, "r085-verify:issue-short", 1_000).await;
    // The verification judges the lease on the clock it is handed: a manual clock one tick
    // before the lease's expiry still verifies, one tick at it refuses. No wall-clock wait.
    let clock = medulla_types::clock::ManualClock::new(short.expires_at_ms - 1);
    let persistence = served.state.read().await.persistence.clone();
    let core = Arc::new(medulla_graph_core::graph::GraphCore::new());
    // The verifier's authority equals the issuer's only for the same principal: the served
    // requests carry the admin as their principal and the approval's scopes, so this context does too.
    let verified =
        medulla_server_request_identity::authority_context::VerifiedRequestContext::verified_for_test_as_principal(
            ADMIN,
            TENANT,
            &[APPROVE_SCOPE, READ_SCOPE],
        );
    let target = medulla_handler_sparql::foreign_source_handlers::ContractWriteTarget {
        core: &core,
        persistence: persistence.as_ref(),
        graph: "__commons__",
        principal: Some(ADMIN),
        tenant_scope: TENANT,
        verified_context: &verified,
        clock: &clock,
    };
    // The verification is the verified owner's read: it needs the tenant carrier.
    let carrier =
        medulla_server_request_context::carrier::CarrierAuthority::from_verified(&verified)
            .expect("the verified context carries a tenant carrier");
    let verify_at_clock = || async {
        let call = medulla_server_auth::access::OwnerScopedCall {
            state: &served.state,
            req_id: 1,
            carrier: Some(&carrier),
        };
        let method = medulla_protocol_types::protocol::Method::VerifySourceQueryApproval {
            request: Box::new(source_query_check(&short)),
            source_approval: Box::new(source.receipt.clone()),
        };
        match medulla_handler_sparql::foreign_source_handlers::try_handle(call, method, &target)
            .await
        {
            Ok(response) => response,
            Err(other) => panic!("the verification was not handled: {other:?}"),
        }
    };
    let live = verify_at_clock().await;
    assert!(
        live.error.is_none(),
        "the lease is live one tick before its expiry: {:?}",
        live.error
    );
    clock.advance_ms(1);
    let error = refused("expired", verify_at_clock().await);
    assert!(error.contains("SOURCE_QUERY_APPROVAL_EXPIRED"), "{error}");
}

// proves R085.5: Wiring
// spec: MEDULLA-FEDERATED-QUERY-R085.5
#[cfg(feature = "federation-sql")]
#[tokio::test]
async fn real_dispatch_issues_and_verifies_approval() {
    use medulla_result_types::source_query::SourceQueryApprovalValidity;
    let connector = "r085-dispatch";
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let source = approved_source(&served, connector).await;
    // Real authenticated dispatch issues one lease and verifies it.
    let approved = issue_source_query(&served, &source, "r085-dispatch:issue", 60_000).await;
    let validity: SourceQueryApprovalValidity = ok(
        "verify",
        verify_source_query(
            &served,
            &source,
            "r085-dispatch:verify",
            source_query_check(&approved),
        )
        .await,
    );
    assert_eq!(validity.approval_id, approved.approval_id);
    assert_eq!(validity.lease_revision, 1, "an issued lease is revision 1");
    // No client-side approval authority is accepted: a caller without the issuer scope is
    // refused, and the foreign-source handler has no arm for the issuer.
    let denied = served
        .call_as(
            ADMIN,
            &["kg:read"],
            "r085-dispatch:no-scope",
            medulla_protocol_types::protocol::Method::ApproveSourceQuery {
                request: Box::new(
                    medulla_work_types_orchestration::source_query_approval::ApproveSourceQueryRequest {
                        tenant: TENANT.into(),
                        query: source_query(&source, 60_000),
                        admission: None,
                    },
                ),
                source_approval: Box::new(source.receipt.clone()),
            },
        )
        .await;
    assert!(denied.error.is_some(), "the issuer scope is required");
    // `ApproveSourceQuery` sent to the foreign-source handler directly is not handled
    // there: `try_handle` hands the method back untouched.
    let core = Arc::new(medulla_graph_core::graph::GraphCore::new());
    let verified =
        medulla_server_request_identity::authority_context::VerifiedRequestContext::verified_for_test_with_scopes(
            ADMIN,
            TENANT,
            &["*"],
        );
    let target = medulla_handler_sparql::foreign_source_handlers::ContractWriteTarget {
        core: &core,
        persistence: None,
        graph: "__commons__",
        principal: Some(ADMIN),
        tenant_scope: TENANT,
        verified_context: &verified,
        clock: &medulla_types::clock::SystemClock,
    };
    let call = medulla_server_auth::access::OwnerScopedCall {
        state: &served.state,
        req_id: 1,
        carrier: None,
    };
    let method = medulla_protocol_types::protocol::Method::ApproveSourceQuery {
        request: Box::new(
            medulla_work_types_orchestration::source_query_approval::ApproveSourceQueryRequest {
                tenant: TENANT.into(),
                query: source_query(&source, 60_000),
                admission: None,
            },
        ),
        source_approval: Box::new(source.receipt.clone()),
    };
    match medulla_handler_sparql::foreign_source_handlers::try_handle(call, method, &target).await {
        Err(medulla_protocol_types::protocol::Method::ApproveSourceQuery { .. }) => {}
        Err(other) => panic!("the method came back changed: {other:?}"),
        Ok(response) => panic!(
            "the foreign-source handler answered ApproveSourceQuery: {:?}",
            response.error
        ),
    }
}

// proves R085.8: Evidence and hot-path proof
// spec: MEDULLA-FEDERATED-QUERY-R085.8
#[cfg(feature = "federation-sql")]
#[tokio::test]
async fn approval_to_verification_journey() {
    use medulla_result_types::source_query::SourceQueryApprovalValidity;
    let connector = "r085-journey";
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let source = approved_source(&served, connector).await;
    let approved = issue_source_query(&served, &source, "r085-journey:issue", 60_000).await;
    // The approval holds digests that bind the request.
    assert_eq!(approved.query_id, approved.operation_digest);
    assert_eq!(
        approved.query_digest,
        approved.compute_query_digest().unwrap()
    );
    let validity: SourceQueryApprovalValidity = ok(
        "verify",
        verify_source_query(
            &served,
            &source,
            "r085-journey:verify",
            source_query_check(&approved),
        )
        .await,
    );
    assert_eq!(validity.query_digest, approved.query_digest);

    // Another tenant presenting this tenant's approval is refused.
    // The call reaches dispatch as the foreign tenant's verified context and misses the
    // lease, which is keyed by the verified tenant.
    let foreign = served
        .call_verified_as_tenant(
            "tenant-other",
            &["*"],
            medulla_protocol_types::protocol::Method::VerifySourceQueryApproval {
                request: Box::new(source_query_check(&approved)),
                source_approval: Box::new(source.receipt.clone()),
            },
        )
        .await;
    let error = refused("cross-tenant verification", foreign);
    assert!(error.contains("SOURCE_QUERY_UNAUTHORIZED"), "{error}");

    // After revocation verify refuses SOURCE_QUERY_APPROVAL_REVOKED, naming no SQL.
    revoke_source_query(
        &served,
        &approved.approval_id,
        validity.lease_revision,
        "r085-journey:revoke",
    )
    .await;
    let error = refused(
        "revoked",
        verify_source_query(
            &served,
            &source,
            "r085-journey:revoked",
            source_query_check(&approved),
        )
        .await,
    );
    assert!(error.contains("SOURCE_QUERY_APPROVAL_REVOKED"), "{error}");
    assert!(
        !error.contains("SELECT") && !error.contains("Acme"),
        "{error}"
    );
}

// spec: MEDULLA-FEDERATED-QUERY-R722.11
#[tokio::test]
async fn uql_joins_two_approved_sources_in_one_query() {
    use medulla_method_contract::contract::BoundedVec;
    let connector = "r722-uql-two-sources";
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    bind(&served, connector, ADMIN).await;
    let contract = format!(
        r#"@prefix ac: <https://knuckles-team.github.io/ontology/access#> .
<data://{connector}/first#access> a ac:AccessContract ; ac:classIri "urn:Item" ; ac:sourceId "{connector}/first" ; ac:entity "first" ; ac:keyField "id" ; ac:accessKind "mcp_tool" ; ac:operation "list_first" ; ac:pagination "none" .
<data://{connector}/second#access> a ac:AccessContract ; ac:classIri "urn:Item" ; ac:sourceId "{connector}/second" ; ac:entity "second" ; ac:keyField "id" ; ac:accessKind "mcp_tool" ; ac:operation "list_second" ; ac:pagination "none" ."#
    );
    let pack = build_pack(
        connector,
        &[
            tool(connector, "list_first", "First source."),
            tool(connector, "list_second", "Second source."),
            source_contract(connector, contract),
        ],
    );
    let imported_pack = imported(&served, &pack, None).await;
    let connector_id = medulla_method_contract::contract::ResourceId::new(connector).unwrap();
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let member = store
        .connector_pack_members(TENANT, &connector_id)
        .unwrap()
        .into_iter()
        .find(|member| member.uri == format!("contract://{connector}"))
        .unwrap();
    let registrations = member.source_registrations.clone();
    let contract_digest = member.body_sha256;
    drop(store);
    assert_eq!(registrations.len(), 2);
    let names: Vec<String> = registrations
        .iter()
        .map(|item| item.source_id.clone())
        .collect();
    let joined_id = link_shared_record(&served, &names, "shared-1").await;
    // One UQL statement names both sources; the join leg follows the first.
    let text = format!(
        "FOREIGN SCAN '{}' |> FOREIGN SCAN '{}' JOIN",
        names[0], names[1]
    );
    let mut approvals = Vec::new();
    for registration in &registrations {
        let approved: medulla_catalog_types::connector_pack::ConnectorPackSourceApprovalResult = ok(
            "approve source",
            approve_source(
                &served,
                connector,
                &registration.contract_iri,
                &registration.resource_uri,
                head_of(&imported_pack),
                contract_digest,
            )
            .await,
        );
        let _: String = ok(
            "register source",
            served
                .call(
                    &format!("r722-uql-two:register:{}", registration.source_id),
                    medulla_protocol_types::protocol::Method::RegisterForeignSource {
                        name: registration.source_id.clone(),
                        quota: None,
                        source: medulla_query_types::wire::ForeignSourceSpec::Mcp {
                            server: connector.to_string(),
                            tool: registration.operation.clone(),
                            capabilities: Default::default(),
                        },
                        acceleration: None,
                    },
                )
                .await,
        );
        approvals.push(approved);
    }
    // The server owns both pins: a prepared statement reports the plan digest of the plan
    // it bound (scope included) and the query digest of this text and parameter map.
    let prepared = served
        .call_on(
            LINK_GRAPH,
            "r722-uql-two:prepare",
            medulla_protocol_types::protocol::Method::Uql {
                text: text.clone(),
                params: BTreeMap::new(),
                prepare: true,
                foreign_executions: BoundedVec::new(Vec::new()).unwrap(),
                budget: None,
            },
        )
        .await;
    let (plan_digest, query_digest) =
        match ok::<medulla_query_types::wire::UqlResult>("uql prepare", prepared) {
            medulla_query_types::wire::UqlResult::Explain {
                plan_digest: Some(plan_digest),
                query_digest: Some(query_digest),
                ..
            } => (plan_digest, query_digest),
            other => panic!("expected the prepared pins, got {other:?}"),
        };
    let mut executions = Vec::new();
    for (registration, approved) in registrations.iter().zip(approvals) {
        let opened: ForeignReadOpenResult = ok(
            "open",
            served
                .call(
                    &format!("r722-uql-two:open:{}", registration.source_id),
                    medulla_protocol_types::protocol::Method::ForeignReadOpen {
                        request: Box::new(ForeignReadOpenRequest {
                            schema_version: FOREIGN_READ_SCHEMA_VERSION,
                            source_name: registration.source_id.clone(),
                            approval: approved,
                            plan_digest,
                            query_digest,
                            limits: ForeignReadLimits {
                                max_rows: 10,
                                max_bytes: 1024,
                                chunk_rows: 2,
                                chunk_bytes: 512,
                                deadline_ms: 10_000,
                            },
                            submission: None,
                        }),
                    },
                )
                .await,
        );
        let _: ForeignReadChunkResult = ok(
            "chunk",
            served
                .call(
                    &format!("r722-uql-two:chunk:{}", registration.source_id),
                    medulla_protocol_types::protocol::Method::ForeignReadChunk {
                        request: ForeignReadChunkRequest {
                            execution: opened.execution,
                            sequence: 0,
                            source_identity: opened.source_identity,
                            rows: vec![ForeignReadRow {
                                id: "shared-1".into(),
                                score: Some(0.5),
                                columns: BTreeMap::new(),
                                provenance: Vec::new(),
                            }],
                        },
                    },
                )
                .await,
        );
        let _: ForeignReadCompleteResult = ok(
            "complete",
            served
                .call(
                    &format!("r722-uql-two:complete:{}", registration.source_id),
                    medulla_protocol_types::protocol::Method::ForeignReadComplete {
                        request: ForeignReadCompleteRequest {
                            execution: opened.execution,
                            sequence: 1,
                        },
                    },
                )
                .await,
        );
        executions.push(opened.execution);
    }
    let uql = |executions: Vec<_>| medulla_protocol_types::protocol::Method::Uql {
        text: text.clone(),
        params: BTreeMap::new(),
        prepare: false,
        foreign_executions: BoundedVec::new(executions).unwrap(),
        budget: None,
    };

    // Tenant B presenting tenant A's execution ids is refused.
    // The call reaches dispatch as the other tenant's verified context; the execution
    // record is owned by tenant A's scope, so the lookup refuses on the owner.
    let other_tenant = served
        .call_verified_as_tenant("tenant-other", &["*"], uql(executions.clone()))
        .await;
    // The response splits the typed code from its detail.
    let other_detail = other_tenant.error_detail.clone().unwrap_or_default();
    let other_error = refused("another tenant's foreign executions", other_tenant);
    assert_eq!(other_error, "ACCESS_DENIED");
    assert!(
        other_detail.contains("foreign read belongs to another owner"),
        "{other_detail}"
    );

    // Two sources from two opened executions join in one served `Method::Uql`.
    let result = served
        .call_on(LINK_GRAPH, "r722-uql-two:query", uql(executions))
        .await;
    let rows = match ok::<medulla_query_types::wire::UqlResult>("uql join", result) {
        medulla_query_types::wire::UqlResult::Rows { rows, .. } => rows,
        other => panic!("expected joined rows, got {other:?}"),
    };
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, joined_id);
}
