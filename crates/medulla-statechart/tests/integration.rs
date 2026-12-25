//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

// The writes a test makes itself carry the name of the test (MEDULLA-IDENTITY-R760.29).
use medulla_test_own_writes as _;

#[path = "property_table.rs"]
mod property_table;
#[path = "replay_determinism.rs"]
mod replay_determinism;
