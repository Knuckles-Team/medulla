//! Layer: kernels.
//! medulla-decision-stats-records: Statistical ranking for the decision ladder: fitted heads, calibration, conformal bounds, off-policy evaluation and scores.
//!
//! Budget: 15,000 lines of Rust. Specs that land here: decision-engine (statistical ranking).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod conformal;
#[cfg(feature = "decision")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod decision;
