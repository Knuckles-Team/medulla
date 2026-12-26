//! The opaque key of an identity: a digest that names it without saying it.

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
