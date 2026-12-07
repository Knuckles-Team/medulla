//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "graph_paging.rs"]
mod graph_paging;
#[path = "invalidation.rs"]
mod invalidation;
#[path = "long_context.rs"]
mod long_context;
#[path = "promote.rs"]
mod promote;
#[path = "snapshot_fork.rs"]
mod snapshot_fork;
#[path = "tier_ladder.rs"]
mod tier_ladder;
#[path = "tier_policy.rs"]
mod tier_policy;
#[path = "version_mismatch.rs"]
mod version_mismatch;
