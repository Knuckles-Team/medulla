//! `ConnectorPack.attest_self_served_catalog` through the real signed dispatch:
//! a producer serving its own catalog obtains EG's binding on a fresh store,
//! imports under it, and is refused on every path the mounted attester is.

use medulla_catalog_types::{
    connector_pack::ConnectorPackIndex, connector_pack::ConnectorPackOp,
    connector_pack::McpCatalogAuthorityStatusRequest,
    connector_pack::McpCatalogReconciliationReceipt,
    connector_pack::McpCatalogReconciliationReceiptRequest,
    connector_pack::McpCatalogSnapshotBinding, connector_pack::McpSelfServedCatalogAttestRequest,
    connector_pack::PackImportResult, connector_pack::PackViolationCode,
};
use medulla_method_contract::contract::{Digest256, ResourceId};
use medulla_protocol_contracts::result_contract::cluster::RegisteredServerListPage;
use medulla_protocol_contracts::result_contract::cluster::RegisteredServerListRequest;
use medulla_protocol_contracts::result_contract::cluster::ServerDesiredState;

use medulla_protocol_contracts::support_04::Response;
use medulla_protocol_types::protocol::Method;

use medulla_handler_admin_test_harness::connector_pack_served::{
    bind, build_pack, context, head_of, import, imported, ok, refused, tool, Served, ADMIN, TENANT,
};

const CONNECTOR: &str = "self-served";
/// Exactly the two grants the self-served attestation needs.
const ATTESTER: &[&str] = &["connector:catalog-attest", "admin:connector-pack"];

/// What the producer observed and asks EG to bind.
#[derive(Clone)]
struct Observation {
    registry_revision: u64,
    registry_digest: Digest256,
    registration_config_digest: Digest256,
    server_entry_digest: Digest256,
    four_family_digest: Digest256,
    expected_catalog_generation: Option<u64>,
    tenant_id: String,
}

async fn register(served: &Served, key: &str, desired: ServerDesiredState) {
    let _: serde_json::Value = ok(
        "RegisterServer",
        served
            .call(
                key,
                Method::RegisterServer {
                    name: CONNECTOR.to_string(),
                    url: "mcp-ref://self-served".to_string(),
                    resources_json: String::new(),
                    ttl_secs: 3_600,
                    transport: Default::default(),
                    desired,
                },
            )
            .await,
    );
}

/// Read the live registration, as the producer does before each attestation.
async fn observe(served: &Served, key: &str, pack: &(ConnectorPackIndex, Vec<u8>)) -> Observation {
    let page: RegisteredServerListPage = ok(
        "ListRegisteredServers",
        served
            .call(
                key,
                Method::ListRegisteredServers {
                    request: RegisteredServerListRequest {
                        limit: None,
                        cursor: None,
                    },
                },
            )
            .await,
    );
    let view = page
        .entries
        .iter()
        .find(|entry| entry.name == CONNECTOR)
        .expect("the producer's registration is live");
    Observation {
        registry_revision: page.registry_revision,
        registry_digest: page.registry_digest,
        registration_config_digest:
            medulla_handler_admin_content::admin::catalog_authority::registration_config_digest(
                view,
            ),
        server_entry_digest: pack.0.server.body.sha256,
        four_family_digest: Digest256::from_bytes([3; 32]),
        expected_catalog_generation: None,
        tenant_id: TENANT.to_string(),
    }
}

async fn attest_as(served: &Served, scopes: &[&str], key: &str, seen: &Observation) -> Response {
    let mut request_context = context(key);
    request_context.tenant_id = seen.tenant_id.clone();
    let op = ConnectorPackOp::AttestSelfServedCatalog {
        request: Box::new(McpSelfServedCatalogAttestRequest {
            context: request_context,
            connector: ResourceId::new(CONNECTOR).unwrap(),
            server_name: CONNECTOR.to_string(),
            server_entry_digest: seen.server_entry_digest,
            registry_revision: seen.registry_revision,
            registry_digest: seen.registry_digest,
            registration_config_digest: seen.registration_config_digest,
            four_family_digest: seen.four_family_digest,
            expected_catalog_generation: seen.expected_catalog_generation,
        }),
    };
    served
        .call_as(
            ADMIN,
            scopes,
            key,
            Method::ConnectorPack { op: Box::new(op) },
        )
        .await
}

async fn attest(served: &Served, key: &str, seen: &Observation) -> McpCatalogSnapshotBinding {
    ok(
        "AttestSelfServedCatalog",
        attest_as(served, ATTESTER, key, seen).await,
    )
}

/// The same pack, re-digested under `binding`.
fn under(
    pack: &(ConnectorPackIndex, Vec<u8>),
    binding: &McpCatalogSnapshotBinding,
) -> (ConnectorPackIndex, Vec<u8>) {
    let (mut index, archive) = pack.clone();
    index.catalog = binding.clone();
    index.pack_digest = medulla_catalog_types::connector_pack::digest::pack_digest(&index).unwrap();
    (index, archive)
}

fn rejected_as_malformed(response: Response) {
    match ok("Import", response) {
        PackImportResult::Rejected { violations, .. } => assert_eq!(
            violations
                .iter()
                .map(|violation| violation.code)
                .collect::<Vec<_>>(),
            [PackViolationCode::MalformedIndex]
        ),
        other => panic!("expected a rejection, got {other:?}"),
    }
}

async fn binding_status(served: &Served, key: &str) -> Option<McpCatalogSnapshotBinding> {
    ok(
        "CatalogBindingStatus",
        served
            .pack(
                key,
                ConnectorPackOp::CatalogBindingStatus {
                    request: McpCatalogAuthorityStatusRequest {
                        tenant_id: TENANT.to_string(),
                        server_name: CONNECTOR.to_string(),
                    },
                },
            )
            .await,
    )
}

/// A producer whose catalog is ready but whose server component exists only in
/// the pack it is about to import: one registration, one importer binding.
async fn ready(served: &Served) -> (ConnectorPackIndex, Vec<u8>) {
    register(served, "register:self-served", ServerDesiredState::Enabled).await;
    bind(served, CONNECTOR, ADMIN).await;
    build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Tool a.")])
}

#[tokio::test]
async fn a_fresh_store_issues_the_first_binding_and_reruns_are_unchanged() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let pack = ready(&served).await;
    let seen = observe(&served, "observe:1", &pack).await;
    let binding = attest(&served, "attest:1", &seen).await;
    assert_eq!(
        (
            binding.configuration_revision,
            binding.catalog_generation,
            binding.child_connection_generation
        ),
        (1, 1, 1)
    );
    let pack = under(&pack, &binding);
    let receipt = imported(&served, &pack, None).await;
    assert_eq!(receipt.catalog, binding);

    // The import published the pinned server entry; re-attesting the same
    // catalog keeps the binding, so the same pack is Unchanged.
    let mut again = observe(&served, "observe:2", &pack).await;
    again.expected_catalog_generation = Some(1);
    assert_eq!(attest(&served, "attest:2", &again).await, binding);
    match ok(
        "re-import",
        import(&served, &pack, Some(head_of(&receipt))).await,
    ) {
        PackImportResult::Unchanged { .. } => {}
        other => panic!("an unchanged pack must answer Unchanged, got {other:?}"),
    }
    assert_eq!(
        binding_status(&served, "binding-status").await,
        Some(binding.clone())
    );

    // A stale expectation is refused (wire errors are sanitized, so the
    // proof is that the binding did not move); a changed catalog advances.
    refused(
        "stale",
        attest_as(&served, ATTESTER, "attest:3", &seen).await,
    );
    assert_eq!(
        binding_status(&served, "binding-status:stale").await,
        Some(binding.clone())
    );
    again.four_family_digest = Digest256::from_bytes([5; 32]);
    let advanced = attest(&served, "attest:4", &again).await;
    assert_eq!(advanced.configuration_revision, 1);
    assert_eq!(advanced.catalog_generation, 2);
}

/// An attestation goes on while the import of another connector holds its locks, and waits for
/// one of the same connector or of a pack that names the same server.
// spec: MEDULLA-TYPED-PACKS-R041.8
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_attestation_waits_only_for_imports_of_its_connector_and_server() {
    use medulla_handler_admin::admin::connector_pack::test_access::import_lock;
    use std::time::Duration;

    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let pack = ready(&served).await;
    let mut seen = observe(&served, "observe:beside", &pack).await;
    let mut round = 0;
    loop {
        round += 1;
        assert!(round <= 5, "the import of another connector holds it up");
        let held = import_lock(TENANT, ["another", "another"]).await.unwrap();
        let key = format!("attest:beside:{round}");
        let now = seen.clone();
        let mut answer = std::pin::pin!(attest(&served, &key, &now));
        let beside = tokio::time::timeout(Duration::from_secs(10), &mut answer).await;
        // Another test of this process may wait for the tenant alone, and goes first.
        let met = beside.is_ok();
        drop(held);
        let binding = match beside {
            Ok(binding) => binding,
            Err(_) => answer.await,
        };
        seen.expected_catalog_generation = Some(binding.catalog_generation);
        if met {
            break;
        }
    }
    for names in [[CONNECTOR, "another"], ["another", CONNECTOR]] {
        let held = import_lock(TENANT, names).await.unwrap();
        let key = format!("attest:behind:{}", names[0]);
        let mut answer = std::pin::pin!(attest(&served, &key, &seen));
        let behind = tokio::time::timeout(Duration::from_millis(300), &mut answer).await;
        assert!(behind.is_err(), "it waits for {names:?}");
        drop(held);
        answer.await;
    }
}

/// Pinning the catalog of a mounted server waits for the imports of its connector too, and one
/// who may not pin it is refused without waiting.
// spec: MEDULLA-TYPED-PACKS-R041.8
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mounted_server_is_pinned_behind_the_import_of_its_connector() {
    use medulla_catalog_types::connector_pack::{
        pack_component_id, McpCatalogReconcileRequest, PackEntryKind,
    };
    use medulla_handler_admin::admin::connector_pack::test_access::import_lock;
    use std::time::Duration;

    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let pack = ready(&served).await;
    let seen = observe(&served, "observe:mounted", &pack).await;
    let reconcile = |scopes: &'static [&'static str], key: &'static str| {
        let request = McpCatalogReconcileRequest {
            context: context(key),
            server_name: "mounted".to_string(),
            component_id: pack_component_id(CONNECTOR, PackEntryKind::McpServer, CONNECTOR),
            component_revision: 1,
            component_digest: seen.server_entry_digest,
            registry_revision: seen.registry_revision,
            registry_digest: seen.registry_digest,
            registration_config_digest: seen.registration_config_digest,
            four_family_digest: seen.four_family_digest,
            child_id: "child".to_string(),
            discovery_tenant: TENANT.to_string(),
            local_catalog_epoch: 1,
            child_connection_generation: 1,
            expected_catalog_generation: None,
        };
        let op = ConnectorPackOp::ReconcileCatalog {
            request: Box::new(request),
        };
        let method = Method::ConnectorPack { op: Box::new(op) };
        served.call_as(ADMIN, scopes, key, method)
    };
    let held = import_lock(TENANT, [CONNECTOR, "another"]).await.unwrap();
    let mut answer = std::pin::pin!(reconcile(ATTESTER, "mounted:1"));
    let behind = tokio::time::timeout(Duration::from_millis(300), &mut answer).await;
    assert!(behind.is_err(), "it waits for the import");
    let denied = tokio::time::timeout(Duration::from_secs(10), reconcile(&[], "mounted:2")).await;
    refused("no role", denied.expect("a refusal waits for nothing"));
    drop(held);
    answer.await;
}

/// A server is pinned again while its pack and the pack of another connector are imported. The
/// import of the pack lands under the binding it carries or is refused, never under one that was
/// replaced before it committed; the other import lands.
// spec: MEDULLA-TYPED-PACKS-R041.8
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_pinned_again_during_its_import_leaves_no_pack_under_an_old_binding() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let pack = ready(&served).await;
    let mut seen = observe(&served, "observe:race", &pack).await;
    let mut head = None;
    for round in 0..6u8 {
        let binding = attest(&served, &format!("attest:race:{round}"), &seen).await;
        seen.expected_catalog_generation = Some(binding.catalog_generation);
        seen.four_family_digest = Digest256::from_bytes([10 + round; 32]);
        let other = format!("pack-beside-{round}");
        bind(&served, &other, ADMIN).await;
        let beside = build_pack(&other, &[tool(&other, "a", "Tool a.")]);
        let mine = under(&pack, &binding);
        let key = format!("attest:again:{round}");
        let (answer, again, landed) = tokio::join!(
            import(&served, &mine, head.clone()),
            attest(&served, &key, &seen),
            import(&served, &beside, None),
        );
        assert_eq!(again.catalog_generation, binding.catalog_generation + 1);
        assert!(matches!(
            ok("the other import", landed),
            PackImportResult::Imported { .. }
        ));
        match ok("the import", answer) {
            PackImportResult::Imported { receipt } => {
                assert_eq!(receipt.catalog, binding);
                head = Some(head_of(&receipt));
            }
            PackImportResult::Rejected { violations, .. } => assert_eq!(
                violations.iter().map(|row| row.code).collect::<Vec<_>>(),
                [PackViolationCode::MalformedIndex]
            ),
            other => panic!("the import lands or is refused, got {other:?}"),
        }
        // What is pinned now is what the next import must carry.
        assert_eq!(
            binding_status(&served, &format!("status:race:{round}")).await,
            Some(again.clone())
        );
        rejected_as_malformed(
            import(
                &served,
                &under(&pack, &binding_of(&binding, 9)),
                head.clone(),
            )
            .await,
        );
        seen.expected_catalog_generation = Some(again.catalog_generation);
        seen.four_family_digest = Digest256::from_bytes([40 + round; 32]);
    }
}

/// `binding` with another snapshot, as nobody issued it.
fn binding_of(binding: &McpCatalogSnapshotBinding, byte: u8) -> McpCatalogSnapshotBinding {
    let mut forged = binding.clone();
    forged.snapshot_digest = Digest256::from_bytes([byte; 32]);
    forged
}

#[tokio::test]
async fn an_import_must_carry_the_current_binding_and_the_pinned_server_entry() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let pack = ready(&served).await;
    let mut seen = observe(&served, "observe:pin", &pack).await;
    seen.server_entry_digest = Digest256::from_bytes([7; 32]);
    let binding = attest(&served, "attest:pin", &seen).await;
    // EG's binding, but not the server entry it pinned.
    rejected_as_malformed(import(&served, &under(&pack, &binding), None).await);
    // The pinned entry's pack under a binding EG did not issue.
    let mut forged = binding;
    forged.snapshot_digest = Digest256::from_bytes([9; 32]);
    rejected_as_malformed(import(&served, &under(&pack, &forged), None).await);
}

#[tokio::test]
async fn attestation_is_refused_outside_its_tenant_grants_and_registration() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    register(&served, "register:refusals", ServerDesiredState::Enabled).await;
    let pack = build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Tool a.")]);
    let seen = observe(&served, "observe:refusals", &pack).await;
    // Not the bound importer of the connector.
    refused(
        "unbound",
        attest_as(&served, ATTESTER, "unbound", &seen).await,
    );
    bind(&served, CONNECTOR, ADMIN).await;
    let seen = observe(&served, "observe:bound", &pack).await;
    let mut other_tenant = seen.clone();
    other_tenant.tenant_id = "tenant-other".to_string();
    refused(
        "tenant",
        attest_as(&served, ATTESTER, "tenant", &other_tenant).await,
    );
    for (key, scopes) in [
        ("no-attest-scope", &["admin:connector-pack"][..]),
        ("no-admin-scope", &["connector:catalog-attest"][..]),
    ] {
        refused(key, attest_as(&served, scopes, key, &seen).await);
    }
    let mut stale_registry = seen.clone();
    stale_registry.registry_revision += 1;
    refused(
        "registry",
        attest_as(&served, ATTESTER, "registry", &stale_registry).await,
    );
    let mut moved_config = seen.clone();
    moved_config.registration_config_digest = Digest256::from_bytes([6; 32]);
    refused(
        "config",
        attest_as(&served, ATTESTER, "config", &moved_config).await,
    );
    register(&served, "register:disabled", ServerDesiredState::Disabled).await;
    let disabled = observe(&served, "observe:disabled", &pack).await;
    refused(
        "disabled",
        attest_as(&served, ATTESTER, "disabled", &disabled).await,
    );
    // Nothing was bound by any refusal.
    assert_eq!(
        binding_status(&served, "binding-status:refusals").await,
        None
    );
}

async fn tenant_receipt(
    served: &Served,
    key: &str,
    tenant: &str,
) -> Option<McpCatalogReconciliationReceipt> {
    ok(
        "CatalogReconciliationReceipt",
        served
            .pack(
                key,
                ConnectorPackOp::CatalogReconciliationReceipt {
                    request: McpCatalogReconciliationReceiptRequest {
                        tenant_id: tenant.to_string(),
                    },
                },
            )
            .await,
    )
}

// spec: MEDULLA-TYPED-PACKS-R814.1
#[tokio::test]
async fn the_tenant_receipt_follows_accepted_reconciles_and_never_reveals_another_tenant() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let pack = ready(&served).await;
    assert_eq!(tenant_receipt(&served, "receipt:none", TENANT).await, None);

    let seen = observe(&served, "observe:receipt", &pack).await;
    let binding = attest(&served, "attest:receipt", &seen).await;
    let receipt = tenant_receipt(&served, "receipt:one", TENANT)
        .await
        .expect("an accepted reconcile issues a receipt");
    assert_eq!(receipt.tenant_id, TENANT);
    assert_eq!(receipt.catalog_generation, binding.catalog_generation);
    assert!(
        receipt.issued_at_ms > 0,
        "the engine clock stamps the receipt"
    );
    assert_eq!(
        receipt.acknowledged_families,
        ["tools", "prompts", "resources", "resource_templates"]
    );

    // A changed catalog advances the generation and the digest.
    let mut again = observe(&served, "observe:receipt2", &pack).await;
    again.expected_catalog_generation = Some(binding.catalog_generation);
    again.four_family_digest = Digest256::from_bytes([6; 32]);
    attest(&served, "attest:receipt2", &again).await;
    let next = tenant_receipt(&served, "receipt:two", TENANT)
        .await
        .unwrap();
    assert_eq!(next.catalog_generation, receipt.catalog_generation + 1);
    assert_ne!(next.snapshot_digest, receipt.snapshot_digest);
    assert!(next.issued_at_ms >= receipt.issued_at_ms);

    // A foreign tenant answers exactly like a tenant that never reconciled.
    assert_eq!(
        tenant_receipt(&served, "receipt:foreign", "tenant-other").await,
        None
    );
}
