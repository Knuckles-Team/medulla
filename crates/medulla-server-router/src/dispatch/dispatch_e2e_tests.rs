//! Whole-chain dispatch tests: they drive requests through `request_boundary::dispatch`, so they live with the router.

mod elevation;
mod governed;
mod graph;
mod identity;
#[cfg(feature = "redb")]
mod planned;
