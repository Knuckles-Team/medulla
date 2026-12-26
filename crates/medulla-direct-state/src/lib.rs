//! Layer: storage.
//! medulla-direct-state: Direct state: the storage owner's in-place state tables and their codecs.
//!
//! Budget: 15,000 lines of Rust.

#![deny(unsafe_code)]
#![deny(missing_docs)]

pub mod durable_directory;
pub mod hold;

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod direct_state;
