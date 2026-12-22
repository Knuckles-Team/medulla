//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).
//! The object-read bound (MEDULLA-OBJECT-STORAGE-BACKEND-R002) moved here with the
//! `object::fetch` seam (MEDULLA-CONTRACT-R076.3 row 9).

#[path = "object_reads.rs"]
mod object_reads;

#[path = "object_archive.rs"]
mod object_archive;
