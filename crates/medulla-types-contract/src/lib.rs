//! medulla-types-contract: modules split from medulla-types.
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod attempts;
pub mod backup_bundle_machine;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod bookmark_query;
#[allow(missing_docs)]
pub mod code_context;
#[allow(missing_docs)]
pub mod contract;
#[allow(missing_docs)]
pub mod contract_catalog;
#[allow(missing_docs)]
pub mod corpus_retrieval;
#[allow(missing_docs)]
pub mod dashboard;
pub mod engine_hold_machine;
#[allow(missing_docs)]
pub mod finance_accounting;
#[allow(missing_docs)]
pub mod introspect;
#[allow(missing_docs)]
pub mod media_derivation;
#[allow(missing_docs)]
pub mod media_tag;
#[cfg(feature = "modality-serving")]
#[allow(missing_docs)]
pub mod modality;
pub mod object_root_machine;
#[allow(missing_docs)]
pub mod paper_ingest;
/// The agent of a plan step and the start of the step.
pub mod plan_step;
#[allow(missing_docs)]
pub mod policy_source;
#[allow(missing_docs)]
pub mod readiness_report;
pub mod reasoning;
#[allow(missing_docs)]
pub mod refusal_code;
#[allow(missing_docs)]
pub mod regime_forecast;
pub mod restore_run_machine;
#[allow(missing_docs)]
pub mod run_metrics;
#[allow(missing_docs)]
pub mod runtime_limit;
#[allow(missing_docs)]
pub mod schedule_machine;
/// The machine of an admitted write that the engine finishes (MEDULLA-DURABLE-KERNEL-R034.2).
pub mod sealed_write_machine;
pub mod start_order;
/// The store files that refuse every write since an I/O error.
pub mod storage_faults;
#[cfg(any(test, feature = "test-support"))]
#[allow(missing_docs)]
pub mod test_support;
#[allow(missing_docs)]
pub mod transition_refused;
