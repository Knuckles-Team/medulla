//! Layer: contract.
//! medulla-protocol-contracts: the result-contract partition of
//! medulla-protocol-types (MEDULLA-CONTRACT-R076.3 row 8).
//!
//! Moved down from the Method registry crate: the declared result markers and
//! their visitor machinery (`result_contract`, less the `query` and `storage`
//! domains, which stay in the registry crate), the storage wire bodies, the wire
//! support types the Method variants name (`support_01`..`support_04`), the declared
//! error registry, the messaging wire shapes, the blob modality contract, the
//! shard fan-out report, and the self-contained change-envelope leaf items.
//!
//! This crate sits below medulla-protocol-types: the origin depends on this
//! crate, never the other way round. Hard cutover, no re-exports.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// The moved partitions were submodules of the origin's `protocol` module on
// main and keep the `use super::*` scope imports they had there, so the crate
// root reproduces the scope they globbed: the serde derives, the support-type
// re-exports and the serde default helper (MEDULLA-CONTRACT-R076.3 row 8).
use serde::{Deserialize, Serialize};

pub use support_01::*;
#[cfg(feature = "query")]
pub use support_02::*;
#[cfg(feature = "epistemic")]
pub use support_03::*;
pub use support_04::*;

/// serde helper for uncapped-scan limits (`0` = uncapped).
#[cfg(feature = "graphlearn")]
fn is_zero_usize(value: &usize) -> bool {
    *value == 0
}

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
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 8)
pub mod fanout;
// MEDULLA-UNIFIED-DATA-PLANE-R021.1 sibling: the typed messaging wire shapes
// the result contract's messaging domain declares results for.
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 8)
pub mod messaging_wire;
// F3: the typed result contract -- one marker per method result, compile-checked at every
// handler site and walked by `medulla-capabilities` to publish the result schemas.
// The `query` and `storage` domains and `visit_all` stay in the origin crate;
// the moved partitions reference the registry-side types they carry.
/// The one canonical MessagePack encoding that stored digests are taken over.
pub mod canonical_msgpack;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 8)
pub mod result_contract;
pub mod storage_wire;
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
