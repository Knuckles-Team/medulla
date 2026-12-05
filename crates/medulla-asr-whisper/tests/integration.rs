//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "honest_failure_paths.rs"]
mod honest_failure_paths;
#[path = "real_transcription.rs"]
mod real_transcription;
#[path = "fixture_env.rs"]
mod fixture_env;
