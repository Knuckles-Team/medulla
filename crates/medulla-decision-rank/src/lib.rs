//! Layer: kernels.
//! medulla-decision-rank: Ladder stage 6: ranking the remaining legal options with fitted statistics (scores, champions, bandits, credit).
//!
//! Budget: 15,000 lines of Rust. Specs that land here: decision-engine (ranking and selection).

#![forbid(unsafe_code)]
#![deny(missing_docs)]
pub mod rank;
