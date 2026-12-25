//! An image is made for one graph in one state of it, and answers for no other.

use super::*;
use medulla_graph_core::graph::GraphCore;
use medulla_transaction::OutboxClaimBudget;

fn core_with(derived: &str) -> Arc<GraphCore> {
    let core = Arc::new(GraphCore::new());
    core.add_node(derived.to_string(), derived_properties());
    core.mark_dirty_at(1);
    core
}

/// A sweep took the core of a graph that is deleted before its turn, and another graph has the name
/// by then. Nothing is made of the old core, and the next sweep makes the image of the new graph.
// spec: MEDULLA-INCREMENTAL-VIEWS-R018.4
#[tokio::test(flavor = "current_thread")]
async fn the_core_of_a_deleted_graph_makes_no_image_for_the_next_one() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (root, root_str, backend) = shard_backend("open projection of a replaced graph");
    let graph = format!("projection-replaced-{}", std::process::id());
    let fname = medulla_kernel::persist::sanitize(&graph);
    subscribed_graphs().write().await.remove(&fname);
    let persistence: Arc<dyn PersistenceBackend> = backend.clone();
    let served = || ImageOwner::of(Some(&persistence), Some(&root_str), &graph).unwrap();

    let mut registry = medulla_core::registry::GraphRegistry::new();
    let kind = medulla_protocol_types_result_contract::support_04::GraphType::Agent;
    registry.create_graph(&graph, kind, None).unwrap();
    let mut deleted = registry.handle(&graph).unwrap();
    deleted.core = core_with("retired-derived");
    registry.delete_graph(&graph).unwrap();
    // The graph a replica holds until it takes over the one another member created.
    let mut replaced = held(&graph, &core_with("retired-derived"));
    replaced.incarnation_id = format!(
        "{}of-another-creation",
        medulla_protocol_types::mutation_batch::DURABLE_INCARNATION_PREFIX
    );
    let batch = projection_batch(&fname, 0, format!("replaced-{fname}"));
    persistence
        .commit_mutation_batch(&fname, &batch, None, 1)
        .await
        .unwrap();
    let mut own = held(&graph, &core_with("fresh-derived"));
    own.incarnation_id = served().incarnation.expect("the catalog has the graph");

    let context = ProjectionContext {
        persistence: persistence.clone(),
        persist_dir: Some(root_str.clone()),
        graphs: Vec::new(),
        clock: current_time_ms,
    };
    let mut budget =
        OutboxClaimBudget::new(CLAIM_SWEEP_LIMIT, CLAIM_LEASE_MS, current_time_ms()).unwrap();
    for old in [&deleted, &replaced] {
        assert!(!process_graph(&context, old, &mut budget).await.progressed());
        let image = super::super::read_index(served()).await;
        assert_eq!(image.unwrap_err(), NOT_PROJECTED);
    }
    assert!(process_graph(&context, &own, &mut budget)
        .await
        .progressed());
    let image = super::super::read_index(served()).await.unwrap();
    assert!(image.status_of("retired-derived").is_none());
    assert!(image.status_of("fresh-derived").is_some());
    backend.shutdown();
    let _ = std::fs::remove_dir_all(root);
}

/// The stores of a graph were replaced by an older copy and its image was not: the image followed
/// commits the graph does not have, so it is made again from the graph.
// spec: MEDULLA-INCREMENTAL-VIEWS-R018.5
#[tokio::test(flavor = "current_thread")]
async fn an_image_ahead_of_its_graph_is_made_again() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (root, root_str, backend) = shard_backend("open projection of a restored graph");
    let graph = format!("projection-restored-{}", std::process::id());
    let fname = medulla_kernel::persist::sanitize(&graph);
    subscribed_graphs().write().await.remove(&fname);
    let persistence: Arc<dyn PersistenceBackend> = backend.clone();
    let served = || ImageOwner::of(Some(&persistence), Some(&root_str), &graph).unwrap();
    let batch = projection_batch(&fname, 0, format!("restored-{fname}"));
    persistence
        .commit_mutation_batch(&fname, &batch, None, 1)
        .await
        .unwrap();
    let newer = held(&graph, &core_with("newer-derived"));
    let context = ProjectionContext {
        persistence: persistence.clone(),
        persist_dir: Some(root_str.clone()),
        graphs: Vec::new(),
        clock: current_time_ms,
    };
    let mut budget =
        OutboxClaimBudget::new(CLAIM_SWEEP_LIMIT, CLAIM_LEASE_MS, current_time_ms()).unwrap();
    assert!(process_graph(&context, &newer, &mut budget)
        .await
        .progressed());
    let image = super::super::read_index(served()).await.unwrap();
    assert_eq!(image.position.unwrap().source_graph_version, 1);

    // The process that starts on the older copy has read no image yet.
    let restored = GraphCore::from_snapshot(core_with("older-derived").snapshot(), 0).unwrap();
    checked_images().clear();
    assert!(initialize_index(served(), Arc::new(restored)).await);
    let image = super::super::read_index(served()).await.unwrap();
    assert!(image.status_of("newer-derived").is_none());
    assert!(image.status_of("older-derived").is_some());
    assert!(image.position.is_none(), "it has followed no commit yet");
    backend.shutdown();
    let _ = std::fs::remove_dir_all(root);
}
