//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "marking_propagation.rs"]
mod marking_propagation;
#[path = "scope_bound.rs"]
mod scope_bound;
#[cfg(feature = "security")]
#[path = "source_share.rs"]
mod source_share;
