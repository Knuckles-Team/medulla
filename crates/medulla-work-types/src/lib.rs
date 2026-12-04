//! medulla-work-types: Work items, jobs, worker registry, run history and remaining record types.
//!
//! Layer L1a (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates earlier in `[types_split].chain`. Budget: 25,000 lines of Rust.
//!
//! The orchestration, market, control lease, work-item read, native control, run
//! completion, host start, source query approval, observation state and downtime
//! types live in the new crate `medulla-work-types-orchestration` (same layer).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// MEDULLA-SCM-R008 — the verdict of one verification gate.
pub mod step_verdict;
// MEDULLA-UNIFIED-DATA-PLANE-R700 — governed action specs and runs.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod action_spec;
// MEDULLA-DURABLE-KERNEL-R095.1000 — served agent-bus participant roster model.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod agent_bus;
// MEDULLA-ORCH-VOCAB-R009.18.1 — the measured-or-unknown run observation window.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod run_observation;
// MEDULLA-DURABLE-KERNEL-R074.1 — pure worker registry, registration validation,
// and deterministic aggregate capabilities. No RPC or persistence ownership.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod worker_registry;
// MEDULLA-DECISION-ENGINE-R617.1 — the engine-held memory records: the conversation
// record a chat log parses into, the layered project rules, the memory
// retention policy and the context budget. Pure data; parsing, pruning and
// the covering-set optimizer are later children.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod memory;
// MEDULLA-DECISION-ENGINE-R617.7 — the participant record of a session.
pub mod memory_scope;
pub mod participant;
// CONCEPT:INT-P2-1 — the durable analytics-job plane's wire op (`JobOp`), gated
// `jobs`. Lives here (not in `medulla-jobs`, which sits ABOVE medulla-core in the DAG) for the
// SAME reason `acl::RbacAdminOp` does: `protocol::Method::AnalyticsJob` carries it
// over the wire, and `protocol` is bottom-of-DAG. Pure serde — no dep.
#[cfg(feature = "jobs")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod jobs;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod run_checkpoint;
// MEDULLA-DURABLE-KERNEL-R750.750.1 — the signed agent-turn envelope and its
// dispatch carrier.
pub mod agent_turn;
// GOC-19 — the WorkItem submission command-log admission core (tenant-scoped
// idempotency replay + per-authority fencing), built on GOC-03's
// `commit_descriptor::CommitDescriptor` currency. Unconditional, pure
// data/logic; the native protocol/storage adapter now lives in
// `native_control`, `server::mutation_batch`, and `redb_store`. See
// `plans/graph-os-completion-program/lanes/GOC-19-atomic-workitem-command-log.md`.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod work_item_command_log;
// MEDULLA-UNIFIED-DATA-PLANE-R766 — the closed registry of admitted work-item kinds.
pub mod work_item_kind;
// MEDULLA-ORCH-VOCAB-R812 — the WorkItem lifecycle as one explicit state machine:
// the edge table W01-W26 and `WorkItemStatus::apply`, the only transition function.
pub mod work_item_machine;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod run_usage;
// MEDULLA-DURABLE-KERNEL-R076.1 — authoritative scheduler policy data and validation.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod scheduler_config;
// MEDULLA-DECISION-ENGINE-R173.7 — the harness edit lifecycle.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod harness_edit;
// MEDULLA-FEDERATED-QUERY-R702 — search-task records and shortcut-risk reports.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod search_task;
#[cfg(feature = "statechart")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod statechart;
// MEDULLA-DURABLE-KERNEL-R071 — typed durable task-queue model with refusals.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod task_queue;
