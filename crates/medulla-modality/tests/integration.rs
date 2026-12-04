//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "fleet_tck.rs"]
mod fleet_tck;
#[path = "media_memory.rs"]
mod media_memory;
#[path = "rowset_views.rs"]
mod rowset_views;
#[path = "served_runtime.rs"]
mod served_runtime;
