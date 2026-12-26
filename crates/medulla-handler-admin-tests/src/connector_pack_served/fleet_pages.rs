//! The fleet catalog of a tenant with more tools than any one answer holds, page by page
//! (MEDULLA-TYPED-PACKS-R106.16).

use std::collections::BTreeSet;

use medulla_catalog_types::fleet_catalog::{
    DiscoveryCounts, DiscoveryOutcome, DiscoveryScope, FleetCatalogCursor, FleetCatalogKind,
    FleetCatalogListRequest, FleetCatalogOp, FleetCatalogPage, FleetDiscoveryRecordRequest,
    FleetWriteReceipt,
};
use medulla_method_contract::contract::{BoundedVec, Digest256, ResourceId};
use medulla_protocol_types::protocol::Method;

use medulla_handler_admin_test_harness::connector_pack_served::{
    bind, build_pack, head_of, imported, ok, refused, tool, Content, Served, ADMIN,
};
use medulla_protocol_contracts::support_04::Response;

const SERVERS: usize = 4;
const TOOLS: usize = 10_000;

fn connector(server: usize) -> String {
    format!("fleet-{server}")
}

/// The tools of one server, the first `changed` of them in a second form.
fn tools(name: &str, changed: usize) -> Vec<Content> {
    let form = |at| if at < changed { "Second" } else { "First" };
    (0..TOOLS)
        .map(|at| tool(name, &format!("operation_{at:05}"), form(at)))
        .collect()
}

async fn observe(served: &Served, name: &str) {
    observe_as(served, name, DiscoveryScope::TenantLocal).await;
}

async fn observe_as(served: &Served, name: &str, scope: DiscoveryScope) {
    let request = FleetDiscoveryRecordRequest {
        server_name: format!("{name}-server"),
        scope,
        connector: ResourceId::new(name).unwrap(),
        outcome: DiscoveryOutcome::Reachable,
        counts: DiscoveryCounts::default(),
        expected_revision: None,
    };
    let op = Box::new(FleetCatalogOp::RecordDiscovery { request });
    let key = format!("fleet:discovery:{name}");
    let answer = served.call(&key, Method::FleetCatalog { op }).await;
    let _: FleetWriteReceipt = ok("record_discovery", answer);
}

async fn page(served: &Served, cursor: Option<FleetCatalogCursor>, query: &str) -> Response {
    page_with(served, cursor, query, 256, &[]).await
}

/// One page as a caller that holds `grants` now.
async fn page_with(
    served: &Served,
    cursor: Option<FleetCatalogCursor>,
    query: &str,
    limit: u16,
    grants: &[Digest256],
) -> Response {
    let request = FleetCatalogListRequest {
        kind: FleetCatalogKind::Tools,
        query: Some(query.to_string()),
        grant_digests: BoundedVec::new(grants.to_vec()).unwrap(),
        limit: Some(limit),
        cursor,
    };
    let after = request.cursor.as_ref().map(|cursor| &cursor.after_id);
    let key = format!("fleet:list:{query}:{limit}:{}:{after:?}", grants.len());
    let op = Box::new(FleetCatalogOp::List { request });
    served.call(&key, Method::FleetCatalog { op }).await
}

// spec: MEDULLA-TYPED-PACKS-R106.16
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pages_of_40_000_tools_hold_every_tool_once() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let mut wanted = BTreeSet::new();
    let mut last = None;
    for server in 0..SERVERS {
        let name = connector(server);
        bind(&served, &name, ADMIN).await;
        last = Some(imported(&served, &build_pack(&name, &tools(&name, 0)), None).await);
        observe(&served, &name).await;
        wanted.extend((0..TOOLS).map(|at| format!("mcp:{name}/tool/operation_{at:05}")));
    }

    let begin = std::time::Instant::now();
    let first: FleetCatalogPage = ok("list", page(&served, None, "").await);
    let counted = begin.elapsed();
    let kept = first.next_cursor.clone();
    let mut read = Vec::new();
    let mut current = first;
    loop {
        assert_eq!(current.total as usize, wanted.len());
        assert!(current.rows.len() <= 256);
        read.extend(current.rows.iter().map(|row| row.key().1.to_string()));
        let Some(cursor) = current.next_cursor else {
            break;
        };
        current = ok("list", page(&served, Some(cursor), "").await);
    }
    println!("first page {counted:?}, all pages {:?}", begin.elapsed());
    assert_eq!(read.len(), wanted.len(), "no tool is read twice");
    assert_eq!(read.into_iter().collect::<BTreeSet<_>>(), wanted);

    // The filter reads the whole catalog, not the first tools of it.
    let found: FleetCatalogPage = ok("list", page(&served, None, "operation_09999").await);
    assert_eq!((found.total as usize, found.rows.len()), (SERVERS, SERVERS));

    // One changed tool in the last server ends the pages that were begun before it.
    let name = connector(SERVERS - 1);
    let changed = build_pack(&name, &tools(&name, 1));
    imported(&served, &changed, last.as_ref().map(head_of)).await;
    let stale = refused("an old cursor", page(&served, kept, "").await);
    assert!(stale.starts_with("FLEET_CURSOR_STALE"), "{stale}");
}

/// A page is judged by what its caller may see when it is read: a connector that was taken from
/// them between two pages ends the pages that were begun with it, and none of its tools is shown.
// spec: MEDULLA-TYPED-PACKS-R106.16
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_right_lost_between_two_pages_ends_them() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let grant = Digest256::from_bytes([7; 32]);
    for (name, scope) in [
        ("fleet-common", DiscoveryScope::TenantLocal),
        (
            "fleet-granted",
            DiscoveryScope::OauthGrant {
                grant_digest: grant,
            },
        ),
    ] {
        bind(&served, name, ADMIN).await;
        let two = [tool(name, "one", "One."), tool(name, "two", "Two.")];
        imported(&served, &build_pack(name, &two), None).await;
        observe_as(&served, name, scope).await;
    }
    let first = page_with(&served, None, "", 1, &[grant]).await;
    let first: FleetCatalogPage = ok("list", first);
    assert_eq!((first.total, first.rows.len()), (4, 1));

    let lost = page_with(&served, first.next_cursor.clone(), "", 1, &[]).await;
    let lost = refused("a cursor of a caller who saw more", lost);
    assert!(lost.starts_with("FLEET_CURSOR_STALE"), "{lost}");
    let again: FleetCatalogPage = ok("list", page_with(&served, None, "", 9, &[]).await);
    let shown: Vec<&str> = again.rows.iter().map(|row| row.key().1).collect();
    assert_eq!(
        (again.total, shown),
        (
            2,
            vec!["mcp:fleet-common/tool/one", "mcp:fleet-common/tool/two"]
        )
    );

    // With the grant again the pages go on where they were.
    let next = page_with(&served, first.next_cursor, "", 9, &[grant]).await;
    let next: FleetCatalogPage = ok("list", next);
    assert_eq!((next.total, next.rows.len()), (4, 3));
}
