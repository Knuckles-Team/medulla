//! medulla-storage-recovery: the storage-recovery partition of medulla-storage
//! (MEDULLA-CONTRACT-R076.3 row 9).
//!
//! Moved from the physical-state authority crate: the durable-record codec
//! (`codec`), the private payload digest (`payload`), the ledger/operation
//! table definitions (`tables`), the branch registry and observe-startup table
//! declarations, the physical incarnation, integrity, read-only and
//! write-authority seams, the archive-replay recovery seam (`recovery::archive`),
//! and the object-store commit, counting and fetch seams (behind the
//! `object-archive` feature).
//!
//! This crate sits below medulla-storage: the origin depends on this crate,
//! never the other way round. Hard cutover, no re-exports. The welded owner
//! registry, lineage, kernel, and the cyclic recovery/domain cluster stay in
//! the origin crate (documented in the split commit).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod codec;
#[allow(missing_docs)]
pub mod commit_name;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod payload;
#[allow(missing_docs)] // docs pending: moved partition of medulla-storage
pub mod row_upgrade;
/// The graph shard table definitions.
#[allow(missing_docs)] // table definitions, each named by its own table
pub mod shard_tables;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod tables;

#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod owner;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod physical;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod recovery;

#[cfg(feature = "object-archive")]
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod object;
