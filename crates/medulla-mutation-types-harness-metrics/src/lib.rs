//! medulla-mutation-types-harness-metrics: harness/session metrics, governance
//! change records, transaction coordination and pg operational surface — the
//! self-contained data half split out of medulla-mutation-types.
//!
//! Layer L1 (MEDULLA-CONTRACT-R056.11); it depends only on crates of the same or
//! an earlier entry. Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// MEDULLA-DURABLE-KERNEL-R042 — a published benchmark report's typed superiority claim.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod benchmark_claim;
// RF-RULING-004 — current-only parent/participant transaction coordination DTOs.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod consensus;
// MEDULLA-ORCH-VOCAB-R010.100 — one proposal's measured source traces as a read view.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod evolution_metrics;
// EH-560 -- governed changes: reserved control-lease kinds whose approval EG
// proves two-person (approver != proposer, exact digest, single use).
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod governed_change;
// MEDULLA-ORCH-VOCAB-R010.1 — the closed harness metric statement table.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod harness_metrics;
// MEDULLA-ORCH-VOCAB-R009.101.2 — the harness session search statement.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod harness_session_search;
// MEDULLA-DURABLE-KERNEL-R874.14/.15 -- parent and participant transaction machines.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod parent_transaction_machine;
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod participant_transaction_machine;
// MEDULLA-DURABLE-KERNEL-R035 — the PostgreSQL wire protocol's operational surfaces.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod pg_operational_surface;
// EH-406 -- error-budget adaptive (AIMD) throttling on a capacity cell.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod capacity_throttle;
// MEDULLA-ENGINE-PARITY-R021.2: the SQL form machine and its state enum's inherent impls
// moved with `pg_operational_surface` (the enum's crate now holds its impls).
pub mod sql_form_machine;
// MEDULLA-ORCH-VOCAB-R818 — the tenant's tool calls as a newest-first page.
pub mod tool_call_page;
