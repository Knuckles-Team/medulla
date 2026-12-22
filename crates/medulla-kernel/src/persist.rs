//! Resident-projection maintenance for the authoritative graph store.
//!
//! Durable graph state lives only in redb. This module owns the small set of
//! filesystem-key and in-memory maintenance helpers that sit above that store;
//! it does not implement a second snapshot or journal format.

use std::sync::Arc;

use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use crate::kernel::persistence::ResidentProjectionHost;
use medulla_graph_core::graph::GraphCore;

/// Convert a logical graph name into a bounded, path-safe durable key.
///
/// The previous character-replacement scheme was lossy (`a:b` and `a/b` shared
/// a key). Byte escaping is reversible for ordinary names; very long names use a
/// domain-separated SHA-256 key to respect filesystem component limits.
pub fn sanitize(name: &str) -> String {
    let mut key = String::with_capacity(name.len());
    for &byte in name.as_bytes() {
        use std::fmt::Write as _;
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') {
            key.push(char::from(byte));
        } else {
            write!(&mut key, "~{byte:02x}").expect("writing to String cannot fail");
        }
    }
    if key.len() <= 200 {
        return key;
    }
    let digest = Sha256::digest(name.as_bytes());
    let mut bounded = String::with_capacity(66);
    bounded.push_str("~h");
    for byte in digest {
        use std::fmt::Write as _;
        write!(&mut bounded, "{byte:02x}").expect("writing to String cannot fail");
    }
    bounded
}

/// Apply an Ebbinghaus decay sweep across every registered graph.
pub async fn decay_all<S: ResidentProjectionHost + Send + Sync>(
    state: &Arc<RwLock<S>>,
    half_life_secs: f64,
    floor: f64,
    prune: bool,
) -> medulla_types::types::DecayStats {
    let entries: Vec<Arc<GraphCore>> = {
        let state = state.read().await;
        state
            .resident_graphs()
            .into_iter()
            .map(|(_, core)| core)
            .collect()
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut total = medulla_types::types::DecayStats::default();
    for core in entries {
        let stats = core.decay_sweep(now, half_life_secs, floor, prune);
        total.nodes_decayed += stats.nodes_decayed;
        total.edges_decayed += stats.edges_decayed;
        total.nodes_pruned += stats.nodes_pruned;
        total.edges_pruned += stats.edges_pruned;
    }
    total
}

/// How many nodes the graphs in memory hold above `max_nodes` each, all graphs together
/// (MEDULLA-DURABLE-KERNEL-R086.6). Such a graph keeps every row: without some of them its
/// rules, queries and counts would answer wrongly.
pub async fn nodes_over_cap<S: ResidentProjectionHost + Send + Sync>(
    state: &Arc<RwLock<S>>,
    max_nodes: usize,
) -> usize {
    let graphs = state.read().await.resident_graphs();
    graphs
        .iter()
        .map(|(_, core)| core.node_count().saturating_sub(max_nodes))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::sanitize;

    #[test]
    fn durable_keys_are_path_safe_bounded_and_non_aliasing() {
        assert_eq!(sanitize("graph-a"), "graph-a");
        assert_ne!(sanitize("a:b"), sanitize("a/b"));
        assert!(!sanitize("a/b").contains('/'));
        assert!(sanitize(&"x".repeat(4_096)).len() <= 66);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R750
    #[test]
    fn a_traversal_shaped_graph_iri_is_one_inert_storage_key() {
        for name in [
            "https://example.test/../../etc/passwd",
            "https://example.test/%2e%2e/%2e%2e/etc/passwd",
            "https://example.test/g#../x",
            "https://user@example.test/..%2f..%2fetc",
            "/etc/passwd",
            "../escape",
            "a\\..\\b",
        ] {
            let key = sanitize(name);
            assert!(
                key.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~')),
                "{name} -> {key}: only inert key bytes"
            );
            assert!(!key.contains('/') && !key.contains('\\'), "{name} -> {key}");
            assert!(!matches!(key.as_str(), "." | ".."), "{name} -> {key}");
            assert_ne!(key, name, "{name} must be encoded, not used raw");
        }
        // Distinct names never share a key, so one graph cannot alias another's storage.
        assert_ne!(
            sanitize("https://example.test/%2e%2e/x"),
            sanitize("https://example.test/../x")
        );
    }
}
