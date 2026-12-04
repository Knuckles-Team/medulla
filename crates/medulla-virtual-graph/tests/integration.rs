//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "architecture_exchange.rs"]
mod architecture_exchange;
#[path = "process_sync.rs"]
mod process_sync;
