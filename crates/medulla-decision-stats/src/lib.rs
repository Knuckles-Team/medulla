//! Layer: kernels.
//! medulla-decision-stats: Statistical ranking for the decision ladder: fitted heads, calibration, conformal bounds, off-policy evaluation and scores.
//!
//! Budget: 15,000 lines of Rust. Specs that land here: decision-engine (statistical ranking).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "decision")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod decision;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod ope;
/// MEDULLA-FEDERATED-QUERY-R081.100: joint sparse nonnegative reconstruction.
pub mod sparse_select;
/// MEDULLA-FEDERATED-QUERY-R081.103.2: viewport binning kernels.
#[cfg(feature = "decision")]
pub mod viewport;
