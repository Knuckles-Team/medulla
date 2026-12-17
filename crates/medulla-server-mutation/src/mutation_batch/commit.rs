//! Durable commit, serialization, and serving-projection publication.

mod envelope;
mod internal;
mod lifecycle;
mod work_item;

#[cfg(feature = "program-optimization")]
mod program;

pub use envelope::publish_change_envelope_projection;

/// Which wire request a durable commit answers and the verified principal it is
/// attributed to. The tenant a commit belongs to is its own required argument on each
/// request that carries one; it is never inferred from the graph name.
#[derive(Clone, Copy)]
pub struct CommitOrigin<'a> {
    pub request_id: u64,
    pub principal: Option<&'a str>,
}

/// The tenant a durable commit belongs to and the graph it writes. The tenant is always
/// stated by the caller (the verified tenant scope of the request, or [`SYSTEM_TENANT`]
/// for engine work no tenant owns); it is never inferred from the graph name.
#[derive(Clone, Copy)]
pub struct CommitScope<'a> {
    pub tenant: &'a str,
    pub graph: &'a str,
}

/// The tenant of engine work no tenant owns (schedulers, housekeeping, derived projections).
/// Its commits stay unstamped, so they are never hidden from a tenant reader.
pub use medulla_mutation_types::mutation_scope::RESERVED_SYSTEM_TENANT as SYSTEM_TENANT;

#[cfg(any(
    all(test, feature = "redb", feature = "program-optimization"),
    feature = "jobs",
    all(feature = "raft", feature = "epistemic-tms")
))]
pub use internal::commit_internal_graph_methods;
pub use internal::{
    commit_internal_graph_methods_with_nonce, commit_staged_graph_delta, lock_txn_coordinator,
    InternalGraphCommitRequest, StagedGraphCommitRequest, StagedSegmentSet, STAGED_BASE_PAGE_ROWS,
};
pub use lifecycle::{
    commit_lifecycle, lifecycle_identity_matches, lifecycle_was_committed, LifecycleCommitRequest,
};
#[cfg(test)]
pub(crate) use work_item::changed_work_item_ids;
pub use work_item::{commit_work_item, WorkItemCommitRequest};

#[cfg(test)]
use internal::{apply_projectable_method, install_validated_internal_replay_snapshot};

#[cfg(feature = "program-optimization")]
pub use program::{
    commit_program_promotion, resolve_program_promotion_identity, ProgramPromotionRequest,
};

#[cfg(test)]
use medulla_graph_core::graph::GraphCore;
#[cfg(test)]
use medulla_mutation_types::mutation_scope::MutationSurface;
#[cfg(test)]
use medulla_protocol_types::mutation_batch::MutationStateDescriptor;
#[cfg(test)]
use medulla_protocol_types::protocol::Method;
#[cfg(test)]
use medulla_server_api::batch_compile::compile::compile_methods;
#[cfg(test)]
use medulla_server_api::batch_compile::compile::CompileBatch;
#[cfg(test)]
use medulla_types_contract::contract::Nonce;
#[cfg(test)]
use sha2::{Digest, Sha256};

#[cfg(test)]
mod internal_replay_tests {
    use super::*;

    #[test]
    fn internal_replay_identity_excludes_attempt_fields_but_binds_key_actor_and_payload() {
        fn batch(
            request_id: u64,
            nonce: u8,
            principal: &str,
            key: &str,
            node: &str,
            source: u64,
        ) -> medulla_protocol_types::mutation_batch::MutationBatch {
            compile_methods(
                CompileBatch {
                    status_writer: medulla_types::edit_machine::StatusWriter::Caller,
                    batch_id: "internal-replay",
                    request_id,
                    attempt_nonce: Some(Nonce::from_bytes([nonce; 32])),
                    principal: Some(principal),
                    tenant: "graph-a",
                    graph: "graph-a",
                    placement_epoch: 0,
                    idempotency_key: key,
                    expected_graph_version: Some(source),
                    fencing_token: None,
                    created_at_ms: request_id,
                    default_surface: MutationSurface::Job,
                    authoritative_state: Some(MutationStateDescriptor {
                        algorithm: medulla_kernel::graph_delta::ROW_DELTA_ALGORITHM.to_string(),
                        digest: "0".repeat(64),
                        source_graph_version: source,
                        target_graph_version: source + 1,
                    }),
                },
                vec![Method::RemoveNode {
                    node_id: node.to_string(),
                }],
            )
            .unwrap()
        }
        let identity = |batch: &medulla_protocol_types::mutation_batch::MutationBatch| {
            batch
                .envelope
                .operation()
                .unwrap()
                .operation_identity()
                .unwrap()
                .digest()
                .unwrap()
        };
        let first = batch(7, 1, "caller-a", "internal-replay", "node-a", 3);
        let fresh_attempt = batch(19, 2, "caller-a", "internal-replay", "node-a", 9);
        assert_eq!(identity(&first), identity(&fresh_attempt));
        assert_ne!(
            identity(&first),
            identity(&batch(20, 3, "caller-a", "different", "node-a", 9))
        );
        assert_ne!(
            identity(&first),
            identity(&batch(20, 3, "caller-b", "internal-replay", "node-a", 9))
        );
        assert_ne!(
            identity(&first),
            identity(&batch(20, 3, "caller-a", "internal-replay", "other", 9))
        );
    }

    #[test]
    fn internal_replay_snapshot_is_digest_and_version_bound_before_install() {
        let empty = GraphCore::new().snapshot();
        let serving = GraphCore::from_snapshot(empty.clone(), 3).unwrap();
        let staged = GraphCore::from_snapshot(empty, 3).unwrap();
        apply_projectable_method(
            &staged,
            &Method::AddNode {
                node_id: "node-a".to_string(),
                properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"value": 1}))
                    .unwrap(),
            },
        )
        .unwrap();
        let snapshot = staged.snapshot();
        let delta =
            medulla_kernel::graph_delta::GraphRowDelta::between(&serving.snapshot(), &snapshot)
                .unwrap();
        let descriptor = MutationStateDescriptor {
            algorithm: medulla_kernel::graph_delta::ROW_DELTA_ALGORITHM.to_string(),
            digest: hex::encode(Sha256::digest(delta.to_msgpack().unwrap())),
            source_graph_version: 3,
            target_graph_version: 4,
        };

        let mut wrong_digest = descriptor.clone();
        wrong_digest.digest = "0".repeat(64);
        assert!(install_validated_internal_replay_snapshot(
            &serving,
            snapshot.clone(),
            4,
            &wrong_digest,
        )
        .is_err());
        assert_eq!(serving.version(), 3);
        assert!(install_validated_internal_replay_snapshot(
            &serving,
            snapshot.clone(),
            5,
            &descriptor,
        )
        .is_err());
        assert_eq!(serving.version(), 3);

        install_validated_internal_replay_snapshot(&serving, snapshot, 4, &descriptor).unwrap();
        assert_eq!(serving.version(), 4);
    }
}
