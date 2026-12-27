//! medulla-work-types-orchestration: orchestration, market, control leases,
//! work-item reads, native control, run completion, host start, source query
//! approval, observation state and downtime — the orchestration half split out
//! of medulla-work-types.
//!
//! Layer L1a (MEDULLA-CONTRACT-R056.11); it depends only on crates of the same
//! or an earlier entry. Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// MEDULLA-ORCH-VOCAB-R801/R802 — versioned harness-component vocabulary and improvement library.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod orchestration;
// EH-348 — graph-driven work market: canonical :Gap paired with its WorkItem, derived WorkOffer.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod work_market;
// graph-os MEDULLA-2 — native control leases: tenant-bound, time-boxed, one-way lifecycle.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod control_lease;
// EH-219 — typed, tenant-bound WorkItem reads (`GetWorkItem`/`ListWorkItems`).
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod work_item_read;
// MEDULLA-ORCH-VOCAB-R812 — the WorkItem lifecycle as one explicit state machine:
// the edge table W01-W26 and `WorkItemStatus::apply`, the only transition function.
// It lives here because `WorkItemStatus` (and its inherent impls) live here.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod work_item_machine;
// AU wire-first native control-plane operations: bounded capacity leases and WorkItem admission.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod native_control;
// EH-219 — run-completion records.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod run_completion;
// who writes the plan and the checkpoints of a run.
pub mod run_publication;
// host start grant records.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod host_start;
// source query approval records.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod source_query_approval;
// MEDULLA-DECISION-ENGINE-R816 — run-bound observation state.
/// The reply of the served `DowntimeSelections` method (MEDULLA-DURABLE-KERNEL-R101.3).
pub mod downtime;
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod observation_state;
