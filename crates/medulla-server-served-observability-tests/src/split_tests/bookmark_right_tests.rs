// The right of a pack import to the graph the `bookmark` binding is built from
// (MEDULLA-IDENTITY-R779.3): the import itself needs none, a pack that declares `Bookmark` does,
// and is refused before the import writes anything.

use std::sync::Arc;

use medulla_catalog_types::connector_pack::{
    ConnectorPackOp, ConnectorPackStatus, ConnectorPackStatusRequest, PackImportResult,
};
use medulla_exec::exec::HashEmbedder;
use medulla_protocol_types::protocol::Method;
use medulla_server_api::state::{ServerState, TextEmbedderOverride};
use medulla_server_ops::api::query_txn::query_support::{HASH_ENCODER_ID, TEXT_ENCODER_REVISION};
use medulla_types_contract::contract::ResourceId;

use medulla_served_test_harness::connector_pack_harness::{ok, Served, TENANT};

const GRAPH: &str = "bookmark-right";
const IMPORTER: &str = "service:pack-importer";
const PLAIN: [(&str, &str); 1] = [("rows", "Document")];
const BOOKMARKS: [(&str, &str); 1] = [("rows", "Bookmark")];

/// An engine with a text embedder and an importer of packs without a right to any graph.
async fn served() -> Served {
    let embedder = TextEmbedderOverride::new(
        Arc::new(HashEmbedder::default()),
        HASH_ENCODER_ID,
        HASH_ENCODER_ID,
        TEXT_ENCODER_REVISION,
    )
    .expect("the hash embedder embeds text");
    let served =
        Served::provisioned_activating(GRAPH, "first-source", &PLAIN, GRAPH, Some(embedder)).await;
    served.register_reader(IMPORTER).await;
    let mut state = served.state().write().await;
    ServerState::provision_test_pack_admin(&mut state.isolation, IMPORTER);
    drop(state);
    served
}

async fn is_installed(served: &Served, connector: &str) -> bool {
    let op = Box::new(ConnectorPackOp::Status {
        request: ConnectorPackStatusRequest {
            tenant_id: TENANT.to_string(),
            connector: ResourceId::new(connector).unwrap(),
            full: true,
        },
    });
    let answer = served
        .verified(TENANT, &["*"], Method::ConnectorPack { op })
        .await;
    ok::<ConnectorPackStatus>("Status", answer).head.is_some()
}

/// How many refusals of the graph to the importer were recorded since the last look.
async fn refusals_recorded(served: &Served) -> usize {
    let (samples, dropped) = served.state().read().await.isolation.drain_denials();
    assert_eq!(dropped, 0);
    let of_graph = samples
        .iter()
        .filter(|sample| sample.principal == IMPORTER && sample.action == GRAPH);
    of_graph.count()
}

// spec: MEDULLA-IDENTITY-R779.3
#[tokio::test(flavor = "multi_thread")]
async fn a_pack_of_bookmarks_needs_the_right_to_the_graph_before_the_import_writes() {
    let served = served().await;
    let plain = served
        .import_as(IMPORTER, GRAPH, "plain-source", &PLAIN, &[])
        .await;
    let imported = ok::<PackImportResult>("Import", plain);
    assert!(matches!(imported, PackImportResult::Imported { .. }));
    // A pack without a class of the binding asks nothing, so nothing is recorded as refused.
    assert_eq!(refusals_recorded(&served).await, 0);

    let refused = served
        .import_as(IMPORTER, GRAPH, "bookmark-source", &BOOKMARKS, &[])
        .await;
    let refusal = refused.refusal_text().expect("no right to the graph");
    assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
    assert_eq!(refusals_recorded(&served).await, 1);
    assert!(!is_installed(&served, "bookmark-source").await);

    served.grant_graph_read(IMPORTER).await;
    let granted = served
        .import_as(IMPORTER, GRAPH, "bookmark-source", &BOOKMARKS, &[])
        .await;
    let imported = ok::<PackImportResult>("Import", granted);
    assert!(matches!(imported, PackImportResult::Imported { .. }));
    assert!(is_installed(&served, "bookmark-source").await);
}
