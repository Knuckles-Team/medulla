//! medulla-protocol-types: Method registry and wire-query envelope types shared by every listener and client.
//!
//! Layer L2 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates earlier in `[types_split].chain`. Budget: 25,000 lines of Rust. Specs that land here: public-engine-contract-and-release (types).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// MEDULLA-REPO-INGEST-R700 — code-health findings from a bounded reachability sweep.
// MEDULLA-CONTRACT-R076.3 row 8: the self-contained leaf items (cursor/position
// types, blob references, the records, the commit receipt, the cursor
// comparison) moved to medulla-protocol-types-result-contract; the envelope
// aggregate, its validation, drafts and material class stay.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod change_envelope;
// MEDULLA-UNIFIED-DATA-PLANE-R021.1 — typed Debezium Kafka change-event envelope
// shape and its op-code/before-after refusal rules. Pure data; the Kafka
// consumer and the real ChangeEnvelope conversion are later children.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod debezium_bridge;
// MEDULLA-CONTRACT-R076.3 row 8: error_registry, messaging_wire and
// blob_contract moved to medulla-protocol-types-result-contract.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod mutation_batch;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod protocol;
// F3: the typed result contract -- one marker per method result, compile-checked at every
// handler site and walked by `medulla-capabilities` to publish the result schemas.
#[cfg(any(test, feature = "test-support"))]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod protocol_fixtures;
// MEDULLA-CONTRACT-R076.3 row 8: the moved partition lives in
// medulla-protocol-types-result-contract; only the registry-welded `query` and
// `storage` domains plus `visit_all` stay here.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod result_contract;

// MEDULLA-CONTRACT-R076.3 row 8: blob_contract moved to
// medulla-protocol-types-result-contract.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod storage_wire;

/// The eight native capacity writes. Keep admission, identity normalization and
/// served dispatch on the same variant set.
#[macro_export]
macro_rules! capacity_lease_writes {
    () => {
        $crate::protocol::Method::AcquireCapacity { .. }
            | $crate::protocol::Method::RenewCapacity { .. }
            | $crate::protocol::Method::ReleaseCapacity { .. }
            | $crate::protocol::Method::StartCapacity { .. }
            | $crate::protocol::Method::RevokeCapacity { .. }
            | $crate::protocol::Method::ReclaimExpiredCapacity { .. }
            | $crate::protocol::Method::UpdateCapacityCell { .. }
            | $crate::protocol::Method::ThrottleCapacityCell { .. }
    };
}
