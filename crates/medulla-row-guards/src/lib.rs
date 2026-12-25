//! medulla-row-guards: who may write a stored row, judged on the row as it is stored.
//!
//! Every writer asks these rules at the one place its commit meets the others: the sealed records,
//! the records of governance, the rows that confer authority and the state of a stateful record.
//!
//! Layer F2 (MEDULLA-CONTRACT-R056.11); it may depend only on crates of a lower level. Budget:
//! 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub(crate) use medulla_graph_algos::algorithms;
pub(crate) use medulla_graph_core::graph;
pub(crate) use medulla_kernel::{graph_delta, kernel};
pub(crate) use medulla_protocol_types::protocol;

pub mod authority_guard;
pub mod domain_guard;
pub mod governance_guard;
pub mod ingest_rows;
pub mod sealed_guard;
pub mod state_guard;
