//! The production read-through wiring over a durable redb backend (spec:
//! MEDULLA-DURABLE-KERNEL-R086.4), moved up with `RedbBackend` in the row-20
//! re-cut (MEDULLA-CONTRACT-R076.3): the factory lives in
//! `medulla_persistence_auxiliary_stores::read_through`, the backend it
//! reads through stays in `medulla_persistence`.

use std::sync::Arc;

use medulla_core::registry::GraphRegistry;
use medulla_kernel::persist::sanitize;
use medulla_persistence::redb_backend::RedbBackend;
use medulla_persistence_auxiliary_stores::read_through::BackendReadThroughFactory;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_server_api::api::persistence::PersistenceBackend as _;

/// The row of the graph at `index`: the store takes property maps only.
fn row(index: usize) -> Vec<u8> {
    rmp_serde::to_vec_named(&serde_json::json!({ "graph": index })).expect("a property map")
}

// spec: MEDULLA-DURABLE-KERNEL-R086.4
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn production_factory_reads_durable_rows_for_existing_and_future_graphs() {
    let _env_guard = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let directory = tempfile::tempdir().expect("temporary durable store");
    let backend = Arc::new(
        RedbBackend::open_with_shards(directory.path().to_string_lossy().into_owned(), 64, 1)
            .expect("open production backend"),
    );
    let graphs = ["__commons__", "recovered:graph", "future:graph"];
    for (index, graph) in graphs.iter().enumerate() {
        let graph_key = sanitize(graph);
        backend
            .register_graph(
                &graph_key,
                graph,
                if *graph == "__commons__" {
                    GraphType::Commons
                } else {
                    GraphType::Global
                },
            )
            .await
            .expect("register durable graph");
        backend
            .record_durable(
                &graph_key,
                &Method::AddNode {
                    node_id: "shared-node".to_owned(),
                    properties_msgpack: row(index),
                },
            )
            .await
            .expect("acknowledged durable node write");
    }

    let mut registry = GraphRegistry::new();
    registry
        .create_graph("recovered:graph", GraphType::Global, None)
        .unwrap();
    registry.set_read_through_factory(Arc::new(BackendReadThroughFactory::new(backend.clone())));
    registry
        .create_graph("future:graph", GraphType::Global, None)
        .unwrap();

    for (index, graph) in graphs.iter().enumerate() {
        let core = &registry.get(graph).expect("registered graph").core;
        let expected = row(index);
        core.add_node("shared-node".to_owned(), expected.clone());
        assert_eq!(core.evict_resident_nodes(&["shared-node".to_owned()]), 1);
        assert!(core.get_nodes_arc().is_empty());
        assert_eq!(
            core.get_node_properties("shared-node"),
            Some(expected.clone())
        );
        assert!(core.get_nodes_arc().is_empty());
        assert_eq!(
            backend
                .read_node_blocking(&sanitize(graph), "shared-node")
                .unwrap(),
            Some(expected)
        );
        assert_eq!(core.get_node_properties("absent"), None);
    }
    drop(registry);
    backend.shutdown();
}
