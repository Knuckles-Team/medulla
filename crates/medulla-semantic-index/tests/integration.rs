//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "ann_build_off_lock.rs"]
mod ann_build_off_lock;
#[path = "low_storage_restart.rs"]
mod low_storage_restart;
