//! Layer: kernels.
//! medulla-catalog: The catalog over packs, sources and schemas: lookup, lineage and discovery.
//!
//! Budget: 15,000 lines of Rust. Specs that land here: typed-packs-and-catalog (catalog).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod connector;
pub mod emit;
pub mod guard;
