//! One read tells a host what the engine holds of every connector (MEDULLA-TYPED-PACKS-R106.11).

use medulla_catalog_types::connector_pack::overview::{
    ConnectorPackOverview, ConnectorPackOverviewRequest, HeldPack, PackCatalogProgress,
};
use medulla_catalog_types::connector_pack::{ConnectorPackOp, PackProjectionState};
use medulla_method_contract::contract::{Digest256, ResourceId};
use medulla_protocol_types::protocol::Method;

use super::catalog::{describe, served, statement, tools, unbind, work};
use super::contract::ontology;
use medulla_handler_admin_test_harness::connector_pack_served::{
    bind, build_pack, imported, ok, refused, tool, Served, ADMIN, TENANT,
};

fn ask(tenant: &str, after: Option<&str>, limit: Option<u32>) -> ConnectorPackOp {
    ConnectorPackOp::Overview {
        request: ConnectorPackOverviewRequest {
            tenant_id: tenant.to_string(),
            after: after.map(|name| ResourceId::new(name).unwrap()),
            limit,
        },
    }
}

pub(super) async fn page(
    served: &Served,
    after: Option<&str>,
    limit: Option<u32>,
) -> ConnectorPackOverview {
    let op = ask(TENANT, after, limit);
    ok("Overview", served.pack("overview", op).await)
}

pub(super) async fn all(served: &Served) -> Vec<(String, HeldPack)> {
    let page = page(served, None, None).await;
    assert_eq!(page.next, None);
    let row = |row: medulla_catalog_types::connector_pack::overview::ConnectorPackOverviewRow| {
        (row.connector.as_str().to_string(), row.held.unwrap())
    };
    page.connectors.into_iter().map(row).collect()
}

// spec: MEDULLA-TYPED-PACKS-R106.11
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_read_says_what_the_engine_holds_of_every_connector() {
    let (served, _guard) = served().await;
    assert!(all(&served).await.is_empty());
    let names = ["pack-a", "pack-b", "pack-c"];
    let mut packs = Vec::new();
    for name in names {
        bind(&served, name, ADMIN).await;
        let mut entries = tools(name);
        if name == "pack-a" {
            // The one pack with a graph to project; the others have nothing to project.
            let class = "ex:Order a owl:Class ; rdfs:subClassOf kg:Agreement .";
            entries.push(ontology(name, class));
        }
        let pack = build_pack(name, &entries);
        imported(&served, &pack, None).await;
        packs.push(pack.0);
    }
    for ((name, held), pack) in all(&served).await.into_iter().zip(&packs) {
        assert_eq!(name, pack.connector.as_str());
        assert_eq!(held.pack_digest, pack.pack_digest);
        let waits = if name == "pack-a" {
            PackProjectionState::Pending
        } else {
            PackProjectionState::None
        };
        assert_eq!(held.projection, waits, "{name}");
        assert_eq!(held.catalog, PackCatalogProgress::Undescribed);
        assert!(held.approved && held.evidence_digest.is_none() && held.failed_attempt.is_none());
    }

    describe(&served, "describe:a", vec![statement(&packs[0])]).await;
    let (_, waiting) = all(&served).await.swap_remove(0);
    assert_eq!(waiting.catalog, PackCatalogProgress::Waiting);
    assert_eq!(
        waiting.evidence_digest,
        Some(Digest256::sha256(b"evidence"))
    );
    work(&served).await;
    unbind(&served, names[2]).await;
    let held = all(&served).await;
    assert_eq!(held[0].1.catalog, PackCatalogProgress::Written);
    assert_eq!(held[1].1.catalog, PackCatalogProgress::Undescribed);
    assert!(matches!(
        held[0].1.projection,
        PackProjectionState::Applied { .. }
    ));
    assert_eq!(held[1].1.projection, PackProjectionState::None);
    let approved: Vec<bool> = held.iter().map(|(_, held)| held.approved).collect();
    assert_eq!(approved, [true, true, false]);
}

// spec: MEDULLA-TYPED-PACKS-R106.11
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pages_of_an_overview_name_each_connector_once_and_only_of_the_caller() {
    let (served, _guard) = served().await;
    let names = ["pack-a", "pack-b", "pack-c"];
    for name in names {
        bind(&served, name, ADMIN).await;
        imported(&served, &build_pack(name, &tools(name)), None).await;
    }
    let (mut found, mut after) = (Vec::new(), None::<String>);
    loop {
        let page = page(&served, after.as_deref(), Some(2)).await;
        assert!(page.connectors.len() <= 2);
        let rows = page.connectors.iter();
        found.extend(rows.map(|row| row.connector.as_str().to_string()));
        match page.next {
            Some(next) => after = Some(next.as_str().to_string()),
            None => break,
        }
    }
    assert_eq!(found, names);
    let foreign = served
        .pack("overview:foreign", ask("another-tenant", None, None))
        .await;
    assert!(refused("another tenant", foreign).starts_with("ACCESS_DENIED"));
    let empty = served
        .pack("overview:none", ask(TENANT, None, Some(0)))
        .await;
    assert!(refused("a page of nothing", empty).starts_with("INVALID_ARGUMENT"));
}

/// A failure below the pack is a code, a sentence that is always the same and the mark of the line
/// in the log, for the operator as well. Another tenant learns nothing of it.
// spec: MEDULLA-TYPED-PACKS-R106.11
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failure_below_the_pack_is_told_without_its_reason() {
    use medulla_handler_admin::admin::connector_pack::reproject::test_access::INJECT_BLOB_UNAVAILABLE;
    use medulla_kernel::lock_recovery::LockRecovery;
    const FOREIGN: &str = "another-tenant";
    let (served, _guard) = served().await;
    let name = "pack-a";
    bind(&served, name, ADMIN).await;
    let mut entries = tools(name);
    entries.push(ontology(
        name,
        &format!("<urn:{name}:Thing> a owl:Class ; rdfs:subClassOf kg:Agreement .\n"),
    ));
    imported(&served, &build_pack(name, &entries), None).await;
    LockRecovery::lock_or_panic(&INJECT_BLOB_UNAVAILABLE, "injected blob failure")
        .insert(name.to_string(), 1);
    let subscribed = std::sync::atomic::AtomicBool::new(false);
    medulla_handler_admin::connector_pack_projection::worker::sweep(&served.state, &subscribed)
        .await
        .unwrap();
    let (_, held) = all(&served).await.swap_remove(0);
    let code = "PACK_PROJECTION_BLOB_UNAVAILABLE";
    assert_eq!(held.failed_attempt.as_deref(), Some(code));
    let says = held.failed_detail.unwrap();
    let always = "the engine could not finish this step; the log of the server has the reason";
    assert!(
        says.starts_with(&format!("{code}: {always} (log mark ")),
        "{says}"
    );
    for (key, tenant) in [("foreign:theirs", TENANT), ("foreign:own", FOREIGN)] {
        let op = Box::new(ask(tenant, None, None));
        let method = Method::ConnectorPack { op };
        let answer = served
            .call_as_tenant_on("__commons__", FOREIGN, ADMIN, &["*"], key, method)
            .await;
        let said = format!("{:?} {:?}", answer.error, answer.error_detail);
        assert!(
            !said.contains(name) && !said.contains("could not"),
            "{said}"
        );
        if answer.error.is_some() {
            let codes = ["ACCESS_DENIED", "AUTH_TENANT_MISMATCH"];
            assert!(codes.iter().any(|code| said.contains(code)), "{said}");
            continue;
        }
        assert_eq!(tenant, FOREIGN);
        let page: ConnectorPackOverview = ok("Overview", answer);
        assert!(page.connectors.is_empty(), "{page:?}");
    }
}

/// A description that quotes somebody's address costs the connector neither its catalog nor the
/// tool: the graph shows the tool with a mark, and the state names the place.
// spec: MEDULLA-TYPED-PACKS-R106.8
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_address_in_a_description_leaves_the_catalog_whole() {
    use medulla_protocol_value_rules::change_envelope::material::REDACTED_HOST_IDENTITY;
    let (served, _guard) = served().await;
    let name = "pack-address";
    bind(&served, name, ADMIN).await;
    let address = "support@vendor.net";
    let pack = build_pack(
        name,
        &[
            tool(name, "ask", &format!("Writes to {address} for help.")),
            tool(name, "list", "Lists the mail of ada@example.org."),
        ],
    );
    imported(&served, &pack, None).await;
    describe(&served, "describe:address", vec![statement(&pack.0)]).await;
    work(&served).await;
    let (_, held) = all(&served).await.swap_remove(0);
    assert_eq!(held.catalog, PackCatalogProgress::Written, "{held:?}");
    assert_eq!(held.redacted.count, 1);
    assert_eq!(held.redacted.names, ["tool:ask.description"]);
    let stored = super::catalog::stored(&served).await;
    let shown = format!("Writes to {REDACTED_HOST_IDENTITY} for help.");
    assert!(stored.iter().any(|triple| triple.contains(&shown)));
    assert!(stored
        .iter()
        .any(|triple| triple.contains("ada@example.org")));
    assert!(!stored.iter().any(|triple| triple.contains(address)));
}
