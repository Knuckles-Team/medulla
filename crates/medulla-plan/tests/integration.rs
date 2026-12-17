//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

// Helpers shared by several modules below: each file is declared once, here.
mod common;

#[cfg(feature = "query")]
#[path = "composition_matrix.rs"]
mod composition_matrix;
#[cfg(feature = "query")]
#[path = "dag_multibranch_proptest.rs"]
mod dag_multibranch_proptest;
#[cfg(feature = "query")]
#[path = "dag_oracle.rs"]
mod dag_oracle;
#[cfg(feature = "query")]
#[path = "differential_oracle.rs"]
mod differential_oracle;
// MEDULLA-CONTRACT-R067.15: the module drives the query-gated `evidence_forest`
// module of the lib, like the other query-surface proofs in this binary.
#[cfg(feature = "query")]
#[path = "evidence_forest.rs"]
mod evidence_forest;
#[cfg(feature = "federation")]
#[path = "federation_rollup_backends.rs"]
mod federation_rollup_backends;
#[cfg(feature = "federation")]
#[path = "fuzz_pipelines.rs"]
mod fuzz_pipelines;
#[cfg(feature = "query")]
#[path = "incremental_execute_oracle.rs"]
mod incremental_execute_oracle;
#[cfg(feature = "query")]
#[path = "incremental_o_delta.rs"]
mod incremental_o_delta;
#[cfg(feature = "query")]
#[path = "incremental_oracle.rs"]
mod incremental_oracle;
#[cfg(feature = "query")]
#[path = "incremental_oracle_coverage.rs"]
mod incremental_oracle_coverage;
#[cfg(all(feature = "epistemic", feature = "text"))]
#[path = "knowledge_oracle.rs"]
mod knowledge_oracle;
#[cfg(feature = "learned-cost")]
#[path = "learned_cost_ab.rs"]
mod learned_cost_ab;
#[path = "pack_source.rs"]
mod pack_source;
#[cfg(feature = "query")]
#[path = "plan_proptest.rs"]
mod plan_proptest;
#[cfg(feature = "query")]
#[path = "plan_snapshots.rs"]
mod plan_snapshots;
#[path = "policy_mask.rs"]
mod policy_mask;
#[cfg(feature = "knowledge-batch")]
#[path = "result_stream_memory.rs"]
mod result_stream_memory;
#[path = "stored_query.rs"]
mod stored_query;
#[path = "uql_epistemic_stages.rs"]
mod uql_epistemic_stages;
