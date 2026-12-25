//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

use medulla_test_ambient_auth as _;

// Helpers shared by several modules below: each file is declared once, here.
// Its only users are the two archive-restore modules, so it shares their feature gate.
#[cfg(all(feature = "redb", feature = "object-store", feature = "test-support"))]
#[path = "common/replay_fixture.rs"]
mod replay_fixture;

#[path = "backup_replay.rs"]
mod backup_replay;
#[path = "object_store_restore.rs"]
mod object_store_restore;
