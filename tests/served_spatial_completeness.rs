//! A served `Op::SpatialScan` reads the kept spatial index of its graph and no other: without a
//! complete one the question is refused (MEDULLA-FEDERATED-QUERY-R769.2). That a geometry counts
//! under both of its keys is proved in `served_query_completeness.rs`.
//!
//! Module-gated on `query` + `geo`; runs under `--features full`.
#![cfg(all(feature = "query", feature = "geo"))]

use crate::common;
use crate::test_support;

use std::sync::Arc;

use serde_json::json;

use medulla_core::registry::{GraphMaterial, GraphMaterializer, GraphRegistry};
use medulla_exec_incremental::exec::SpatialSource;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_query_types::wire::{Op, Plan};
use medulla_server_router::dispatch::request_boundary::dispatch;

const SECRET: &str = "served-spatial-completeness-secret";

fn state() -> test_support::SharedState {
    test_support::durable_state(SECRET, common::current_isolation())
}

/// Recovery installs the server index factory AFTER durable graph material has
/// already been replayed into each `GraphCore`. The newly registered spatial
/// index must therefore backfill those existing nodes before it reports itself
/// available; registration alone must never publish an empty index.
#[tokio::test]
async fn recovered_nodes_are_backfilled_before_spatial_index_is_available() {
    let state = state();
    for (id, point) in [("inside", "POINT (1 1)"), ("outside", "POINT (20 20)")] {
        let resp = Box::pin(dispatch(
            &state,
            test_support::commons_request(
                SECRET,
                if id == "inside" { 10 } else { 11 },
                Method::AddNode {
                    node_id: id.to_string(),
                    properties_msgpack: test_support::json_bytes(
                        json!({ "type": "City", "geometry": point }),
                    ),
                },
            ),
        ))
        .await;
        assert!(resp.error.is_none(), "AddNode {id}: {:?}", resp.error);
    }

    let plan = Plan::new(vec![Op::SpatialScan {
        layer: "City".into(),
        bbox: [0.0, 0.0, 10.0, 10.0],
    }]);
    let refused = test_support::unified_query(&state, SECRET, 12, plan.clone()).await;
    let refused = format!("{:?} {:?}", refused.error, refused.error_detail);
    assert!(refused.contains("INDEX_NOT_READY"), "{refused}");

    let core = state
        .read()
        .await
        .registry
        .get("__commons__")
        .expect("commons graph")
        .core
        .clone();
    let served = medulla_h_retrieve::secondary_indexes::ServedSpatialIndex::new(core);
    assert!(
        served.query_bbox("City", [0.0, 0.0, 10.0, 10.0]).is_err(),
        "no registered index before recovery wiring"
    );

    state.write().await.registry.set_secondary_index_factory(
        medulla_h_retrieve::secondary_indexes::ServerIndexFactory::new().into_arc(),
    );
    assert!(
        served.query_bbox("City", [0.0, 0.0, 10.0, 10.0]).is_ok(),
        "factory installation must backfill before publishing availability"
    );

    let indexed_rows =
        test_support::raw_rows(&test_support::unified_query(&state, SECRET, 13, plan).await);
    assert_eq!(indexed_rows.len(), 1);
    assert_eq!(indexed_rows[0].0, "inside");
}

struct StaticMaterializer {
    graph: String,
    material: GraphMaterial,
}

impl GraphMaterializer for StaticMaterializer {
    fn materialize(&self, graph_name: &str) -> Option<GraphMaterial> {
        (graph_name == self.graph).then(|| self.material.clone())
    }
}

/// A paged lazy-open registers its spatial index after page one so live writes
/// can be observed, but the index must remain unavailable while its source graph
/// is partial. Consuming the final page performs one complete backfill and only
/// then enables pushdown.
#[test]
fn paged_lazy_open_advertises_spatial_only_after_final_page_backfill() {
    let name = "tenant:spatial-paged";
    let nodes = vec![
        (
            "a".to_string(),
            test_support::json_bytes(json!({ "type": "City", "geometry": "POINT (1 1)" })),
        ),
        (
            "b".to_string(),
            test_support::json_bytes(json!({ "type": "City", "geometry": "POINT (2 2)" })),
        ),
        (
            "c".to_string(),
            test_support::json_bytes(json!({ "type": "City", "geometry": "POINT (30 30)" })),
        ),
    ];
    let mut registry = GraphRegistry::new();
    registry.register_catalog_only(name, GraphType::Agent, None);
    registry.set_materializer(Arc::new(StaticMaterializer {
        graph: name.to_string(),
        material: GraphMaterial {
            nodes,
            edges: Vec::new(),
            semantic: Vec::new(),
            ..GraphMaterial::default()
        },
    }));
    registry.set_secondary_index_factory(
        medulla_h_retrieve::secondary_indexes::ServerIndexFactory::new().into_arc(),
    );

    let outcome = registry.open_lazy_paged(name, 1);
    let mut cursor = outcome.cursor.expect("more than one material page");
    let core = registry
        .get_in_any_phase(name)
        .expect("resident after page one")
        .core
        .clone();
    let served = medulla_h_retrieve::secondary_indexes::ServedSpatialIndex::new(core.clone());
    assert!(
        registry.get(name).is_none(),
        "no answer is made from a graph that misses rows"
    );
    let partial = registry.materialization_manifest(name).unwrap();
    assert!(!partial.valid());
    assert!(core
        .indexes()
        .server_manifests()
        .iter()
        .all(|(_, manifest)| {
            manifest.validity == medulla_graph_core::index::IndexValidity::Building
                && !manifest.completeness.complete
        }));
    assert!(
        served.query_bbox("City", [0.0, 0.0, 10.0, 10.0]).is_err(),
        "a one-page partial index must keep planner pushdown disabled"
    );

    while let Some(next) = registry.page_in(name, cursor, 1) {
        cursor = next;
    }

    assert!(
        served.query_bbox("City", [0.0, 0.0, 10.0, 10.0]).is_ok(),
        "the final page must complete backfill before publishing the index"
    );
    let complete = registry.materialization_manifest(name).unwrap();
    assert!(complete.valid());
    assert!(core
        .indexes()
        .server_manifests()
        .iter()
        .all(|(_, manifest)| {
            manifest.validity == medulla_graph_core::index::IndexValidity::Valid
                && manifest.completeness.complete
                && manifest.covers_source(
                    core.version(),
                    core.node_count() as u64,
                    core.edge_count() as u64,
                )
        }));
    let mut hits = served.query_bbox("City", [0.0, 0.0, 10.0, 10.0]).unwrap();
    hits.sort();
    assert_eq!(hits, vec!["a".to_string(), "b".to_string()]);
}
