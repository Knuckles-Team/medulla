//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "business_golden.rs"]
mod business_golden;
#[path = "business_no_clock.rs"]
mod business_no_clock;
#[path = "business_registry_census.rs"]
mod business_registry_census;
