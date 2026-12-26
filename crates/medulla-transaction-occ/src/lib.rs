//! Layer: storage.
//! medulla-transaction-occ: optimistic concurrency footprints
//! (MEDULLA-ENGINE-PARITY-R002.1, MEDULLA-ENGINE-PARITY-R004.1) — `KeyRange`,
//! `TxnFootprint`, `CommittedWrites`, `TxnConflict` and the `disjoint` /
//! `validate` decisions, split from medulla-transaction.
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// The generated workspace-hack crate unifies dependency features; this crate names nothing from it.
use medulla_workspace_hack as _;

// MEDULLA-ENGINE-PARITY-R002.1, R004.1 — the pure footprint decisions.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod occ;
