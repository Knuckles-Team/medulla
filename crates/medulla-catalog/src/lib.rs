//! medulla-catalog: The catalog over packs, sources and schemas: lookup, lineage and discovery.
//!
//! Layer L5 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 15,000 lines of Rust. Specs that land here: typed-packs-and-catalog (catalog).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod connector;
pub mod emit;
pub mod guard;
