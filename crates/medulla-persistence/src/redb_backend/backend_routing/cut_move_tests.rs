use super::*;
use medulla_persistence_shardops::online_reshard::bulk_copy;
use medulla_persistence_shardops::tenant_catalog::TenantCatalog;
use medulla_protocol_types::mutation_batch::VersionExpectation;
use medulla_store_apply::redb_store::mutation_fixtures;

const GRAPH: &str = "graph-a";

/// A write of one new node that expects the version the store has now.
async fn write(backend: &RedbBackend, name: &str) -> Result<bool, String> {
    let version = backend
        .read_mutation_graph_version(GRAPH)
        .await?
        .expect("the store has a version");
    let mut batch = mutation_fixtures::batch(name, name);
    batch.version_expectation = VersionExpectation::Graph(version);
    batch.operations.truncate(1);
    batch.operations[0].method = mutation_fixtures::node(name, 1);
    batch.reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
        [1_u8; 32],
    ))?;
    backend
        .commit_mutation_batch(GRAPH, &batch, None, 1)
        .await
        .map(|commit| commit.replayed)
}

fn nodes(backend: &RedbBackend) -> Vec<String> {
    let dump = backend.read_graph_dump_blocking(GRAPH).unwrap().unwrap();
    let mut ids: Vec<_> = dump.nodes.into_iter().map(|(id, _)| id).collect();
    ids.sort();
    ids
}

/// A move that was cut off between its route change and its last step locks the graph. The same move
/// again finishes it, after a restart too, and a further repeat changes nothing.
// spec: MEDULLA-DURABLE-KERNEL-R862.10.2
#[tokio::test(flavor = "multi_thread")]
async fn a_repeated_move_finishes_one_that_was_cut_after_its_route_change() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let dir = tempfile::tempdir().expect("directory");
    let path = dir.path().to_string_lossy().to_string();
    let open = || {
        RedbBackend::open_with_shards(path.clone(), 64, 3)
            .expect("open")
            .with_catalog(Arc::new(TenantCatalog::open(&path).expect("catalog")))
    };
    let backend = open();
    backend
        .register_graph(
            GRAPH,
            GRAPH,
            medulla_protocol_types_result_contract::support_04::GraphType::Global,
        )
        .await
        .expect("register");
    assert!(!write(&backend, "before").await.expect("write"));
    let source = backend.catalog().unwrap().resolve_shard(GRAPH, 3);
    let target = (source + 1) % 3;

    // The steps of a move up to and with its route change.
    {
        let from = backend.shards[source].shard.upgrade().unwrap();
        let to = backend.shards[target].shard.upgrade().unwrap();
        let endpoints = ReshardEndpoints {
            source: from.as_ref(),
            source_channel: &WriterChannel(&backend.shards[source].tx),
            source_index: source,
            destination: to.as_ref(),
            destination_channel: &WriterChannel(&backend.shards[target].tx),
            destination_index: target,
        };
        tokio::task::block_in_place(|| bulk_copy(&endpoints, GRAPH)).expect("copy");
    }
    backend
        .catalog()
        .unwrap()
        .assign(GRAPH, target as u32, None)
        .expect("route");
    assert_eq!(backend.close(), Ok(()));
    drop(backend);

    let backend = open();
    let refused = write(&backend, "during").await.unwrap_err();
    assert!(refused.contains("STALE_FENCE"), "{refused}");
    assert_eq!(nodes(&backend), ["before"], "reads go on");

    let report = backend.reshard_graph(GRAPH, target as u32).await.unwrap();
    assert!(!report.no_op, "{report:?}");
    assert_eq!((report.from_shard, report.to_shard), (source, target));
    let again = write(&backend, "before").await.expect("repeat");
    assert!(again, "the record of the finished request came along");
    assert!(!write(&backend, "after").await.expect("a write works again"));

    let version = backend.read_mutation_graph_version(GRAPH).await.unwrap();
    let report = backend.reshard_graph(GRAPH, target as u32).await.unwrap();
    assert!(report.no_op, "{report:?}");
    assert_eq!(
        backend.read_mutation_graph_version(GRAPH).await.unwrap(),
        version
    );
    assert_eq!(nodes(&backend), ["after", "before"]);
    let left = backend.shards[source].shard.upgrade().unwrap();
    let identity = medulla_store::redb_store::shard::graph_scope_identity(GRAPH).unwrap();
    assert!(!left.kernel().scope_binding_exists(&identity).unwrap());
    drop(left);
    assert_eq!(backend.close(), Ok(()));
}
