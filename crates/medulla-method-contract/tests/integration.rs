//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "bookmark_query.rs"]
mod bookmark_query;
#[path = "dashboard.rs"]
mod dashboard;
