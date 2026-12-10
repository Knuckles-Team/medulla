//! The Decide question families and the candidate sources they read.

// The statistical package (EH-056 ... EH-074): candidate sources.
#[cfg(feature = "decide")]
pub mod candidates;
#[cfg(feature = "decide")]
pub mod family;
#[cfg(feature = "decide")]
pub mod features;
#[cfg(feature = "decide")]
mod stat_thought_search;
