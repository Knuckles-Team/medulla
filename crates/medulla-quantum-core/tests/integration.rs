//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

// Helpers shared by several modules below: each file is declared once, here.
mod common;

#[path = "backend_trait.rs"]
mod backend_trait;
#[path = "ir_roundtrip.rs"]
mod ir_roundtrip;
#[path = "planner_acceptance.rs"]
mod planner_acceptance;
#[path = "qasm_roundtrip.rs"]
mod qasm_roundtrip;
