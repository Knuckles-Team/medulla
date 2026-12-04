//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "business_golden.rs"]
mod business_golden;
#[path = "business_no_clock.rs"]
mod business_no_clock;
#[path = "business_registry_census.rs"]
mod business_registry_census;
#[path = "cluster_kernel.rs"]
mod cluster_kernel;
#[path = "cluster_memory.rs"]
mod cluster_memory;
#[path = "decision.rs"]
mod decision;
#[path = "kernel_inventory.rs"]
mod kernel_inventory;
#[path = "series_golden.rs"]
mod series_golden;
#[path = "stat_kernels.rs"]
mod stat_kernels;
