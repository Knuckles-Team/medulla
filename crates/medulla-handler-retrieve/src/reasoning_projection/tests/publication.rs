//! The worker is faster than the publication of a commit, or the publication never comes.

use super::*;
use medulla_graph_core::graph::GraphCore;
use medulla_server_request_context::routed_write_coalescer::lock_graph;
use medulla_transaction::OutboxClaimBudget;
use std::time::Duration;

/// A graph whose only commit, one derived node, is durable and not yet shown by `core`.
struct Unpublished {
    root: PathBuf,
    backend: Arc<medulla_persistence::redb_backend::RedbBackend>,
    context: Arc<ProjectionContext>,
    graph: String,
    core: Arc<GraphCore>,
}

async fn unpublished(name: &str) -> Unpublished {
    let (root, root_str, backend) = shard_backend("open projection publication backend");
    let graph = format!("projection-{name}-{}", std::process::id());
    let fname = medulla_kernel::persist::sanitize(&graph);
    subscribed_graphs().write().await.remove(&fname);
    // The event of this write names no row, so the worker reads the graph for it.
    let write = Method::CreateNodeIfAbsent {
        node_id: "derived".to_string(),
        properties_msgpack: derived_properties(),
    };
    let batch = projection_batch_of(&fname, 0, format!("publication-{fname}"), write);
    let persistence: Arc<dyn PersistenceBackend> = backend.clone();
    persistence
        .commit_mutation_batch(&fname, &batch, None, 1)
        .await
        .expect("commit the derived node");
    let core = Arc::new(GraphCore::new());
    let context = Arc::new(ProjectionContext {
        persistence,
        persist_dir: Some(root_str),
        graphs: vec![held(&graph, &core)],
        clock: current_time_ms,
    });
    Unpublished {
        root,
        backend,
        context,
        graph,
        core,
    }
}

impl Unpublished {
    fn sweep(&self) -> tokio::task::JoinHandle<bool> {
        let (context, graph, core) = (self.context.clone(), self.graph.clone(), self.core.clone());
        let sweep = async move {
            let now = current_time_ms();
            let mut budget =
                OutboxClaimBudget::new(CLAIM_SWEEP_LIMIT, CLAIM_LEASE_MS, now).unwrap();
            process_graph(&context, &held(&graph, &core), &mut budget)
                .await
                .progressed()
        };
        // The worker runs as named work of the engine; only such work commits.
        tokio::spawn(medulla_server_api::request_scope::engine_work(
            "reasoning-projection",
            sweep,
        ))
    }

    async fn status(&self) -> Option<MaterializationStatus> {
        let index = read_index(self.context.persist_dir.as_deref(), &self.graph).await;
        index.unwrap().status_of("derived")
    }

    fn close(self) {
        self.backend.shutdown();
        let _ = std::fs::remove_dir_all(self.root);
    }
}

// spec: MEDULLA-INCREMENTAL-VIEWS-R018
#[tokio::test]
async fn an_event_waits_until_the_graph_shows_its_rows() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let case = unpublished("waits").await;
    // The writer holds the lane from its commit to its publication.
    let lane = lock_graph(&case.graph).await;
    let sweep = case.sweep();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!sweep.is_finished(), "the event is applied before its rows");
    case.core
        .add_node("derived".to_string(), derived_properties());
    case.core.mark_dirty_at(1);
    drop(lane);
    assert!(sweep.await.unwrap());
    assert!(case.status().await.is_some());
    case.close();
}

// spec: MEDULLA-INCREMENTAL-VIEWS-R018
#[tokio::test]
async fn a_publication_that_never_comes_is_made_up_for() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let case = unpublished("missed").await;
    assert!(case.sweep().await.unwrap());
    assert!(case.status().await.is_some());
    assert_eq!(case.core.version(), 1);
    assert!(case.core.get_node_properties("derived").is_some());
    case.close();
}
