//! Layer: tests.
//! medulla-handler-admin-tests: the served tests of the admin handlers (connector packs, component content,
//! package validation, seed imports) over the `medulla-handler-admin` crate.
//!
//! Every module is a test module: the crate is empty outside the test build. It is a dev-dependency only and
//! turns on the admin `test-support` feature for its own test build (MEDULLA-CONTRACT-R077.3).

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg(test)]

#[cfg(all(feature = "redb", feature = "blob"))]
mod component_content_tests;
#[cfg(feature = "redb")]
mod package_validation_tests;
#[cfg(all(feature = "rdf", feature = "shacl"))]
mod seed_tests;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
use medulla_test_ambient_auth as _;

/// What stays here of `connector_pack_served`.
#[cfg(all(feature = "redb", feature = "blob"))]
mod connector_pack_served {
    mod admin;
    #[cfg(all(feature = "jobs", feature = "security", feature = "shacl"))]
    mod agent_library_projection;
    #[cfg(all(
        feature = "jobs",
        feature = "owl",
        feature = "shacl",
        feature = "sparql"
    ))]
    mod catalog;
    #[cfg(all(
        feature = "jobs",
        feature = "owl",
        feature = "query",
        feature = "shacl",
        feature = "sparql"
    ))]
    mod catalog_readers;
    #[cfg(all(
        feature = "jobs",
        feature = "owl",
        feature = "query",
        feature = "shacl",
        feature = "sparql"
    ))]
    mod catalog_sql;
    mod check_before_lock;
    mod concept_lineage;
    mod content_model;
    mod contract;
    mod embedding_set;
    mod external_schema;
    #[cfg(all(
        feature = "jobs",
        feature = "owl",
        feature = "shacl",
        feature = "sparql"
    ))]
    mod fleet_pages;
    #[cfg(all(
        feature = "jobs",
        feature = "owl",
        feature = "shacl",
        feature = "sparql"
    ))]
    mod large_pack;
    mod model_input_capabilities;
    #[cfg(all(feature = "owl", feature = "shacl"))]
    mod ontology;
    #[cfg(all(feature = "owl", feature = "shacl"))]
    mod orphan_policy;
    #[cfg(feature = "shacl")]
    mod outbox;
    #[cfg(all(
        feature = "jobs",
        feature = "owl",
        feature = "shacl",
        feature = "sparql"
    ))]
    mod overview;
    mod previous_release;
    mod scale;
    mod schema_in_body;
    mod self_served_catalog;
    #[cfg(all(feature = "owl", feature = "shacl"))]
    mod skill_package_render;
    mod sql_columns;
    mod storage_acceptance;
    #[cfg(all(feature = "owl", feature = "shacl"))]
    mod surface_tests;
    #[cfg(all(
        feature = "jobs",
        feature = "owl",
        feature = "shacl",
        feature = "sparql"
    ))]
    mod templates;
    #[cfg(all(feature = "jobs", feature = "security", feature = "shacl"))]
    mod transaction_rows;
    mod undecodable;
    mod withdrawal;
}
