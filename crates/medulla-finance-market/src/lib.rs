//! Layer: kernels.
//! medulla-finance-market: Market data primitives: quotes, bars, books and their kernels.
//!
//! Budget: 15,000 lines of Rust. Specs that land here: finance-primitives (market data).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod market;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod signals;
