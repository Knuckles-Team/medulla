//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "differential.rs"]
mod differential;
#[path = "wal_snapshot.rs"]
mod wal_snapshot;
