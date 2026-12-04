//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "numeric_bridge_batch.rs"]
mod numeric_bridge_batch;
#[path = "submit_claim_run_join.rs"]
mod submit_claim_run_join;
