//! Physical identity, integrity, read-only and write-authority seams moved from
//! medulla-storage's physical module.

pub mod format_mark;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod incarnation;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod integrity;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod read_only;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod write_authority;

/// The list of faulted stores. The origin crate names it through this crate, which already
/// depends on the crate that owns it.
pub use medulla_types_contract::storage_faults;
