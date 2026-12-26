//! G14 (EH-119, EH-355 ruling (c)): ontology entering a graph through a pack
//! passes the bounded full-ABox check at import. An ABox contradiction -- one
//! individual asserted into two disjoint classes -- is refused by name, which
//! a TBox-only classification could not see.

use medulla_catalog_types::connector_pack::{
    PackAnnotations, PackEntryKind, PackImportResult, PackViolationCode,
};
#[cfg(feature = "redb")]
use medulla_persistence_records::agent_library::AgentLibraryStateExt;

use medulla_handler_admin_test_harness::connector_pack_served::{
    bind, build_pack, import, ok, tool, Content, Served, ADMIN,
};
use medulla_persistence_catalog_ledgers::connector_pack::projection::ConnectorPackProjectionExt;
use medulla_persistence_catalog_ledgers::connector_pack::ConnectorPackCatalogExt;

const OWL: &str = "http://www.w3.org/2002/07/owl#";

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

fn disjoint_classes(individual_in_both: bool) -> String {
    // Both classes join the parent catalog (MEDULLA-TYPED-PACKS-R105.1), so
    // only the ABox decides the outcome.
    const SUB: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
    const ROOT: &str = "https://knuckles-team.github.io/ontology/core#DomainEntity";
    let mut body = format!(
        "<https://example.org/A> a <{OWL}Class> ; <{SUB}> <{ROOT}> .\n\
         <https://example.org/B> a <{OWL}Class> ; <{SUB}> <{ROOT}> .\n\
         <https://example.org/A> <{OWL}disjointWith> <https://example.org/B> .\n\
         <https://example.org/x> a <https://example.org/A> .\n"
    );
    if individual_in_both {
        body.push_str("<https://example.org/x> a <https://example.org/B> .\n");
    }
    body
}

async fn import_ontology(connector: &str, body: String) -> PackImportResult {
    let served = Served::new();
    bind(&served, connector, ADMIN).await;
    let pack = build_pack(
        connector,
        &[tool(connector, "a", "Tool a."), ontology(connector, body)],
    );
    ok("Import", import(&served, &pack, None).await)
}

#[tokio::test]
async fn an_abox_contradiction_is_refused_as_inconsistent() {
    match import_ontology("g14-inconsistent", disjoint_classes(true)).await {
        PackImportResult::Rejected { violations, .. } => assert_eq!(
            violations.iter().map(|v| v.code).collect::<Vec<_>>(),
            [PackViolationCode::OntologyInconsistent]
        ),
        other => panic!("an inconsistent ABox must be rejected: {other:?}"),
    }
}

#[tokio::test]
async fn a_consistent_ontology_is_imported() {
    match import_ontology("g14-consistent", disjoint_classes(false)).await {
        PackImportResult::Imported { .. } => {}
        other => panic!("a consistent ontology must import: {other:?}"),
    }
}

/// The import judges the triples of a document, so an approval is refused however it is written
/// and nothing of the pack is stored; an explicit `false` is no approval.
// spec: MEDULLA-SRC-AUTH-R003.2
#[tokio::test]
async fn a_pack_that_states_an_approval_in_another_spelling_is_refused() {
    const VG: &str = "https://knuckles-team.github.io/ontology/virtual-graph#";
    let forms = [
        ("true", true),
        ("# a comment\n true", true),
        (
            "\"t\\u0072ue\"^^<http://www.w3.org/2001/XMLSchema#boolean>",
            true,
        ),
        ("\"1\"^^<http://www.w3.org/2001/XMLSchema#boolean>", true),
        ("false", false),
    ];
    for (n, (value, claims)) in forms.into_iter().enumerate() {
        let connector = format!("approval-{n}");
        let body = format!(
            "{}@prefix q: <{VG}> .\n<https://example.org/m> a q:VirtualMapping ; q:approved {value} .\n",
            disjoint_classes(false)
        );
        let result = import_ontology(&connector, body).await;
        let refused = matches!(result, PackImportResult::Rejected { .. });
        assert_eq!(refused, claims, "{value}: {result:?}");
        if claims {
            assert!(
                format!("{result:?}").contains("APPROVAL_CLAIM_REFUSED"),
                "{result:?}"
            );
        }
    }
}

/// `length` chained subclass axioms: about `length²/2` derivation steps, far
/// more than a test waits for, well inside the G14 budget.
fn subclass_chain(length: usize) -> String {
    const SUB: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
    (0..length)
        .map(|i| {
            format!(
                "<https://example.org/C{i}> <{SUB}> <https://example.org/C{}> .\n",
                i + 1
            )
        })
        .collect()
}

/// EH-536: an import whose client gave up (its request scope is cancelled) while
/// the G14 reasoning runs stops at the next derivation step and frees the
/// tenant's pack lock -- the next pack write is answered, not queued behind the
/// abandoned import.
// spec: MEDULLA-TYPED-PACKS-R084
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_import_does_not_block_the_next_bind() {
    use medulla_server_api::request_scope::scope;
    use medulla_server_api::request_scope::RequestCancel;
    use medulla_server_api::request_scope::CANCELLED;
    use std::time::Duration;

    let connector = "eh536-abandoned";
    let served = Served::new();
    bind(&served, connector, ADMIN).await;
    let pack = build_pack(
        connector,
        &[
            tool(connector, "a", "Tool a."),
            ontology(connector, subclass_chain(3_000)),
        ],
    );
    let cancel = RequestCancel::new();
    let abandon = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        cancel.cancel();
    };
    let (abandoned, ()) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(scope(cancel.clone(), import(&served, &pack, None)), abandon)
    })
    .await
    .expect("a cancelled import must stop instead of finishing its reasoning");
    assert_eq!(abandoned.error.as_deref(), Some("CANCELLED"));
    assert_eq!(
        abandoned.error_detail.as_deref(),
        CANCELLED.strip_prefix("CANCELLED: ")
    );
    tokio::time::timeout(Duration::from_secs(20), bind(&served, "eh536-next", ADMIN))
        .await
        .expect("the next bind must not queue behind the abandoned import");
}

/// MEDULLA-TYPED-PACKS-R105.1: a connector class that subclasses a parent-catalog
/// class joins the parent graph; a class with no such path refuses the import
/// with `ONTOLOGY_ORPHAN`, naming the class.
fn parent_linked(orphan: bool) -> String {
    const SUB: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
    let mut body = format!(
        "<https://example.org/conn#Contract> a <{OWL}Class> ;\n\
         <{SUB}> <https://knuckles-team.github.io/ontology/core#Agreement> .\n\
         <https://example.org/conn#Lease> a <{OWL}Class> ;\n\
         <{SUB}> <https://example.org/conn#Contract> .\n"
    );
    if orphan {
        body.push_str(&format!(
            "<https://example.org/conn#Widget> a <{OWL}Class> .\n"
        ));
    }
    body
}

// spec: MEDULLA-TYPED-PACKS-R105.1
#[tokio::test]
async fn a_class_linked_to_a_parent_class_imports() {
    let result = import_ontology("r105-linked", parent_linked(false)).await;
    assert!(
        matches!(result, PackImportResult::Imported { .. }),
        "{result:?}"
    );
}

// spec: MEDULLA-TYPED-PACKS-R105.1
#[tokio::test]
async fn an_orphan_class_refuses_the_import_by_name() {
    let result = import_ontology("r105-orphan", parent_linked(true)).await;
    let PackImportResult::Rejected { violations, .. } = result else {
        panic!("an orphan class must refuse the import: {result:?}");
    };
    let violations = violations.as_slice();
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert_eq!(violations[0].code, PackViolationCode::OntologyOrphan);
    assert!(
        violations[0]
            .detail
            .contains("https://example.org/conn#Widget"),
        "{violations:?}"
    );
    assert!(
        !violations[0].detail.contains("conn#Lease"),
        "{violations:?}"
    );
}

/// Source declarations share the admitted member write, its tenant and body digest.
// spec: MEDULLA-FEDERATED-QUERY-R722.1
#[tokio::test]
async fn source_claims_persist_held_and_old_or_other_tenant_members_stay_unbound() {
    use medulla_catalog_types::connector_pack::PackSourceApproval;
    use medulla_handler_admin_test_harness::connector_pack_served::{head_of, imported, TENANT};
    use medulla_method_contract::contract::ResourceId;
    let connector = "held-source";
    let served = Served::new();
    bind(&served, connector, ADMIN).await;
    let body = r#"@prefix ac: <https://knuckles-team.github.io/ontology/access#> .
<urn:supplier-contract> a ac:AccessContract ; ac:classIri <urn:Supplier> ;
 ac:sourceId "suppliers" ; ac:accessKind "mcp_tool" ; ac:operation "list_suppliers" ;
 ac:entity "Supplier" ; ac:keyField "id" ."#;
    let pack = build_pack(connector, &[ontology(connector, body.into())]);
    let receipt = imported(&served, &pack, None).await;
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let key = ResourceId::new(connector).unwrap();
    let rows = store.connector_pack_members(TENANT, &key).unwrap();
    let member = rows
        .iter()
        .find(|row| !row.source_registrations.is_empty())
        .unwrap();
    assert_eq!(member.source_registrations.len(), 1);
    assert_eq!(
        member.source_registrations[0].approval,
        PackSourceApproval::Held
    );
    assert_eq!(member.source_registrations[0].connector, key);
    assert_eq!(member.source_registrations[0].resource_uri, member.uri);
    assert!(store
        .connector_pack_members("other-tenant", &key)
        .unwrap()
        .is_empty());
    let encoded = serde_json::to_value(member).unwrap();
    let mut legacy = encoded.clone();
    legacy
        .as_object_mut()
        .unwrap()
        .remove("source_registrations");
    let legacy: medulla_connector_pack_records::connector_pack_rows::ConnectorPackMemberRow =
        serde_json::from_value(legacy).unwrap();
    assert!(legacy.source_registrations.is_empty());
    let unchanged = ok(
        "unchanged",
        import(&served, &pack, Some(head_of(&receipt))).await,
    );
    assert!(matches!(unchanged, PackImportResult::Unchanged { .. }));
    assert_eq!(store.connector_pack_members(TENANT, &key).unwrap(), rows);
    let medulla_handler_admin_test_harness::connector_pack_served::Served { dir, state } = served;
    drop(store);
    drop(state);
    let reopened = medulla_persistence_records::agent_library::AgentLibraryStore::open(
        dir.path().to_str().unwrap(),
    )
    .unwrap();
    assert_eq!(reopened.connector_pack_members(TENANT, &key).unwrap(), rows);
    let plan = reopened
        .prepare_connector_pack_projection(TENANT, &key)
        .unwrap();
    assert_eq!(plan.source_registrations.len(), 1);
    assert_eq!(
        plan.source_registrations[0].approval,
        PackSourceApproval::Held
    );
}
