//! White-box tests of `medulla_graph_core::graph::snapshot`.

use std::sync::Arc;

use medulla_graph_core::graph::{GraphCore, GraphSnapshot, GRAPH_SNAPSHOT_SCHEMA_VERSION};
use medulla_graph_schema_sources::LegacyIntegrityPolicy;

/// The persisted v2 layout, written here as an old engine wrote it.
#[derive(serde::Serialize)]
struct LegacyGraphSnapshot {
    schema_version: u16,
    integrity_policy: Option<LegacyIntegrityPolicy>,
    nodes: Vec<(String, Arc<Vec<u8>>)>,
    edges: Vec<(String, String, Arc<Vec<u8>>)>,
    ledger: Vec<String>,
    semantic_store: medulla_semantic_index::semantic::SemanticStore,
}

mod schema_migration_tests {
    use super::*;

    #[cfg(feature = "ann")]
    const V2_SNAPSHOT_GOLDEN: &str = "86ae736368656d615f76657273696f6e02b0696e746567726974795f706f6c69637981aa7368617065735f74746cd92b407072656669782073683a203c687474703a2f2f7777772e77332e6f72672f6e732f736861636c233e202ea56e6f6465739192a16e93010203a5656467657390a66c656467657291a56576656e74ae73656d616e7469635f73746f726584a364696d00a369647390a46461746190a57370616365c0";
    #[cfg(not(feature = "ann"))]
    const V2_SNAPSHOT_GOLDEN: &str = "86ae736368656d615f76657273696f6e02b0696e746567726974795f706f6c69637981aa7368617065735f74746cd92b407072656669782073683a203c687474703a2f2f7777772e77332e6f72672f6e732f736861636c233e202ea56e6f6465739192a16e93010203a5656467657390a66c656467657291a56576656e74ae73656d616e7469635f73746f726582aa656d62656464696e677380a57370616365c0";

    #[test]
    fn legacy_v2_snapshot_lifts_policy_into_operator_source() {
        let legacy = LegacyGraphSnapshot {
            schema_version: 2,
            integrity_policy: Some(LegacyIntegrityPolicy {
                shapes_ttl: "@prefix sh: <http://www.w3.org/ns/shacl#> .".to_string(),
            }),
            nodes: vec![("n".to_string(), Arc::new(vec![1, 2, 3]))],
            edges: Vec::new(),
            ledger: vec!["event".to_string()],
            semantic_store: medulla_semantic_index::semantic::SemanticStore::new(),
        };
        let bytes = hex::decode(V2_SNAPSHOT_GOLDEN).unwrap();
        assert_eq!(rmp_serde::to_vec_named(&legacy).unwrap(), bytes);
        let decoded: GraphSnapshot = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(decoded.schema_version, GRAPH_SNAPSHOT_SCHEMA_VERSION);
        assert!(decoded
            .schema_sources
            .dynamic
            .contains_key(medulla_graph_schema_sources::OPERATOR_SOURCE_ID));
        assert!(!decoded.schema_sources.core.is_empty());
        assert_eq!(decoded.nodes[0].0, "n");
    }

    #[test]
    fn current_snapshot_restart_preserves_dynamic_sources_and_core_identity() {
        let original = GraphCore::new();
        let mut sources = (*original.schema_sources()).clone();
        sources
            .attach_dynamic(
                "admin:restart".to_string(),
                medulla_graph_schema_sources::GraphSchemaSource::new(
                    medulla_graph_schema_sources::SchemaSourceOrigin::Admin {
                        name: "restart".to_string(),
                    },
                    None,
                    Some(Arc::from("@prefix owl: <http://www.w3.org/2002/07/owl#> .")),
                    0,
                )
                .unwrap(),
            )
            .unwrap();
        original.install_schema_sources(Arc::new(sources));

        let bytes = original.to_msgpack().unwrap();
        let restored = GraphCore::new();
        restored.from_msgpack(&bytes).unwrap();
        assert_eq!(restored.schema_sources(), original.schema_sources());
        restored.schema_sources().validate().unwrap();
    }

    #[test]
    fn invalid_snapshot_schema_source_is_an_atomic_noop() {
        let live = GraphCore::new();
        let before = live.schema_sources();
        let mut snapshot = live.snapshot();
        let mut sources = (*snapshot.schema_sources).clone();
        let mut forged = medulla_graph_schema_sources::GraphSchemaSource::new(
            medulla_graph_schema_sources::SchemaSourceOrigin::Admin {
                name: "forged".to_string(),
            },
            Some(Arc::from("@prefix sh: <http://www.w3.org/ns/shacl#> .")),
            None,
            0,
        )
        .unwrap();
        forged.shapes_sha256 = Some(medulla_method_contract::contract::Digest256::sha256(
            b"different",
        ));
        sources.dynamic.insert("admin:forged".to_string(), forged);
        snapshot.schema_sources = Arc::new(sources);

        assert!(live.replace_snapshot(snapshot).is_err());
        assert_eq!(live.schema_sources(), before);
    }

    #[test]
    fn oversized_v2_policy_is_a_typed_decode_error_not_a_panic() {
        let legacy = LegacyGraphSnapshot {
            schema_version: 2,
            integrity_policy: Some(LegacyIntegrityPolicy {
                shapes_ttl: "x".repeat(
                    medulla_catalog_schema_types::graph_schema::MAX_SCHEMA_DOCUMENT_BYTES + 1,
                ),
            }),
            nodes: Vec::new(),
            edges: Vec::new(),
            ledger: Vec::new(),
            semantic_store: medulla_semantic_index::semantic::SemanticStore::new(),
        };
        let bytes = rmp_serde::to_vec_named(&legacy).unwrap();
        assert!(rmp_serde::from_slice::<GraphSnapshot>(&bytes).is_err());
    }
}
