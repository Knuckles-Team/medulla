//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "azure_adapter.rs"]
mod azure_adapter;
#[path = "braket_adapter.rs"]
mod braket_adapter;
#[path = "ibm_adapter.rs"]
mod ibm_adapter;
#[path = "registration.rs"]
mod registration;
