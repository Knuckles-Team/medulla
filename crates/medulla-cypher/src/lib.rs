//! medulla-cypher: Cypher language, its executor, graph data science calls and the edge index.
//!
//! Layer L4 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 25,000 lines of Rust. Specs that land here: engine-parity (Cypher).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "cypher")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod cypher;
