//! Layer: tests.
//! medulla-server-served-query-tests: The served tests of single queries: explanations, datasets, counts, opening waits and leases.
//! Budget: 15,000 lines of Rust.

#![recursion_limit = "256"]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg(test)]

/// Holds the modules of `split_tests`.
pub mod split_tests {
    /// The module `split_tests::build_slot_lease_served_tests`.
    #[cfg(all(
        test,
        unix,
        feature = "redb",
        feature = "blob",
        feature = "shacl",
        feature = "security"
    ))]
    #[allow(missing_docs)]
    pub mod build_slot_lease_served_tests;
    /// The module `split_tests::code_explanation_served_tests`.
    #[cfg(all(
        test,
        unix,
        feature = "redb",
        feature = "blob",
        feature = "shacl",
        feature = "security"
    ))]
    #[allow(missing_docs)]
    pub mod code_explanation_served_tests;
    /// The module `split_tests::design_read_served_tests`.
    #[cfg(all(
        test,
        unix,
        feature = "redb",
        feature = "blob",
        feature = "shacl",
        feature = "security"
    ))]
    #[allow(missing_docs)]
    pub mod design_read_served_tests;
    /// The module `split_tests::finance_performance_served_tests`.
    #[cfg(all(
        test,
        unix,
        feature = "finance",
        feature = "redb",
        feature = "blob",
        feature = "shacl",
        feature = "security"
    ))]
    #[allow(missing_docs)]
    pub mod finance_performance_served_tests;
    /// MEDULLA-CONTRACT-R076.3: stored_query_workspace_tests and tenant_separation_tests
    /// moved to medulla-server-served-observability-tests's split_tests; only main's new
    /// node_count_by_source_tests stays declared here.
    #[allow(missing_docs)]
    pub mod node_count_by_source_tests;
    /// The module `split_tests::opening_wait_served_tests`.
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
    #[allow(missing_docs)]
    pub mod opening_wait_served_tests;
    /// The module `split_tests::rdf_stage_served_tests`.
    #[cfg(all(
        test,
        unix,
        feature = "redb",
        feature = "security",
        feature = "sparql-http"
    ))]
    #[allow(missing_docs)]
    pub mod rdf_stage_served_tests;
    /// The module `split_tests::sparql_dataset_served_tests`.
    #[cfg(all(test, feature = "sparql", feature = "security", feature = "shacl"))]
    #[allow(missing_docs)]
    pub mod sparql_dataset_served_tests;
}

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
use medulla_test_ambient_auth as _;
