//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "cluster_kernel.rs"]
mod cluster_kernel;
#[path = "cluster_memory.rs"]
mod cluster_memory;
#[path = "decision.rs"]
mod decision;
#[path = "kernel_inventory.rs"]
mod kernel_inventory;
#[cfg(feature = "motif")]
#[path = "motif_search.rs"]
mod motif_search;
#[path = "series_golden.rs"]
mod series_golden;
#[path = "stat_kernels.rs"]
mod stat_kernels;
