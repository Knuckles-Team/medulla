//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "rowset_columns.rs"]
mod rowset_columns;
#[path = "shape_policy.rs"]
mod shape_policy;
