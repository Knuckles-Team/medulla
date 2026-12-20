//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "lifecycle.rs"]
mod lifecycle;
#[path = "locks.rs"]
mod locks;
#[path = "machines.rs"]
mod machines;
#[path = "profile.rs"]
mod profile;
#[path = "progress.rs"]
mod progress;
#[path = "requests.rs"]
mod requests;
#[path = "runtime_stats.rs"]
mod runtime_stats;
#[path = "spawn.rs"]
mod spawn;
#[path = "spawn_sites.rs"]
mod spawn_sites;
#[path = "startup.rs"]
mod startup;
#[path = "task_registry.rs"]
mod task_registry;
#[path = "trace_context.rs"]
mod trace_context;
#[path = "watchdog.rs"]
mod watchdog;
