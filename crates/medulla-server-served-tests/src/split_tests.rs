//! Modules moved here from `medulla_server::split_tests` (hard cutover, no re-exports).

#[cfg(all(
    test,
    unix,
    feature = "redb",
    feature = "blob",
    feature = "shacl",
    feature = "security"
))]
mod build_slot_lease_served_tests;
#[cfg(all(test, feature = "query"))]
mod business_ops_served_tests;
#[cfg(all(test, feature = "datascience", feature = "query"))]
mod clustering_kernel;
#[cfg(all(
    test,
    unix,
    feature = "redb",
    feature = "blob",
    feature = "shacl",
    feature = "security"
))]
mod code_explanation_served_tests;
#[cfg(all(
    test,
    unix,
    feature = "redb",
    feature = "blob",
    feature = "shacl",
    feature = "security"
))]
mod design_read_served_tests;
#[cfg(all(
    test,
    unix,
    feature = "finance",
    feature = "redb",
    feature = "blob",
    feature = "shacl",
    feature = "security"
))]
mod finance_performance_served_tests;
#[cfg(all(test, feature = "query", feature = "streaming"))]
mod incremental_views;
#[cfg(all(test, feature = "query"))]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
mod medulla_wire_wire_tests;
#[cfg(all(
    test,
    unix,
    feature = "redb",
    feature = "security",
    feature = "sparql-http"
))]
mod rdf_stage_served_tests;
#[cfg(all(test, feature = "sparql", feature = "security", feature = "shacl"))]
mod sparql_dataset_served_tests;
// MEDULLA-CONTRACT-R076.3: stored_query_workspace_tests and tenant_separation_tests
// moved to medulla-server-served-observability-tests's split_tests; only main's new
// node_count_by_source_tests stays declared here.
mod node_count_by_source_tests;
#[cfg(all(
    test,
    unix,
    feature = "redb",
    feature = "blob",
    feature = "query",
    feature = "shacl",
    feature = "security",
    feature = "sparql-http"
))]
mod opening_wait_served_tests;
#[cfg(all(
    test,
    unix,
    feature = "redb",
    feature = "blob",
    feature = "query",
    feature = "shacl",
    feature = "security",
    feature = "sparql-http"
))]
mod whole_graph_eviction_served_tests;
#[cfg(test)]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
#[cfg(feature = "query")]
mod wired_edge_index;
