//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

// Helpers shared by several modules below: each file is declared once, here.
#[path = "common/replay_fixture.rs"]
mod replay_fixture;

#[path = "backup_replay.rs"]
mod backup_replay;
#[path = "object_store_restore.rs"]
mod object_store_restore;
