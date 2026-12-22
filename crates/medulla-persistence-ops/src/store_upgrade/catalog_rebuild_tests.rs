//! A start without a usable tenant catalog, and the command that writes it again.

use std::path::Path;
use std::sync::Arc;

use medulla_persistence::redb_backend::RedbBackend;
use medulla_persistence_shardops::catalog_rebuild::{open_for_start, GraphPlaces, CATALOG_FILE};
use medulla_persistence_shardops::shard_layout::shard_index;
use medulla_persistence_shardops::tenant_catalog::TenantCatalog;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_server_api::api::persistence::PersistenceBackend;

use super::tests::data_dir;
use super::{catalog_rebuild, inspect, ApplyOptions, CatalogRebuildOptions, Report, EXIT_FAILED};

const SHARDS: usize = 4;
const GRAPH: &str = "moved-graph";

async fn write_graph(backend: &RedbBackend, nodes: &[&str]) {
    backend
        .register_graph(GRAPH, GRAPH, GraphType::Global)
        .await
        .unwrap();
    for node in nodes {
        backend
            .record_durable(
                GRAPH,
                &Method::AddNode {
                    node_id: node.to_string(),
                    properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({})).unwrap(),
                },
            )
            .await
            .unwrap();
    }
}

fn directory(dir: &Path) -> String {
    dir.to_str().unwrap().to_string()
}

/// A stopped engine's directory in which one graph of two nodes was moved off its hash
/// shard. Returns the shard it lies on.
async fn moved_graph(dir: &Path) -> u32 {
    let target = (shard_index(GRAPH, SHARDS) as u32 + 1) % SHARDS as u32;
    let catalog = Arc::new(TenantCatalog::open(&directory(dir)).unwrap());
    let backend = RedbBackend::open_with_shards(directory(dir), 64, SHARDS)
        .unwrap()
        .with_catalog(catalog);
    write_graph(&backend, &["a", "b"]).await;
    let report = backend.reshard_graph(GRAPH, target).await.unwrap();
    assert!(!report.no_op);
    backend.close().unwrap();
    target
}

fn damage_catalog(dir: &Path) {
    std::fs::write(dir.join(CATALOG_FILE), b"not a store").unwrap();
}

fn refusal(dir: &Path) -> String {
    RedbBackend::open(directory(dir), 64)
        .err()
        .expect("the start must be refused")
}

/// The nodes the engine finds in the graph after an ordinary start.
fn served_nodes(dir: &Path) -> usize {
    let backend = RedbBackend::open(directory(dir), 64).unwrap();
    let nodes = backend
        .read_graph_dump_blocking(GRAPH)
        .unwrap()
        .map_or(0, |dump| dump.nodes.len());
    backend.close().unwrap();
    nodes
}

fn rebuild(dir: &Path, graph_on: &[(String, u32)], confirm: bool) -> Report {
    let options = CatalogRebuildOptions {
        graph_on: graph_on.to_vec(),
        confirm,
    };
    catalog_rebuild(dir, &options)
}

/// The bytes of every store file, by name.
fn stores(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".redb"))
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            (name, std::fs::read(entry.path()).unwrap())
        })
        .collect();
    files.sort();
    files
}

fn shard_files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files = stores(dir);
    files.retain(|(name, _)| name.starts_with("graph-"));
    files
}

// spec: MEDULLA-DURABLE-KERNEL-R007.2
#[tokio::test]
async fn a_damaged_catalog_refuses_the_start_and_the_named_command_repairs_it() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let dir = data_dir();
    let target = moved_graph(dir.path()).await;
    assert_eq!(served_nodes(dir.path()), 2);
    damage_catalog(dir.path());

    let refused = refusal(dir.path());
    assert!(
        refused.starts_with("TENANT_CATALOG_UNUSABLE: "),
        "{refused}"
    );
    let command = format!(
        "medulla-server store-upgrade catalog-rebuild {}",
        dir.path().display()
    );
    assert!(refused.contains(&command), "{refused}");

    // The other offline command still reads the directory, and names the damaged file.
    let inspected = inspect(dir.path(), &ApplyOptions::default());
    assert!(inspected
        .stores
        .iter()
        .any(|store| store.file == "graph-0.redb"));
    assert!(inspected.render().contains(CATALOG_FILE));

    let before = stores(dir.path());
    let planned = rebuild(dir.path(), &[], false);
    assert_eq!((planned.outcome, planned.exit_code), ("rebuild_planned", 0));
    assert!(planned
        .render()
        .contains(&format!("{GRAPH} on shard {target}")));
    assert!(
        before == stores(dir.path()),
        "the plan changes no store file"
    );

    let shards = shard_files(dir.path());
    let written = rebuild(dir.path(), &[], true);
    assert_eq!((written.outcome, written.exit_code), ("rebuilt", 0));
    assert!(
        shards == shard_files(dir.path()),
        "the shard files are only read"
    );
    assert_eq!(
        std::fs::read(dir.path().join("catalog.redb.unusable-1")).unwrap(),
        b"not a store"
    );
    assert_eq!(served_nodes(dir.path()), 2);

    let again = rebuild(dir.path(), &[], true);
    assert_eq!((again.outcome, again.exit_code), ("nothing_to_do", 0));
}

// spec: MEDULLA-DURABLE-KERNEL-R007.2
#[tokio::test]
async fn a_missing_catalog_refuses_the_start_only_when_a_graph_was_moved() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let unmoved = data_dir();
    let backend = RedbBackend::open_with_shards(directory(unmoved.path()), 64, SHARDS).unwrap();
    write_graph(&backend, &["a"]).await;
    backend.close().unwrap();
    assert_eq!(served_nodes(unmoved.path()), 1);
    assert!(!unmoved.path().join(CATALOG_FILE).exists());

    let dir = data_dir();
    moved_graph(dir.path()).await;
    std::fs::remove_file(dir.path().join(CATALOG_FILE)).unwrap();
    assert!(refusal(dir.path()).contains("is missing"));

    // An empty catalog, as an interrupted rebuild leaves it, says as little as none.
    drop(TenantCatalog::open(&directory(dir.path())).unwrap());
    assert!(refusal(dir.path()).contains("holds no placement"));

    assert_eq!(rebuild(dir.path(), &[], true).outcome, "rebuilt");
    assert_eq!(served_nodes(dir.path()), 2);
}

// spec: MEDULLA-DURABLE-KERNEL-R007.2
#[tokio::test]
async fn a_graph_on_two_shards_is_rebuilt_only_by_the_operators_choice() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let dir = data_dir();
    let target = moved_graph(dir.path()).await;
    std::fs::remove_file(dir.path().join(CATALOG_FILE)).unwrap();
    // Without a catalog the hash routes this write to the shard the graph has left.
    let backend = RedbBackend::open_with_shards(directory(dir.path()), 64, SHARDS).unwrap();
    write_graph(&backend, &["stray"]).await;
    backend.close().unwrap();

    let before = stores(dir.path());
    let hash_shard = shard_index(GRAPH, SHARDS) as u32;
    for confirm in [false, true] {
        let refused = rebuild(dir.path(), &[], confirm);
        assert_eq!(refused.exit_code, EXIT_FAILED);
        let error = refused.error.unwrap();
        assert!(error.starts_with("TENANT_CATALOG_AMBIGUOUS: "), "{error}");
        assert!(
            error.contains(&format!("shard {target} with 2 node(s)")),
            "{error}"
        );
        assert!(
            error.contains(&format!("shard {hash_shard} with 1 node(s)")),
            "{error}"
        );
    }
    let elsewhere = (target + 1) % SHARDS as u32;
    let wrong = rebuild(dir.path(), &[(GRAPH.to_string(), elsewhere)], true);
    assert_eq!(wrong.exit_code, EXIT_FAILED);
    assert!(before == stores(dir.path()), "a refusal writes nothing");

    let chosen = rebuild(dir.path(), &[(GRAPH.to_string(), target)], true);
    assert_eq!(chosen.outcome, "rebuilt", "{:?}", chosen.error);
    assert_eq!(served_nodes(dir.path()), 2);
}

// spec: MEDULLA-DURABLE-KERNEL-R007.2
#[tokio::test]
async fn a_running_engine_refuses_the_rebuild() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let dir = data_dir();
    moved_graph(dir.path()).await;
    damage_catalog(dir.path());
    let _engine = medulla_core_lifecycle::persist_lock::acquire(&directory(dir.path())).unwrap();
    for confirm in [false, true] {
        assert_eq!(rebuild(dir.path(), &[], confirm).exit_code, EXIT_FAILED);
    }
    assert_eq!(
        std::fs::read(dir.path().join(CATALOG_FILE)).unwrap(),
        b"not a store"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R007.2
#[test]
fn a_catalog_that_is_held_or_forbidden_is_not_called_unusable() {
    let dir = data_dir();
    let path = dir.path().join(CATALOG_FILE);
    let start = || {
        open_for_start(dir.path(), false, &GraphPlaces::default(), SHARDS)
            .err()
            .unwrap()
    };

    // No user, also not root, can open a directory for writing.
    std::fs::create_dir(&path).unwrap();
    let forbidden = start();
    assert!(
        forbidden.starts_with("TENANT_CATALOG_NOT_ACCESSIBLE: "),
        "{forbidden}"
    );
    std::fs::remove_dir(&path).unwrap();

    let holder = std::fs::File::create(&path).unwrap();
    holder.try_lock().unwrap();
    let held = start();
    assert!(held.starts_with("TENANT_CATALOG_IN_USE: "), "{held}");
    for refusal in [forbidden, held] {
        assert!(!refusal.contains("catalog-rebuild"), "{refusal}");
    }
}
