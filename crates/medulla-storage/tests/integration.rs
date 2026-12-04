//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "object_archive.rs"]
mod object_archive;
#[path = "object_reads.rs"]
mod object_reads;
#[path = "provider.rs"]
mod provider;
