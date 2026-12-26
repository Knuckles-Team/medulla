//! Layer: engine.
//! medulla-exec-incremental: Physical plan execution — the incremental lower layer of
//! the execution stack (MEDULLA-CONTRACT-R076.3 row 16): rowsets, budgets, policy masks,
//! learned costs, the typed DAG, SQL text, access checks, pushdown plans, predicate
//! evaluation, DBSP-style incremental view maintenance and the shared `exec` core
//! ([`exec::PlanCtx`] + the operator stages). The upper `medulla-exec` crate keeps the
//! optimizer, cost models, DAG executor, runtime and stage dispatch and depends on this.
//!
//! Layer below `medulla-exec`: it may depend only on crates of a lower level.
//! Specs that land here: federated-query-and-reasoning (execution).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod algebra;
// MEDULLA-UNIFIED-DATA-PLANE-R006 — typed pushdown decision/fallback-reason,
// refusing a self-contradictory pushed-down-with-fallback state.
/// Read-time access checks for `checked_at_read` sources (MEDULLA-FEDERATED-QUERY-R703).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod access_check;
/// Execution budgets (UQL-09): typed resource bounds on result size and traversal fan-out.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod budget;
/// The typed DAG plan representation (CONCEPT:MEDULLA-KG.query.plan-dag, E5 phase 1): [`dag::PlanDag`]
/// generalizes the linear [`Plan`] into a real graph of operators (a node's `inputs` name
/// its dependency nodes), with a lossless conversion from every existing linear `Plan` (a
/// degenerate chain). `Op` is unchanged; execution over a `PlanDag` lives in
/// [`dag_exec`]. Sits beside `exec`/`knowledge` under the same `query` gate (a `PlanNode`
/// carries an optional `dag::ProjectionSchema`).
#[cfg(feature = "query")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod dag;
#[cfg(feature = "query")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod exec;
/// DBSP-style INCREMENTAL materialized-view maintenance (MEDULLA-INCREMENTAL-VIEWS-R001):
/// a dep-free Z-set delta model + a circuit compiler for the LINEAR operator subset
/// (`Scan`/`Filter`/`AsOf`/`WindowAgg`(linear)/`Limit`), generalizing `src/server/cdc.rs`'s
/// hand-rolled `ContinuousQuery`/`maintain()` mini-DBSP to an arbitrary supported `Plan`.
/// An unsupported op returns [`incremental::UnsupportedOp`] so the server keeps that view
/// on the recompute path — a per-view fallback, never a silently-wrong incremental result.
#[cfg(feature = "query")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod incremental;
/// KAN-learned cardinality-estimate correction (CONCEPT:MEDULLA-KG.query.adaptive-reoptimization,
/// W4.12 phase 2): an online, per-op-kind correction trained continuously from the
/// SAME `(estimated, actual)` pairs [`exec::run_with_adaptive_reopt`] already observes,
/// so a systematic estimation bias learned on one query nudges later queries' plan-time
/// estimates instead of only triggering reactive re-planning. Opt-in twice over — the
/// `learned-cost` cargo feature AND the `MEDULLA_LEARNED_COST=1` runtime flag —
/// so a default build/deployment is byte-for-byte unaffected. See the module doc for
/// the design and the "queryable artifact" surface.
#[cfg(feature = "learned-cost")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod learned_cost;
/// Which query policies bind a caller at a door (MEDULLA-FEDERATED-QUERY-R706.13).
pub mod policy_doors;
/// Column mask and row-filter policies (MEDULLA-FEDERATED-QUERY-R706).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod policy_mask;
/// Per-row, SQL-three-valued evaluation of the relational predicate algebra (UQL-01) —
/// the Rust twin of the FILTER leg's SQL for incremental maintenance and edge predicates.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod pred_eval;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod pushdown_plan;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod rowset;
/// SQL text crossing a federation boundary: dialects, identifiers, literals (one owner).
#[cfg(feature = "query")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod sql_text;
