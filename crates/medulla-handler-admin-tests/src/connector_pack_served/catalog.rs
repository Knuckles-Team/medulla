//! The catalog the engine derives from a pack, from the statement of the host to its removal
//! (MEDULLA-TYPED-PACKS-R106.8, R106.9, R106.10).

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use medulla_catalog_types::catalog_read::{CatalogReadAnswer, CatalogReadOp};
use medulla_catalog_types::connector_pack::describe::{
    AdmissionReceiptHead, ConnectorPackDescribeRequest, ConnectorPackDescribeResult,
    ConnectorStatement, PackAgreement, StatedEffect, StatementOutcome, ToolDifference,
};
use medulla_catalog_types::connector_pack::overview::PackCatalogProgress;
use medulla_catalog_types::connector_pack::{
    ConnectorPackIndex, ConnectorPackOp, ConnectorPackRetireRequest, ConnectorPackUnbindRequest,
};
use medulla_handler_admin::connector_pack_projection::worker::sweep;
use medulla_method_contract::contract::{Digest256, ResourceId};
use medulla_persistence_catalog_ledgers::connector_pack::describe::ConnectorPackDescribeExt;
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use medulla_protocol_types::protocol::Method;

use medulla_handler_admin_test_harness::connector_pack_served::{
    bind, build_pack, context, head_of, imported, ok, refused, skill, tool,
};
use medulla_handler_admin_test_harness::connector_pack_served::{Content, Served, ADMIN, TENANT};

pub(super) const GRAPH: &str = "catalog-of-packs";

pub(super) async fn served() -> (Served, medulla_kernel::crypto::TestEnvReadGuard) {
    let served = Served::new();
    let guard = served.with_graph_persistence().await;
    let created = served
        .call(
            "catalog:create",
            Method::CreateGraph {
                graph_name: GRAPH.to_string(),
                graph_type: medulla_protocol_contracts::support_04::GraphType::Global,
            },
        )
        .await;
    assert!(created.error.is_none(), "{created:?}");
    (served, guard)
}

/// A pack of two tools, one of which can destroy, and a skill.
pub(super) fn tools(connector: &str) -> Vec<Content> {
    let list = tool(connector, "list", "Lists boards.");
    let mut remove = tool(connector, "remove", "Removes a board.");
    remove.annotations.read_only_hint = Some(false);
    remove.annotations.destructive_hint = Some(true);
    let how = skill(connector, &format!("{connector}-how"), &[&list]);
    vec![list, remove, how]
}

pub(super) fn statement(index: &ConnectorPackIndex) -> ConnectorStatement {
    ConnectorStatement {
        connector: index.connector.clone(),
        pack_digest: index.pack_digest,
        server_version: "1.0.0".to_string(),
        owner: Some("team-boards".to_string()),
        receipt: AdmissionReceiptHead {
            receipt_id: "receipt-1".to_string(),
            evidence_digest: Digest256::sha256(b"evidence"),
            admitted_at_ms: 1,
        },
        differences: Vec::new(),
    }
}

pub(super) async fn describe(
    served: &Served,
    key: &str,
    statements: Vec<ConnectorStatement>,
) -> Vec<StatementOutcome> {
    let request = Box::new(ConnectorPackDescribeRequest {
        context: context(key),
        graph: GRAPH.to_string(),
        statements,
    });
    let result: ConnectorPackDescribeResult = ok(
        "Describe",
        served
            .pack(key, ConnectorPackOp::Describe { request })
            .await,
    );
    result.outcomes
}

fn refusal(outcome: &StatementOutcome) -> &str {
    match outcome {
        StatementOutcome::Refused { code, .. } => code,
        StatementOutcome::Accepted { .. } => "accepted",
    }
}

/// Run the worker until its stream is empty.
pub(super) async fn work(served: &Served) {
    let subscribed = AtomicBool::new(false);
    while sweep(&served.state, &subscribed).await.unwrap() {}
}

/// The assets a browse answers, by name, and the total of its counts.
async fn browse(served: &Served) -> (Vec<String>, u64) {
    let op = CatalogReadOp::Browse {
        kind: None,
        owner: None,
        limit: None,
        cursor: None,
    };
    let answer: CatalogReadAnswer = ok(
        "Browse",
        served
            .call_on(
                GRAPH,
                "catalog:browse",
                Method::CatalogRead { op: Box::new(op) },
            )
            .await,
    );
    let names = answer.rows.into_iter().filter_map(|row| row.name).collect();
    let counted = answer.kind_counts.iter().map(|kind| kind.count).sum();
    (names, counted)
}

async fn catalog_graph(served: &Served) -> Arc<medulla_graph_core::graph::GraphCore> {
    medulla_server_auth::access::open_named_graph(
        &served.state,
        Some(ADMIN),
        GRAPH,
        medulla_isolation::isolation::AccessLevel::Read,
    )
    .await
    .expect("the catalog graph")
}

/// The triples the graph holds, also of a withdrawn pack.
pub(super) async fn stored(served: &Served) -> std::collections::BTreeSet<String> {
    let core = catalog_graph(served).await;
    medulla_rdf::mapping::export_triples(&core, GRAPH)
        .unwrap()
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn mentions(triples: &std::collections::BTreeSet<String>, connector: &str) -> usize {
    let node = format!("urn:arbora:asset:{connector}:");
    triples
        .iter()
        .filter(|triple| triple.contains(&node))
        .count()
}

pub(super) async fn unbind(served: &Served, connector: &str) {
    let key = format!("unbind:{connector}");
    let request = ConnectorPackUnbindRequest {
        context: context(&key),
        connector: ResourceId::new(connector).unwrap(),
    };
    let _: serde_json::Value = ok(
        "Unbind",
        served.pack(&key, ConnectorPackOp::Unbind { request }).await,
    );
}

// spec: MEDULLA-TYPED-PACKS-R106.8
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_catalog_follows_from_the_pack_and_a_new_pack_takes_its_place_at_once() {
    let (served, _guard) = served().await;
    let name = "pack-catalog";
    bind(&served, name, ADMIN).await;
    let first = build_pack(name, &tools(name));
    let receipt = imported(&served, &first, None).await;
    work(&served).await;
    assert_eq!(
        browse(&served).await,
        (Vec::new(), 0),
        "nobody described it"
    );

    let said = describe(&served, "describe:1", vec![statement(&first.0)]).await;
    assert!(matches!(
        said[..],
        [StatementOutcome::Accepted {
            agreement: PackAgreement::Matches,
            ..
        }]
    ));
    work(&served).await;
    let how = format!("{name}-how");
    let expected = ["list", how.as_str(), "remove"]
        .map(str::to_string)
        .to_vec();
    assert_eq!(browse(&served).await, (expected.clone(), 3));
    let held = stored(&served).await;
    let digest = first.0.pack_digest.to_hex();
    assert_eq!(held.iter().filter(|t| t.contains(&digest)).count(), 1);
    assert!(held
        .iter()
        .any(|t| t.contains("tool:remove") && t.contains("DeleteAction")));
    assert!(held
        .iter()
        .any(|t| t.contains("tool:list") && t.contains("SearchAction")));

    // The same statement again changes nothing.
    describe(&served, "describe:again", vec![statement(&first.0)]).await;
    work(&served).await;
    assert_eq!(stored(&served).await, held);

    // A new pack keeps the old catalog until it is described, then replaces all of it.
    let second = build_pack(name, &[tool(name, "find", "Finds boards.")]);
    let (mut index, archive) = second.clone();
    index.archive.blob_digest = served.upload(&archive).await;
    let landed = medulla_handler_admin_test_harness::connector_pack_served::import_uploaded_with(
        &served,
        index,
        Some(head_of(&receipt)),
        true,
    )
    .await;
    let _: serde_json::Value = ok("the second import", landed);
    work(&served).await;
    assert_eq!(browse(&served).await, (expected, 3));
    let outdated = describe(&served, "describe:old", vec![statement(&first.0)]).await;
    assert_eq!(refusal(&outdated[0]), "PACK_DIGEST_MISMATCH");
    describe(&served, "describe:2", vec![statement(&second.0)]).await;
    work(&served).await;
    assert_eq!(browse(&served).await, (vec!["find".to_string()], 1));
    let held = stored(&served).await;
    assert!(!held
        .iter()
        .any(|t| t.contains(&digest) || t.contains("tool:remove")));
}

/// A pack of `count` tools. From about 700 on its catalog is cut into parts. Its graph is written
/// for the ontology it brings.
fn many(connector: &str, count: usize) -> Vec<Content> {
    (0..count)
        .map(|at| tool(connector, &format!("t{at}"), "Lists boards."))
        .chain([super::outbox::ontology_entry(connector)])
        .collect()
}

/// Large enough for a catalog that is evaluated while the graph of its pack is written.
const AHEAD: usize = 900;

/// Project `connector` as the worker does, in a task of its own.
async fn projecting(
    served: &Served,
    connector: &str,
) -> tokio::task::JoinHandle<Result<bool, String>> {
    use medulla_handler_admin::connector_pack_projection::worker::{test_access, CONSUMER};
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let (state, connector) = (served.state.clone(), ResourceId::new(connector).unwrap());
    tokio::spawn(medulla_server_api::request_scope::engine_work(
        CONSUMER,
        async move { test_access::project(&state, &store, TENANT, &connector).await },
    ))
}

/// While the graph of a pack is not written, nothing of its catalog can be read, whether it is
/// large and evaluated meanwhile or small. A server that stops there leaves nothing, and the
/// catalog is whole when the pack comes again, also under a policy that changed while it waited.
// spec: MEDULLA-TYPED-PACKS-R106.33
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_of_a_catalog_shows_before_its_own_graph() {
    use medulla_catalog_types::connector_pack::ids::pack_projection_graph_name;
    use medulla_server_request_context::routed_write_coalescer::lock_graph;
    let (served, _guard) = served().await;
    for (name, count) in [("pack-large", AHEAD), ("pack-small", 3)] {
        bind(&served, name, ADMIN).await;
        let pack = build_pack(name, &many(name, count));
        imported(&served, &pack, None).await;
        describe(&served, name, vec![statement(&pack.0)]).await;
        let connector = ResourceId::new(name).unwrap();
        let graph = pack_projection_graph_name(TENANT, &connector).unwrap();
        let before = stored(&served).await;

        let lane = lock_graph(&graph).await;
        let stopped = projecting(&served, name).await;
        for _ in 0..40 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            assert!(!stopped.is_finished(), "{name}");
            assert_eq!(stored(&served).await, before, "{name}");
        }
        stopped.abort();
        assert!(stopped.await.unwrap_err().is_cancelled());
        let waiting = projecting(&served, name).await;
        tokio::time::sleep(std::time::Duration::from_secs(4)).await;
        served.state.write().await.isolation.register_agent(
            medulla_identity_core_types::acl::AgentIdentity {
                agent_id: format!("someone-{name}"),
                role: medulla_identity_core_types::acl::AgentRole::Agent,
                teams: Vec::new(),
                roles: Vec::new(),
            },
        );
        assert_eq!(stored(&served).await, before, "{name}");
        drop(lane);
        assert_eq!(waiting.await.unwrap(), Ok(true), "{name}");

        let held = stored(&served).await;
        for at in 0..count {
            let asset = format!("<urn:arbora:asset:{name}:tool:t{at}> ");
            assert!(held.iter().any(|t| t.starts_with(&asset)), "{asset}");
        }
        let store = served.state.write().await.ensure_agent_library().unwrap();
        let head = store.described_connector_pack(TENANT, &connector).unwrap();
        let catalog = head.unwrap().catalog.unwrap();
        assert_eq!(catalog.state(), PackCatalogProgress::Written, "{name}");
        // Again it has nothing to write.
        assert_eq!(projecting(&served, name).await.await.unwrap(), Ok(false));
        assert_eq!(stored(&served).await, held, "{name}");
    }
}

/// Make the files of `to` those of `from`. A file that exists stays the same one with other
/// bytes, because a store knows its place.
fn copied(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(to).unwrap() {
        let (entry, file) = entry
            .map(|entry| (entry.path(), entry.file_name()))
            .unwrap();
        match (from.join(file).exists(), entry.is_dir()) {
            (true, _) => {}
            (false, true) => std::fs::remove_dir_all(entry).unwrap(),
            (false, false) => std::fs::remove_file(entry).unwrap(),
        }
    }
    for entry in std::fs::read_dir(from).unwrap() {
        let (entry, file) = entry
            .map(|entry| (entry.path(), entry.file_name()))
            .unwrap();
        if entry.is_dir() {
            copied(&entry, &to.join(file));
        } else if entry.is_file() {
            std::fs::copy(&entry, to.join(file)).unwrap();
        }
    }
}

/// The catalog is durable and its server ends before a reader sees it. The next start shows the
/// whole catalog, with nothing left to write.
// spec: MEDULLA-TYPED-PACKS-R106.36
#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn a_catalog_whose_publication_never_came_is_whole_after_a_start() {
    let (served, guard) = served().await;
    bring(&served, "pack-shown").await;
    work(&served).await;
    let name = "pack-cut";
    bind(&served, name, ADMIN).await;
    let pack = build_pack(name, &many(name, AHEAD));
    imported(&served, &pack, None).await;
    describe(&served, name, vec![statement(&pack.0)]).await;

    let core = catalog_graph(&served).await;
    let stores = served.state.read().await.persistence.clone().unwrap();
    let file = medulla_kernel::persist::sanitize(GRAPH);
    let before = core.version();
    let durable = || async { stores.read_mutation_graph_version(&file).await.unwrap() };
    assert_eq!(durable().await, Some(before));

    // A publication needs the vectors of the graph, and this reader keeps them.
    let (release, released) = std::sync::mpsc::sync_channel::<()>(1);
    let (keeps, kept) = tokio::sync::oneshot::channel();
    let held = Arc::clone(&core);
    let reader = std::thread::spawn(move || {
        let _vectors = held.semantic_store.read();
        keeps.send(()).unwrap();
        let _ = released.recv_timeout(std::time::Duration::from_secs(600));
    });
    kept.await.unwrap();
    let writing = projecting(&served, name).await;
    let written = async {
        while durable().await <= Some(before) {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    };
    let limit = std::time::Duration::from_secs(120);
    tokio::time::timeout(limit, written)
        .await
        .expect("a commit");
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert!(!writing.is_finished());
    assert_eq!(core.version(), before, "no reader sees the commit");
    let end = tempfile::tempdir().unwrap();
    copied(served.dir.path(), end.path());

    release.send(()).unwrap();
    medulla_kernel::test_rendezvous::join_bounded(reader, "the reader of the vectors");
    assert_eq!(writing.await.unwrap(), Ok(true));
    let whole = stored(&served).await;
    assert!(whole.iter().any(|t| t.contains("tool:t899>")));

    drop((core, stores, guard));
    let Served { dir, state } = served;
    assert!(Arc::into_inner(state).is_some(), "nothing holds the engine");
    copied(end.path(), dir.path());
    let started = Served::on(dir);
    let _guard = started.with_graph_persistence().await;
    let stores = started.state.read().await.persistence.clone().unwrap();
    assert!(stores.load_all(&started.state).await.unwrap() > 0);
    assert_eq!(stored(&started).await, whole);
    work(&started).await;
    assert_eq!(stored(&started).await, whole);
}

/// A pack whose own graph fails keeps the catalog of the pack before it, and the failure is that
/// of the graph alone. When the graph is written the new catalog takes the place of the old one.
// spec: MEDULLA-TYPED-PACKS-R106.33
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_graph_leaves_the_catalog_of_before() {
    use medulla_handler_admin::admin::connector_pack::reproject::test_access::INJECT_BLOB_UNAVAILABLE;
    use medulla_kernel::lock_recovery::LockRecovery;
    let (served, _guard) = served().await;
    let name = "pack-failed-graph";
    bind(&served, name, ADMIN).await;
    let first = build_pack(name, &tools(name));
    let receipt = imported(&served, &first, None).await;
    describe(&served, "describe:before", vec![statement(&first.0)]).await;
    work(&served).await;
    let old = stored(&served).await;
    assert!(mentions(&old, name) > 0);

    let (mut index, archive) = build_pack(name, &many(name, AHEAD));
    index.archive.blob_digest = served.upload(&archive).await;
    let said = statement(&index);
    let landed = medulla_handler_admin_test_harness::connector_pack_served::import_uploaded_with(
        &served,
        index,
        Some(head_of(&receipt)),
        true,
    )
    .await;
    let _: serde_json::Value = ok("the second import", landed);
    describe(&served, "describe:after", vec![said]).await;
    let injected = || LockRecovery::lock_or_panic(&INJECT_BLOB_UNAVAILABLE, "injected failure");
    injected().insert(name.to_string(), u32::MAX);
    let failed = projecting(&served, name).await.await.unwrap();
    injected().remove(name);
    assert!(failed.is_err(), "{failed:?}");
    assert_eq!(stored(&served).await, old);
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let connector = ResourceId::new(name).unwrap();
    let head = store.described_connector_pack(TENANT, &connector).unwrap();
    let catalog = head.unwrap().catalog.unwrap();
    assert!(catalog.retry().is_none(), "{catalog:?}");

    assert_eq!(projecting(&served, name).await.await.unwrap(), Ok(true));
    let new = stored(&served).await;
    assert!(new.iter().any(|t| t.contains("tool:t899>")));
    assert!(!new.iter().any(|t| t.contains("tool:remove")));
}

/// Every resource of a pack is an asset under its URI and
/// leaves with the pack that no longer has it.
// spec: MEDULLA-TYPED-PACKS-R106.8
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_resource_of_a_pack_is_an_asset() {
    use medulla_catalog_types::connector_pack::{PackAnnotations, PackEntryKind};
    let resource = |uri: &str| Content {
        kind: PackEntryKind::Resource,
        uri: uri.to_string(),
        name: uri.rsplit('/').next().unwrap_or(uri).to_string(),
        media_type: "application/json",
        body: b"{}".to_vec(),
        input_schema: None,
        annotations: PackAnnotations::default(),
        references: Vec::new(),
    };
    let (served, _guard) = served().await;
    let name = "pack-resources";
    bind(&served, name, ADMIN).await;
    let (one, two) = ("config://demo/limits", "data://demo/orders");
    let first = build_pack(
        name,
        &[tool(name, "list", "l"), resource(one), resource(two)],
    );
    let receipt = imported(&served, &first, None).await;
    describe(&served, "resources:1", vec![statement(&first.0)]).await;
    work(&served).await;
    let shown = ["list", one, two].map(str::to_string).to_vec();
    let (mut names, count) = browse(&served).await;
    names.sort_by_key(|name| shown.iter().position(|other| other == name));
    assert_eq!((names, count), (shown, 3));
    let held = stored(&served).await;
    let typed = |t: &&String| t.contains("catalog#ResourceAsset");
    assert_eq!(held.iter().filter(typed).count(), 2);

    let second = build_pack(name, &[tool(name, "list", "l"), resource(two)]);
    let (mut index, archive) = second.clone();
    index.archive.blob_digest = served.upload(&archive).await;
    let landed = medulla_handler_admin_test_harness::connector_pack_served::import_uploaded_with(
        &served,
        index,
        Some(head_of(&receipt)),
        true,
    )
    .await;
    let _: serde_json::Value = ok("the second import", landed);
    describe(&served, "resources:2", vec![statement(&second.0)]).await;
    work(&served).await;
    let (names, count) = browse(&served).await;
    assert_eq!(count, 2);
    assert!(!names.contains(&one.to_string()), "{names:?}");

    // Retired alone, it is in no read before a worker has run.
    let key = "retire:resource";
    let uris = vec![two.to_string()];
    let request = ConnectorPackRetireRequest {
        context: context(key),
        connector: ResourceId::new(name).unwrap(),
        uri_pages: medulla_catalog_types::connector_pack::paginate(uris).unwrap(),
    };
    let _: serde_json::Value = ok(
        "Retire",
        served.pack(key, ConnectorPackOp::Retire { request }).await,
    );
    assert_eq!(browse(&served).await, (vec!["list".to_string()], 1));
}

/// The address of a resource can name a user and hold a secret. Neither is in the graph or in SQL,
/// and two such resources stay two assets.
// spec: MEDULLA-TYPED-PACKS-R106.8
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_address_of_a_resource_is_stored_without_its_secrets() {
    use medulla_catalog_types::connector_pack::{PackAnnotations, PackEntryKind};
    let resource = |uri: &str, name: &str| Content {
        kind: PackEntryKind::Resource,
        uri: uri.to_string(),
        name: name.to_string(),
        media_type: "application/json",
        body: b"{}".to_vec(),
        input_schema: None,
        annotations: PackAnnotations::default(),
        references: Vec::new(),
    };
    let (served, _guard) = served().await;
    let name = "pack-addresses";
    bind(&served, name, ADMIN).await;
    let pack = build_pack(
        name,
        &[
            tool(name, "list", "l"),
            resource("https://ann:secret-hidden@host/a", "orders-a"),
            resource("https://host/b?token=hidden", "orders-b"),
            resource("data://demo/%2Fhome%2Fhidden", "orders-c"),
        ],
    );
    imported(&served, &pack, None).await;
    describe(&served, "addresses:1", vec![statement(&pack.0)]).await;
    work(&served).await;
    let (names, count) = browse(&served).await;
    assert_eq!(count, 4, "{names:?}");
    for shown in ["orders-a", "orders-b", "orders-c"] {
        assert!(names.contains(&shown.to_string()), "{names:?}");
    }
    let held = stored(&served).await;
    assert!(held.iter().all(|t| !t.contains("hidden")), "{held:?}");
    let query = "SELECT uri FROM connector_resources ORDER BY name";
    let found = super::catalog_sql::read(&served, "addresses:sql", query).await;
    let shown = [
        "https://host/a",
        "https://host/b?token=",
        "data://demo/%2Fhome%2Fhidden",
    ];
    assert_eq!(found, shown.map(|uri| serde_json::json!({ "uri": uri })));
}

/// The first catalog is written alone and the others, which wait for it, in one commit. Each is
/// written at its first attempt.
// spec: MEDULLA-TYPED-PACKS-R106.13
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn catalogs_of_one_commit_are_written_at_once() {
    let (served, _guard) = served().await;
    let names: Vec<String> = (0..8).map(|at| format!("pack-beside-{at}")).collect();
    let mut statements = Vec::new();
    for name in &names {
        bind(&served, name, ADMIN).await;
        let pack = build_pack(name, &tools(name));
        imported(&served, &pack, None).await;
        statements.push(statement(&pack.0));
    }
    describe(&served, "describe:beside", statements).await;
    work(&served).await;
    let store = served.state.write().await.ensure_agent_library().unwrap();
    for name in &names {
        let connector = ResourceId::new(name).unwrap();
        let head = store.described_connector_pack(TENANT, &connector).unwrap();
        let catalog = head.unwrap().catalog.unwrap();
        assert_eq!(catalog.state(), PackCatalogProgress::Written, "{name}");
        assert!(catalog.retry().is_none(), "{catalog:?}");
    }
}

// spec: MEDULLA-TYPED-PACKS-R106.10
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_statement_is_judged_against_the_pack_and_refused_by_itself() {
    let (served, _guard) = served().await;
    let names = ["pack-state-a", "pack-state-b", "pack-state-c"];
    let mut packs = Vec::new();
    for name in names {
        bind(&served, name, ADMIN).await;
        let pack = build_pack(name, &tools(name));
        imported(&served, &pack, None).await;
        packs.push(pack);
    }
    unbind(&served, names[2]).await;
    let differs = |tool: &str, served, effect| ToolDifference {
        tool: tool.to_string(),
        served,
        effect,
    };
    let of = |pack: usize, differences| ConnectorStatement {
        differences,
        ..statement(&packs[pack].0)
    };
    let mut nothing = of(0, Vec::new());
    nothing.receipt.evidence_digest = Digest256::sha256(b"{}");
    let mut unknown = of(0, Vec::new());
    unknown.connector = ResourceId::new("pack-state-none").unwrap();
    let said = describe(
        &served,
        "describe:judged",
        vec![
            of(0, vec![differs("remove", true, Some(StatedEffect::Read))]),
            nothing,
            unknown,
            of(2, Vec::new()),
            of(
                1,
                vec![
                    differs("list", true, Some(StatedEffect::Write)),
                    differs("new", true, None),
                ],
            ),
        ],
    )
    .await;
    let codes: Vec<&str> = said.iter().map(refusal).collect();
    assert_eq!(
        codes,
        [
            "EFFECT_LOOSER_THAN_PACK",
            "EMPTY_EVIDENCE",
            "PACK_DIGEST_MISMATCH",
            "PACK_NOT_APPROVED",
            "accepted"
        ]
    );
    assert!(matches!(
        said[4],
        StatementOutcome::Accepted {
            agreement: PackAgreement::DiffersFromPack,
            ..
        }
    ));
    work(&served).await;
    let held = stored(&served).await;
    assert_eq!(
        (mentions(&held, names[0]), mentions(&held, names[2])),
        (0, 0)
    );
    let list = held
        .iter()
        .find(|t| t.contains("tool:list") && t.contains("actionType"));
    assert!(
        list.unwrap().contains("UpdateAction"),
        "stricter than the pack"
    );
    // A tool the pack does not hold is in no catalog of the pack.
    assert!(!held.iter().any(|t| t.contains("tool:new")));

    // Who may not write the graph states nothing.
    let request = Box::new(ConnectorPackDescribeRequest {
        context: context("describe:stranger"),
        graph: "no-such-graph".to_string(),
        statements: vec![of(0, Vec::new())],
    });
    refused(
        "a statement for a graph that is not there",
        served
            .pack("describe:stranger", ConnectorPackOp::Describe { request })
            .await,
    );
}

// spec: MEDULLA-TYPED-PACKS-R106.9
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_withdrawn_pack_is_hidden_at_once_and_removed_by_the_next_worker() {
    let (served, _guard) = served().await;
    let names = ["pack-gone", "pack-kept"];
    let mut statements = Vec::new();
    for name in names {
        bind(&served, name, ADMIN).await;
        let pack = build_pack(name, &tools(name));
        imported(&served, &pack, None).await;
        statements.push(statement(&pack.0));
    }
    describe(&served, "describe:both", statements).await;
    work(&served).await;
    assert_eq!(browse(&served).await.1, 6);

    unbind(&served, names[0]).await;
    let key = "retire:list";
    let request = ConnectorPackRetireRequest {
        context: context(key),
        connector: ResourceId::new(names[1]).unwrap(),
        uri_pages: medulla_catalog_types::connector_pack::paginate(vec![format!(
            "tool://{}/list",
            names[1]
        )])
        .unwrap(),
    };
    let _: serde_json::Value = ok(
        "Retire",
        served.pack(key, ConnectorPackOp::Retire { request }).await,
    );
    // No worker has run: the nodes are there, and no read of the catalog answers them.
    let held = stored(&served).await;
    assert!(mentions(&held, names[0]) > 0 && held.iter().any(|t| t.contains("tool:list")));
    let kept = vec![format!("{}-how", names[1]), "remove".to_string()];
    assert_eq!(browse(&served).await, (kept.clone(), 2));
    let gone = CatalogReadOp::Detail {
        asset_id: format!("urn:arbora:asset:{}:tool:remove", names[0]),
    };
    let answer = served
        .call_on(
            GRAPH,
            "catalog:gone",
            Method::CatalogRead { op: Box::new(gone) },
        )
        .await;
    assert!(refused("a withdrawn asset", answer).starts_with("ASSET_NOT_FOUND"));

    // The withdrawal is durable with its event, so a worker that starts later takes it out.
    work(&served).await;
    let held = stored(&served).await;
    assert_eq!(mentions(&held, names[0]), 0);
    assert!(!held.iter().any(|t| t.contains("tool:list")));
    assert_eq!(browse(&served).await, (kept, 2));

    // Bound again, the pack stands again without a new import.
    bind(
        &served,
        names[0],
        medulla_handler_admin_test_harness::connector_pack_served::SECOND_APPROVER,
    )
    .await;
    work(&served).await;
    assert_eq!(browse(&served).await.1, 5);
}

/// Without sign-in the engine writes a catalog as the program that described the pack, with the
/// rights the program has at that moment.
// spec: MEDULLA-TYPED-PACKS-R106.8
/// Only a System identity writes the nodes of a connector. The worker writes a catalog for the
/// agent that described the pack, so it writes none for a program that may not, and leaves the
/// code of the refusal on the head.
#[tokio::test]
async fn without_sign_in_a_catalog_is_written_on_the_rights_of_who_described_the_pack() {
    use medulla_identity_core_types::acl::{
        AgentIdentity, AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector, Role,
    };
    const PROGRAM: &str = "agent:describer";
    let (served, _guard) = served().await;
    {
        let mut state = served.state.write().await;
        state.local_anonymous = true;
        state.isolation.add_role(Role::new("describer"));
        for action in [RbacAction::Read, RbacAction::Write] {
            state.isolation.add_grant(Grant {
                role: "describer".to_string(),
                resource: ResourceSelector::Graph(GRAPH.to_string()),
                action,
                effect: GrantEffect::Allow,
            });
        }
        for (agent_id, role, roles) in [
            (
                medulla_handler_admin_test_harness::connector_pack_served::OWNER,
                AgentRole::System,
                vec![],
            ),
            (PROGRAM, AgentRole::Agent, vec!["describer".to_string()]),
        ] {
            state.isolation.register_agent(AgentIdentity {
                agent_id: agent_id.to_string(),
                role,
                teams: Vec::new(),
                roles,
            });
        }
    }
    let name = "pack-of-a-program";
    bind(&served, name, ADMIN).await;
    let pack = build_pack(name, &tools(name));
    imported(&served, &pack, None).await;
    let described = async |key: &str, by: &str| {
        let request = Box::new(ConnectorPackDescribeRequest {
            context: context(key),
            graph: GRAPH.to_string(),
            statements: vec![statement(&pack.0)],
        });
        let op = ConnectorPackOp::Describe { request };
        let said: ConnectorPackDescribeResult = ok("Describe", served.pack_as(by, key, op).await);
        assert_eq!(refusal(&said.outcomes[0]), "accepted");
        work(&served).await;
        let (_, held) = super::overview::all(&served).await.swap_remove(0);
        (mentions(&stored(&served).await, name), held)
    };
    let (written, held) = described("by-a-program", PROGRAM).await;
    assert_eq!(written, 0);
    assert_eq!(held.catalog, PackCatalogProgress::Waiting);
    assert_eq!(
        held.failed_attempt.as_deref(),
        Some("PACK_DESCRIPTION_NOT_OF_HOST")
    );
    let says = held.failed_detail.unwrap();
    assert!(
        says.contains("the host itself has to describe this pack"),
        "{says}"
    );

    let (written, held) = described("by-the-owner", ADMIN).await;
    assert_ne!(written, 0);
    assert_eq!(held.catalog, PackCatalogProgress::Written);
    assert_eq!((held.failed_attempt, held.failed_detail), (None, None));
}

/// Two connectors: the pack of the first declares a class in the namespace of the second.
const CLAIMANT: &str = "demo-shop";
const HOLDER: &str = "orders-api";
const CLAIMED: &str = "https://example.org/connector/orders#Order";
const OWN: &str = "https://example.org/connector/demo#Basket";

/// Import and describe one of the two, without a run of the worker.
async fn bring(served: &Served, name: &str) {
    let mut entries = tools(name);
    if name == CLAIMANT {
        let class = |iri: &str| format!("<{iri}> a owl:Class ; rdfs:subClassOf kg:Agreement .\n");
        let classes = class(CLAIMED) + &class(OWN);
        entries.push(super::contract::ontology(name, &classes));
        let mut declaration = super::scale::declaration();
        let sources = serde_json::json!({"sources": [
            {"source_id": "orders", "record_type": "Order"},
            {"source_id": "baskets", "record_type": "Basket"},
        ]});
        declaration.body = sources.to_string().into_bytes();
        entries.push(declaration);
    }
    bind(served, name, ADMIN).await;
    let pack = build_pack(name, &entries);
    imported(served, &pack, None).await;
    describe(
        served,
        &format!("describe:{name}"),
        vec![statement(&pack.0)],
    )
    .await;
}

/// The classes the catalog names, and what the state of the claimant says of the refused ones.
async fn judged(served: &Served) -> (Vec<&'static str>, Vec<(String, String)>) {
    let triples = stored(served).await;
    let is_class = |class: &&str| {
        let start = format!("<{class}> <http://www.w3.org/1999/02/22-rdf-syntax-ns#type>");
        triples.iter().any(|triple| triple.starts_with(&start))
    };
    let classes = [CLAIMED, OWN].into_iter().filter(is_class).collect();
    assert!(mentions(&triples, CLAIMANT) > 0, "the rest of it stays");
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let connector = ResourceId::new(CLAIMANT).unwrap();
    let head = store.described_connector_pack(TENANT, &connector).unwrap();
    let catalog = head.unwrap().catalog.unwrap();
    assert_eq!(catalog.state(), PackCatalogProgress::Written);
    assert!(catalog.retry().is_none(), "{:?}", catalog.retry());
    let refused = catalog.written().unwrap().refused_classes.clone();
    assert_eq!(refused.count, refused.classes.len() as u64);
    let refused = refused.classes.into_iter();
    (
        classes,
        refused.map(|class| (class.class, class.held_by)).collect(),
    )
}

fn withdrawn() -> (Vec<&'static str>, Vec<(String, String)>) {
    (vec![OWN], vec![(CLAIMED.to_string(), HOLDER.to_string())])
}

/// The catalog is the same whichever of the two comes first, and when both come at once.
// spec: MEDULLA-TYPED-PACKS-R106.26
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_class_in_the_namespace_of_another_connector_is_refused_in_both_orders() {
    for order in [[CLAIMANT, HOLDER], [HOLDER, CLAIMANT]] {
        for between in [true, false] {
            let (served, _guard) = served().await;
            for name in order {
                bring(&served, name).await;
                if between {
                    work(&served).await;
                }
            }
            work(&served).await;
            assert_eq!(judged(&served).await, withdrawn(), "{order:?} {between}");
        }
    }
    let (served, _guard) = served().await;
    tokio::join!(bring(&served, CLAIMANT), bring(&served, HOLDER));
    work(&served).await;
    assert_eq!(judged(&served).await, withdrawn());
}

// spec: MEDULLA-TYPED-PACKS-R106.26
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_connector_that_comes_later_takes_its_namespace_back() {
    let (served, _guard) = served().await;
    bring(&served, CLAIMANT).await;
    work(&served).await;
    assert_eq!(judged(&served).await, (vec![CLAIMED, OWN], Vec::new()));
    // The holder needs no statement: its name is taken when its pack is there.
    bind(&served, HOLDER, ADMIN).await;
    let pack = build_pack(HOLDER, &tools(HOLDER));
    imported(&served, &pack, None).await;
    work(&served).await;
    assert_eq!(judged(&served).await, withdrawn());
}

/// The engine ends after the second import and before any worker ran.
// spec: MEDULLA-TYPED-PACKS-R106.26
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_between_the_two_changes_nothing() {
    let (served, guard) = served().await;
    bring(&served, CLAIMANT).await;
    work(&served).await;
    bring(&served, HOLDER).await;
    drop(guard);
    let served = served.restarted();
    let _guard = served.with_graph_persistence().await;
    // The start of the server brings the stored graphs back.
    let stores = served.state.read().await.persistence.clone().unwrap();
    assert!(stores.load_all(&served.state).await.unwrap() > 0);
    work(&served).await;
    assert_eq!(judged(&served).await, withdrawn());
}
