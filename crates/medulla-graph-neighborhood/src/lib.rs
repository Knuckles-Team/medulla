//! Layer: graph-core.
//! medulla-graph-neighborhood: the bounded neighborhood walk behind
//! `Method::GetNeighborhood` (MEDULLA-DURABLE-KERNEL-R876.2) — one pure walk,
//! `NeighborhoodSource` adjacency, order, limits, hidden counts and the
//! cursor/audit helpers, split from medulla-graph-core.
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// MEDULLA-DURABLE-KERNEL-R876.2 — the bounded neighborhood walk.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod neighborhood;
