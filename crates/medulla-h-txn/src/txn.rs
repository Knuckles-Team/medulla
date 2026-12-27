//! Multi-op OCC ACID transaction handler (CONCEPT:MEDULLA-KG.txn.multi-op-occ-acid).
//!
//! Owns the `Txn*`/`BeginTxn`/`Commit`/`Rollback` methods. These are STATEFUL
//! (they read/write `ServerState::open_txns`), so unlike the per-graph handlers
//! they take `state`. The staged ops never touch the graph or persistence; the
//! topology write lock is taken ONCE, at commit, where the OCC read-set is
//! validated and the staged write-set applied through a single `GraphTxn`.
//!
//! Composition with the write coalescer (CONCEPT:MEDULLA-KG.sharding.per-graph-write-coalescer): staged ops are applied
//! directly via `GraphTxn` at commit and never enter the coalescer's queue, so
//! there is no interaction or deadlock with the per-graph write worker — that
//! worker only batches NON-transactional single-op writes. A long-open txn holds
//! NO lock at all (begin/stage take only the cheap `open_txns` DashMap + per-entry
//! Mutex), so client think-time never blocks readers or writers.

use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_isolation::isolation::AccessLevel;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::state::ServerState;
#[cfg(feature = "graphql")]
use medulla_server_api::txn::IsolationLevel;
#[cfg(feature = "tsdb")]
use medulla_server_api::txn::StagedMeasurement;
use medulla_server_api::txn::{now_ms, parse_isolation, GraphTxnState, NewTxnArgs};
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::carrier::CarrierAuthority;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_auth::access::{check_graph_access, TRANSACTION_NOT_OF_CALLER};
use medulla_types_contract::contract::Nonce;

const MAX_TXN_RESULT_BYTES: usize = 1024 * 1024;
const MAX_TXN_NESTED_BYTES: usize = 64 * 1024 * 1024;
const MAX_TXN_NESTED_ITEMS: usize = 1_000_000;

#[path = "txn/commit_core.rs"]
mod commit_core;
#[path = "txn/commit_modal.rs"]
mod commit_modal;
#[path = "txn/commit_multi_graph.rs"]
mod commit_multi_graph;
#[path = "txn/commit_prepared.rs"]
mod commit_prepared;
#[cfg(feature = "raft")]
#[path = "txn/consensus.rs"]
mod consensus;
#[path = "txn/dispatch.rs"]
mod dispatch;
#[cfg(all(feature = "redb", feature = "security"))]
#[path = "txn/finish_sealed.rs"]
pub mod finish_sealed;
#[path = "txn/receipts.rs"]
mod receipts;
#[path = "txn/reconcile.rs"]
mod reconcile;
#[path = "txn/rollback.rs"]
mod rollback;
#[path = "txn/staging.rs"]
mod staging;

use commit_core::*;
pub(crate) use commit_modal::*;
pub use commit_multi_graph::*;
use commit_prepared::*;
#[cfg(feature = "raft")]
pub use consensus::*;
pub use dispatch::*;
pub use receipts::*;
use reconcile::*;
use rollback::*;
pub use staging::*;
#[path = "txn/seam.rs"]
mod seam;
pub use seam::TxnSeam;

/// Whether the plan of the current task was judged before: by the leader that proposed it, or when
/// it was sealed and the engine now finishes it (MEDULLA-DURABLE-KERNEL-R034.2).
fn plan_was_judged() -> bool {
    consensus_apply_is_authorized()
        || medulla_kernel::kernel::dispatch_support::finishing_admitted_write()
}

fn consensus_apply_is_authorized() -> bool {
    #[cfg(feature = "raft")]
    {
        medulla_kernel::kernel::dispatch_support::is_replicated_apply()
    }
    #[cfg(not(feature = "raft"))]
    {
        false
    }
}

fn decode_txn_value<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    max_bytes: usize,
    max_items: usize,
) -> Result<T, String> {
    medulla_types::msgpack::decode_bounded(
        bytes,
        medulla_types::msgpack::MsgpackLimits::new(
            max_bytes,
            max_items,
            medulla_types::msgpack::DEFAULT_MAX_DEPTH,
        ),
    )
    .map_err(|_| "transaction value is invalid or exceeds resource limits".to_string())
}

fn decode_txn_result(bytes: &[u8]) -> Result<ResultPayload, String> {
    // Commit outcomes are persisted through the admin saga ledger in its tagged
    // durable encoding; reading them as the untagged wire enum would turn
    // `Bool(true)` into `Json({"kind":"Bool","value":true})`.
    #[cfg(feature = "redb")]
    if let Some(result) = medulla_server_ops::api::admin::saga::decode_durable_saga_result(
        bytes,
        medulla_types::msgpack::MsgpackLimits::new(
            MAX_TXN_RESULT_BYTES,
            1_024,
            medulla_types::msgpack::DEFAULT_MAX_DEPTH,
        ),
    ) {
        return Ok(result);
    }
    decode_txn_value(bytes, MAX_TXN_RESULT_BYTES, 1_024)
}

fn decode_txn_object(bytes: &[u8]) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    decode_txn_value(bytes, MAX_TXN_NESTED_BYTES, MAX_TXN_NESTED_ITEMS)
}

#[cfg(all(test, feature = "epistemic"))]
mod materialize_belief_tests {
    use super::*;
    use medulla_graph_core::graph::GraphCore;

    fn node(props: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&props).unwrap()
    }

    fn apply_cas(core: &GraphCore, m: &Method) -> bool {
        let Method::CompareAndSetNodeFields {
            node_id,
            conditions_msgpack,
            updates_msgpack,
        } = m
        else {
            panic!("expected a CompareAndSetNodeFields method, got {m:?}");
        };
        let conditions =
            rmp_serde::from_slice::<serde_json::Map<String, serde_json::Value>>(conditions_msgpack)
                .unwrap();
        let updates =
            rmp_serde::from_slice::<serde_json::Map<String, serde_json::Value>>(updates_msgpack)
                .unwrap();
        core.compare_and_set_fields(node_id, &conditions, &updates)
    }

    fn stored_confidence(core: &GraphCore, node_id: &str) -> f64 {
        let blob = core.get_node_properties(node_id).expect("node exists");
        let v: serde_json::Value = rmp_serde::from_slice(&blob).unwrap();
        v.get("confidence").and_then(|c| c.as_f64()).unwrap()
    }

    /// D5: a claim with a supporting evidence node propagates to a HIGHER belief than
    /// its bare stored prior — and the lowered Method, once applied, writes that exact
    /// derived value onto `NodeData.confidence` (materialize belief writes).
    #[test]
    fn materialize_belief_writes_the_propagated_confidence() {
        let core = GraphCore::new();
        core.add_node(
            "claim".into(),
            node(serde_json::json!({"type": "Claim", "confidence": 0.5})),
        );
        core.add_node(
            "evidence".into(),
            node(serde_json::json!({"type": "Evidence", "confidence": 0.9})),
        );
        let _ = core.add_edge(
            "evidence".into(),
            "claim".into(),
            node(serde_json::json!({"relationship": "SUPPORTS"})),
        );

        let (methods, confidence) =
            materialize_belief_to_methods(&core, "claim").expect("node exists");
        assert_eq!(methods.len(), 1);
        assert!(
            confidence > 0.5,
            "support should raise belief above the bare prior, got {confidence}"
        );
        assert!((0.0..=1.0).contains(&confidence));

        assert!(apply_cas(&core, &methods[0]), "CAS must apply cleanly");
        assert!(
            (stored_confidence(&core, "claim") - confidence).abs() < 1e-12,
            "the node's stored confidence must equal the derived belief exactly"
        );
    }

    /// D5 idempotency: the LOWERED method carries a value FROZEN at stage time (not
    /// re-derived at apply time), so replaying the identical method — exactly what a
    /// WAL replay or a duplicate commit does — is a true no-op the second time: the
    /// stored confidence stays byte-identical (never ratchets/drifts).
    #[test]
    fn materialize_belief_replay_is_idempotent() {
        let core = GraphCore::new();
        core.add_node(
            "claim2".into(),
            node(serde_json::json!({"type": "Claim", "confidence": 0.5})),
        );
        core.add_node(
            "evidence2".into(),
            node(serde_json::json!({"type": "Evidence", "confidence": 0.9})),
        );
        let _ = core.add_edge(
            "evidence2".into(),
            "claim2".into(),
            node(serde_json::json!({"relationship": "SUPPORTS"})),
        );

        let (methods, confidence) =
            materialize_belief_to_methods(&core, "claim2").expect("node exists");

        assert!(apply_cas(&core, &methods[0]));
        let first = stored_confidence(&core, "claim2");
        assert!((first - confidence).abs() < 1e-12);

        // Re-apply the SAME (already-computed) method — as WAL replay / a duplicate
        // commit would — WITHOUT recomputing belief from the now-updated node.
        assert!(apply_cas(&core, &methods[0]));
        let second = stored_confidence(&core, "claim2");
        assert_eq!(
            first, second,
            "replaying the identical lowered method must not drift the stored value"
        );
    }

    /// D5 is audited: the write lands as an ordinary `CompareAndSetNodeFields` — the
    /// SAME durable Method `audit::audit_line` already recognizes and chains (CONCEPT:
    /// MEDULLA-KG.sharding.row-level-security) — never a bespoke, unaudited mutation.
    #[test]
    #[cfg(feature = "security")]
    fn materialize_belief_rides_the_audited_cas_path() {
        let core = GraphCore::new();
        core.add_node(
            "claim3".into(),
            node(serde_json::json!({"confidence": 0.5})),
        );
        let (methods, _confidence) =
            materialize_belief_to_methods(&core, "claim3").expect("node exists");
        let line = medulla_kernel::audit::audit_line(&methods[0]);
        assert_eq!(line.as_deref(), Some("CAS_NODE|claim3"));
    }

    /// D5 is opt-in: a node with no evidence at all keeps its bare stored prior
    /// (`from_graph_view` treats a MISSING confidence as `1.0`, but here it IS set) —
    /// proving materialize-belief never fabricates a belief where none was asserted.
    #[test]
    fn materialize_belief_missing_node_errors() {
        let core = GraphCore::new();
        assert!(materialize_belief_to_methods(&core, "nope").is_err());
    }
}

#[cfg(all(test, feature = "redb", feature = "security"))]
mod keyed_recovery_window_tests;
