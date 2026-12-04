//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "compact.rs"]
mod compact;
#[path = "core.rs"]
mod core;
