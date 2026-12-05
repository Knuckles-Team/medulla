//! medulla-protocol-types-result-contract: the result-contract partition of
//! medulla-protocol-types (MEDULLA-CONTRACT-R076.3 row 8).
//!
//! Moved down from the Method registry crate: the declared result markers and
//! their visitor machinery (`result_contract`, less the `query` and `storage`
//! domains, which stay welded to the registry-side change envelope and storage
//! wire), the wire support types the Method variants name (`support_01`..
//! `support_04`), the declared error registry, the messaging wire shapes, the
//! blob modality contract, the shard fan-out report, and the self-contained
//! change-envelope leaf items.
//!
//! This crate sits below medulla-protocol-types: the origin depends on this
//! crate, never the other way round. Hard cutover, no re-exports.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// docs pending on the origin side ride along verbatim: every moved module was
// declared under an `#[allow(missing_docs)]` in the origin's lib.rs or under
// the origin's `protocol` module, which itself carried the allow.
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 8)
pub mod change_envelope;
// RF-RULING-004 — untrusted serialized mutation request/evidence DTOs only.
// Executable admitted plans/tokens are private to the future medulla-transaction kernel.
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 8)
pub mod error_registry;
/// The per-sub-batch shard fan-out report (MEDULLA-DURABLE-KERNEL-R099.1).
pub mod fanout;
// MEDULLA-UNIFIED-DATA-PLANE-R021.1 sibling: the typed messaging wire shapes
// the result contract's messaging domain declares results for.
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 8)
pub mod messaging_wire;
// F3: the typed result contract -- one marker per method result, compile-checked at every
// handler site and walked by `medulla-capabilities` to publish the result schemas.
// The `query` and `storage` domains and `visit_all` stay in the origin crate;
// the moved partitions reference the registry-side types they carry.
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 8)
pub mod result_contract;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 8)
pub mod support_01;
#[cfg(feature = "query")]
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 8)
pub mod support_02;
#[cfg(feature = "epistemic")]
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 8)
pub mod support_03;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 8)
pub mod support_04;

// MEDULLA-FEDERATED-QUERY-R721.1: `ModalityContract` for `BlobReference` (the blob modality).
#[cfg(feature = "contract")]
mod blob_contract;