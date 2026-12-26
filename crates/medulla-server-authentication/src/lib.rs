//! Layer: service.
//! medulla-server-authentication: Who a caller is: tokens, claims, sessions and the verified identity of a request.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// / Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod auth;
