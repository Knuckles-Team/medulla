//! Layer: tests.
//! medulla-handler-admin-test-harness: The fixtures the test crates of the admin handlers share: a served connector pack, its contents and its callers.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// The module `connector_pack_served`.
#[cfg(all(feature = "redb", feature = "blob"))]
#[allow(missing_docs)] // docs pending: the fixtures say what they do in their names
pub mod connector_pack_served;
