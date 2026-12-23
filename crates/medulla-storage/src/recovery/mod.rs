//! Adoption, backup, restore, and recovery validation for one owner file.

pub mod adopt;
#[cfg(feature = "object-archive")]
pub mod archiver;
pub mod authority;
pub mod backup;
pub mod contents;
mod copy_check;
pub mod evidence;
pub mod receipts;
pub mod semantic_merge;
pub mod validate;
