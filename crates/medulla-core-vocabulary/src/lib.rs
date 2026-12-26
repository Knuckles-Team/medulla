//! Layer: graph-core.
//! medulla-core-vocabulary: the ecosystem risk, glossary rules, approval-request
//! state machine and spec-folder vocabulary split out of medulla-core.
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// Ecosystem package risk propagation (MEDULLA-SUPPLY-VOCAB-R009).
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod ecosystem;
// MEDULLA-TYPED-PACKS-R801.2: glossary binding, label search and cycle rules.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod glossary;
// MEDULLA-BUSINESS-OPS-R001.7 — the approval request as one explicit state machine.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod approval_machine;
// MEDULLA-ORCH-VOCAB-R012.1: the node kinds a spec folder file can become.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod spec_folder;
