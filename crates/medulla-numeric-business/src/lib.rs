//! Layer: kernels.
//! medulla-numeric-business: the deterministic business rule kinds (recurrence,
//! threshold, reconcile, reorder and phrase policy) — integer arithmetic, explicit
//! as-of times, one trace on every result (MEDULLA-BUSINESS-OPS-R002).
//!
//! Layer above medulla-method-contract, same `[types_split]` layer as the
//! origin crate it split from (MEDULLA-CONTRACT-R056.11); it depends only
//! on crates earlier in `[types_split].chain`. Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// Deterministic business rule kinds (MEDULLA-BUSINESS-OPS-R002): integer arithmetic, explicit
// as-of times, one trace on every result.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod business;
