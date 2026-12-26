//! Layer: handlers.
//! medulla-handler-mining: Mining handlers.
//!
//! Budget: 15,000 lines of Rust. Specs that land here: none yet.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "mining")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod mining;
