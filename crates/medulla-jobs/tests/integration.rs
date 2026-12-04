//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "leader_lease.rs"]
mod leader_lease;
#[path = "replay_determinism.rs"]
mod replay_determinism;
#[path = "schedule_run.rs"]
mod schedule_run;
#[path = "schedule_task_kinds.rs"]
mod schedule_task_kinds;
