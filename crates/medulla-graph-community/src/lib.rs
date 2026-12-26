//! Layer: engine.
//! medulla-graph-community: modules split from medulla-graph-algos: graph, components, louvain, leiden.
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod components;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod graph;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod leiden;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod louvain;
