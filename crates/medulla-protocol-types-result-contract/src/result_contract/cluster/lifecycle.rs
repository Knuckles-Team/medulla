//! Graph lifecycle and service health result bodies of the `cluster` domain.

use serde::{Deserialize, Serialize};

// MEDULLA-CONTRACT-R076.3 row 8: the support types moved into this crate.
use crate::support_04::GraphType;

/// `CreateGraph`: the created graph's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GraphCreated {
    pub created: String,
}

/// `DeleteGraph`: the deleted graph's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GraphDeleted {
    pub deleted: String,
}

/// How much of a graph incarnation is materialized in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum MaterializationPhase {
    CatalogOnly,
    Partial,
    Complete,
    Failed,
}

/// Row offsets a partial materialization has reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct MaterializationCursor {
    pub node_offset: u64,
    pub edge_offset: u64,
}

/// Source rows a maintained index covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IndexCompleteness {
    pub nodes: u64,
    pub edges: u64,
    pub complete: bool,
}

/// One server-maintained index of a listed graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IndexManifestListing {
    /// `label`, `property`, `ontology`, `vector`, `text`, ...
    pub kind: String,
    pub source_snapshot_version: u64,
    pub build_version: u32,
    pub completeness_cursor: IndexCompleteness,
    /// `building`, `valid`, `stale` or `failed`.
    pub validity: String,
}

/// One graph the caller may read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GraphListing {
    pub name: String,
    #[serde(rename = "type")]
    pub graph_type: GraphType,
    pub materialization: Option<MaterializationPhase>,
    pub source_snapshot_version: Option<u64>,
    pub completeness_cursor: Option<MaterializationCursor>,
    pub valid: bool,
    pub index_manifests: Vec<IndexManifestListing>,
}

/// Graph materialization counts reported by `Health`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GraphLifecycleHealth {
    pub catalog_graphs: u64,
    pub resident_graphs: u64,
    pub complete_graphs: u64,
    pub partial_graphs: u64,
    pub failed_graphs: u64,
    pub all_resident_materializations_valid: bool,
}

use medulla_types_contract::readiness_report::ReadinessReport;

/// `Health`: liveness plus the served-operation set clients negotiate against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct HealthReport {
    pub uptime_s: u64,
    pub mem_bytes: u64,
    pub version: String,
    /// The cargo profile this engine binary was built with: `release` or
    /// `debug`. A latency budget a spec row states for the release profile is
    /// asserted only against a `release` engine.
    pub build_profile: String,
    pub graph_lifecycle: GraphLifecycleHealth,
    pub ops: Vec<String>,
    /// Readiness and blockers (MEDULLA-OBSERVE-R007.2); absent from an engine that predates it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readiness: Option<ReadinessReport>,
    /// The open graphs the caller may read whose vectors nobody declared: the first vector set
    /// their length (MEDULLA-FEDERATED-QUERY-R039.1.8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undeclared_vector_graphs: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-CONTRACT-R062.3
    #[test]
    fn health_report_has_no_status_field() {
        let report = HealthReport {
            uptime_s: 1,
            mem_bytes: 2,
            version: "0.0.0".to_string(),
            build_profile: "debug".to_string(),
            graph_lifecycle: GraphLifecycleHealth {
                catalog_graphs: 0,
                resident_graphs: 0,
                complete_graphs: 0,
                partial_graphs: 0,
                failed_graphs: 0,
                all_resident_materializations_valid: true,
            },
            ops: Vec::new(),
            readiness: None,
            undeclared_vector_graphs: Vec::new(),
        };
        let value = serde_json::to_value(&report).unwrap();
        assert!(value.get("status").is_none(), "{value}");
        assert!(
            value.get("readiness").is_none(),
            "an absent readiness is omitted: {value}"
        );
        assert!(value.get("version").is_some());
    }
}
