//! medulla-source-types: Source connections and development-lifecycle record types (changeset review, pre-merge tests, standards drift, live artifacts, cross-source reports).
//!
//! Layer L1d (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates earlier in `[types_split].chain`. Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// MEDULLA-DECISION-ENGINE-R869.2 — the typed items of an `action_records` batch.
pub mod source_action_record;
// MEDULLA-DURABLE-KERNEL-R087.1 — typed semantic changeset-review model. The
// authenticated producer/consumer route is a later R087.2 concern.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod changeset_review;
// MEDULLA-UNIFIED-DATA-PLANE-R701 — standards, cohorts, drift and consolidation.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod standards_drift;
// MEDULLA-CQ-XSRC-R006.1/R006.4 — the typed supply-chain impact report (one
// report: impact per service, the items behind each, the sources used and
// why, and typed abstentions) and its pure, deterministic assembly from the
// planned query's rows and premises.
pub mod source_sync;
// MEDULLA-CQ-XSRC-R008.4 — the typed report of the three cross-source questions.
#[allow(missing_docs)]
pub mod cross_source_report;
// MEDULLA-DURABLE-KERNEL-R011 — the required pre-merge test-module category
// (raft/backup/persistence) and a validated declaration within one.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod pre_merge_test_module;
// MEDULLA-SCM-R002 — the source changeset record and its structured trailers.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod source_changeset;
// MEDULLA-SDLC — release, deployment, defect, derived status and lifecycle trace records.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod lifecycle;
// MEDULLA-SCM-R008 — gate verdict records and the landing policy.
pub mod gate_verdict;
// MEDULLA-SDLC-R002.7 — the durable record of one applied deployment plan.
pub mod deploy_record;
// MEDULLA-BUSINESS-OPS-R004 — the approval gate question answered from the graph's approval rules.
pub mod approval_gate;
// MEDULLA-DECISION-ENGINE-R901 — agent goals, their iterations and the goal state machine.
pub mod agent_goal;
// MEDULLA-UNIFIED-DATA-PLANE-R790 — connector source-sync runs and the run list.
pub mod connector_run;
// MEDULLA-UNIFIED-DATA-PLANE-R791 — source connections and their approved field mappings.
pub mod source_connection;
// MEDULLA-UNIFIED-DATA-PLANE-R765 — the served foreign source catalog views.
pub mod foreign_source_catalog;
// MEDULLA-IDENTITY-R740 — the layered configuration read.
pub mod config_layers;
pub mod spec_question;
pub mod stack_frame;
// MEDULLA-SDLC-R019.2 — delivery records.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod delivery;
// MEDULLA-SDLC-R030.1 — the defect machine: edge table D01 to D09 and its one transition function.
pub mod defect_machine;
/// The state machine of the mode of a project (MEDULLA-SDLC-R012.8).
pub mod project_mode_machine;
/// The state machine of the review of a proposal (MEDULLA-SDLC-R017.6).
pub mod proposal_machine;
/// The records whose state a machine keeps in one stored field (MEDULLA-IDENTITY-R760.24).
pub mod stateful_records;
// MEDULLA-SDLC-R030.4 — the requirement-row state machine.
pub mod spec_machine;
// MEDULLA-UNIFIED-DATA-PLANE-R038.7.1 — the web metasearch capability and its result record.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod source_symbol_edit;
pub mod task_machine;
// MEDULLA-FEDERATED-QUERY-R701 — live artifacts re-derived from a query source.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod live_artifact;
// MEDULLA-FEDERATED-QUERY-R708 — stored, versioned queries and their materialized results.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod stored_query;
// MEDULLA-BUSINESS-OPS-R003.1: the owner digest as stored queries.
// MEDULLA-TYPED-PACKS-R806 - the served schema drift records and repair approval.
pub mod business_digest;
pub mod catalog_queries;
