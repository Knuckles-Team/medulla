//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "property_table.rs"]
mod property_table;
#[path = "replay_determinism.rs"]
mod replay_determinism;
