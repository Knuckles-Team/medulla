//! Object-store namespace of the storage authority.
//!
//! `archive` holds the archive-segment seam of
//! MEDULLA-OBJECT-STORAGE-BACKEND-R006 and `rows` the row-page segment of the
//! snapshot and the graph copy; each is a single declaration point over the
//! shared `object_store` trait. The `fetch` (R002), `commit` (R003) and
//! `counting` (R005) seams moved to medulla-storage-recovery
//! (MEDULLA-CONTRACT-R076.3 row 9).

pub mod archive;
pub mod rows;
