//! Layer: engine.
//! medulla-cypher: Cypher language, its executor, graph data science calls and the edge index.
//!
//! Budget: 15,000 lines of Rust. Specs that land here: engine-parity (Cypher).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "cypher")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod cypher;
