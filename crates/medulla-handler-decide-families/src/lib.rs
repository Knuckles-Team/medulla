//! Layer: handlers.
//! medulla-handler-decide-families: the concrete Decide question families, split
//! out of `medulla-handler-decide-ladder` — one `DecisionFamily` implementation per
//! question kind, the candidate sources that feed them and the capability
//! text features the candidate ranking reads. It sits above
//! `medulla-handler-decide-ladder`, whose family trait, kernel, executor and
//! statistical support it builds on.
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R077.3).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod decide;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
