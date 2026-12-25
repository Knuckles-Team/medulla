//! Modules moved here from `medulla-server-served-tests` (hard cutover, no re-exports).

#[cfg(all(
    test,
    unix,
    feature = "redb",
    feature = "blob",
    feature = "shacl",
    feature = "security"
))]
mod agent_run_served_tests;
#[cfg(all(
    test,
    unix,
    feature = "query",
    feature = "redb",
    feature = "ann-redb",
    feature = "blob",
    feature = "shacl",
    feature = "security"
))]
mod bookmark_right_tests;
#[cfg(all(
    test,
    unix,
    feature = "query",
    feature = "redb",
    feature = "ann-redb",
    feature = "blob",
    feature = "shacl",
    feature = "security"
))]
mod bookmark_served_tests;
mod cluster_hierarchy_served_tests;
#[cfg(all(
    test,
    unix,
    feature = "redb",
    feature = "blob",
    feature = "shacl",
    feature = "security"
))]
mod deploy_record_served_tests;
mod graph_algorithm_scope_tests;
mod harness_edit_served_tests;
#[cfg(all(
    test,
    unix,
    feature = "redb",
    feature = "blob",
    feature = "shacl",
    feature = "security"
))]
mod ingest_materialize_service_level_tests;
#[cfg(all(test, feature = "promql"))]
mod medulla_server_obs_telemetry_snapshot_tests;
mod neighborhood_tests;
#[cfg(all(test, unix, feature = "redb", feature = "security"))]
mod observability;
#[cfg(all(
    test,
    unix,
    feature = "redb",
    feature = "blob",
    feature = "shacl",
    feature = "security",
    feature = "query"
))]
mod stored_query_workspace_tests;
mod tenant_separation_tests;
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
