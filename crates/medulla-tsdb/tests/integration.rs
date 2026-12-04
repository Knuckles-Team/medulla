//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "datafusion_path.rs"]
mod datafusion_path;
#[path = "tsdb.rs"]
mod tsdb;
