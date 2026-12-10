//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "architecture_exchange.rs"]
mod architecture_exchange;
#[path = "process_compile.rs"]
mod process_compile;
#[path = "process_equivalence_commute.rs"]
mod process_equivalence_commute;
#[path = "process_exchange.rs"]
mod process_exchange;
#[path = "process_import.rs"]
mod process_import;
