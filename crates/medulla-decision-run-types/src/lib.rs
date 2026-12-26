//! Layer: contract.
//! medulla-decision-run-types: decision fixtures, admin jobs,
//! knob families, replay records and statistical outcome contracts.
//!
//! Layer above medulla-decision-types (MEDULLA-CONTRACT-R074); it may depend
//! on medulla-decision-types and crates earlier in `[types_split].chain`.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Decision-fixtures decision module: the two admin jobs, knob families,
/// context bundles, replays and statistical outcome records.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod decision;
/// Decision fixtures shared by tests (`test-support`).
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
#[cfg(any(test, feature = "test-support"))]
pub mod decision_fixtures;
/// Generated decision ontology and shapes (MEDULLA-DECISION-ENGINE-R054.1).
#[cfg(feature = "contract-schema")]
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod ontology;
/// Participant memory record types.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod participant_memory;
