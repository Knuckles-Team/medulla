//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "cascade.rs"]
mod cascade;
#[path = "processing.rs"]
mod processing;
#[path = "readers_formats.rs"]
mod readers_formats;
#[path = "readers_scale.rs"]
mod readers_scale;
#[path = "skill_plan.rs"]
mod skill_plan;
#[path = "structured_split.rs"]
mod structured_split;
