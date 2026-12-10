//! medulla-protocol-types-debezium-bridge: typed Debezium change-event envelope.
//!
//! The captured Debezium event shape, its closed operation-code vocabulary and the
//! pure conversion into a `ChangeEnvelopeDraft` (MEDULLA-UNIFIED-DATA-PLANE-R021).
//! Split from `medulla-protocol-types`, which owns the change envelope it converts into.
//!
//! Layer L2 (MEDULLA-CONTRACT-R056.11); it depends on `medulla-protocol-types`.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod debezium_bridge;
