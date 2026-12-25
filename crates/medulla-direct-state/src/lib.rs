//! medulla-direct-state: Direct state: the storage owner's in-place state tables and their codecs.
//!
//! Layer L2a (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 15,000 lines of Rust.

#![deny(unsafe_code)]
#![deny(missing_docs)]

pub mod durable_directory;
pub mod ephemeral;
pub mod hold;

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod direct_state;
