//! medulla-persistence-catalog-ledgers: the connector pack catalog, decision records,
//! the usage ledger, concept lineage, guardrail rules and write-back records.
//!
//! Moved partition of medulla-persistence-records (an ABOVE cut): every module here
//! extends the origin's `AgentLibraryStore` through an extension trait, so this
//! crate's cross-crate dependency is the origin. Layer F6 (MEDULLA-CONTRACT-R056.11);
//! it may depend only on crates of a lower level. Budget: 15,000 lines of Rust.
//! Specs that land here: none yet.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "redb")]
pub mod concept_lineage;
#[cfg(feature = "redb")]
pub mod connector_pack;
#[cfg(feature = "redb")]
pub mod decision_record;
#[cfg(feature = "redb")]
pub mod guardrail_rule;
#[cfg(feature = "redb")]
pub mod usage_ledger;
#[cfg(feature = "redb")]
pub mod write_back;
