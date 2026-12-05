//! Server-side batch compiler: canonical lowering, compile and digest of MutationBatch.
//!
//! Public mutation surfaces lower their already-validated `Method` values here;
//! persistence (see [`crate::mutation_batch`]) owns the atomic commit.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)

pub mod canonical;
// MEDULLA-CONTRACT-R076.3 (row-19 upward-ref resolution): terminal_outcome is pub
// because the origin's batch_compile::compile calls lower_terminal_outcome_extensions.
pub mod terminal_outcome;

fn graph_identity_hasher(namespace: &str, graph: &str) -> sha2::Sha256 {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for field in [namespace, graph] {
        digest.update(field.as_bytes());
        digest.update([0]);
    }
    digest
}

/// Stable privacy-safe identity for a multi-request/native coordinator. The raw
/// transaction/session id is never written to durable status or outbox rows.
pub fn opaque_coordinator_key(namespace: &str, graph: &str, coordinator_id: &str) -> String {
    use sha2::Digest;
    let mut digest = graph_identity_hasher(namespace, graph);
    digest.update(coordinator_id.as_bytes());
    format!("{namespace}:{}", hex::encode(digest.finalize()))
}
