//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "ingest_rules.rs"]
mod ingest_rules;
#[path = "skill_plan.rs"]
mod skill_plan;
