//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "delivery_proposal_machine.rs"]
mod delivery_proposal_machine;
#[path = "delivery_records.rs"]
mod delivery_records;
#[path = "project_and_proposal_machines.rs"]
mod project_and_proposal_machines;
