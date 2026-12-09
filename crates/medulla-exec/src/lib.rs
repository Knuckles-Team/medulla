//! medulla-exec: Physical plan execution: optimizer, cost models, runtime, DAG, streamed
//! results and the stage dispatch. The incremental lower layer (rowsets, budgets, policy
//! masks, learned costs, the typed DAG, SQL text, access checks, pushdown plans, predicate
//! evaluation, incremental view maintenance and the shared `exec` core) lives in
//! `medulla-exec-incremental`, below this crate (MEDULLA-CONTRACT-R076.3 row 16).
//!
//! Layer L5 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 25,000 lines of Rust. Specs that land here: federated-query-and-reasoning (execution).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod cost;
/// Physical execution of a [`dag::PlanDag`] (CONCEPT:MEDULLA-KG.query.plan-dag-exec, E5 phase 2) —
/// [`dag_exec::execute_dag`] runs ALONGSIDE the untouched [`exec::execute`]; for a
/// degenerate linear-chain dag it is byte-identical to it (the differential oracle proves
/// this over the whole fixture suite).
#[cfg(feature = "query")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod dag_exec;
#[cfg(feature = "query")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod exec;
#[cfg(all(feature = "query", any(test, feature = "test-support")))]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod fixture;
pub mod modality_fold;
/// The cross-modal cost-based optimizer (CONCEPT:MEDULLA-KG.query.xmodal-cost-optimizer) — Lane A's
/// rule engine over the logical `Vec<Op>` that [`exec::plan_optimize`] calls to reorder
/// operators across modalities into a cheaper-but-equivalent plan. Compiled under `query`;
/// runtime kill-switch `MEDULLA_COST_OPT=0` → identity passthrough.
#[cfg(feature = "query")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod optimizer;
#[cfg(feature = "query")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod oracle;
/// The physical EXECUTION runtime (CONCEPT:MEDULLA-KG.query.parallel-runtime) — Lane B. The
/// `execute_ops` driver-dispatch `execute` routes through + the rayon-morsel, memory-accounted,
/// spilling `ParallelDriver` (feature `par-runtime`). Gated on `query` (it schedules the
/// `query`-tier physical fns); a default/Pi build dispatches to the Lane-0 `SerialDriver`.
#[cfg(feature = "query")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod runtime;
