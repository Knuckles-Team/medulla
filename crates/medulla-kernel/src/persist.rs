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

/// Apply an Ebbinghaus decay sweep across every registered graph. The sweep changes the rows in
/// memory only. Each graph is noted as one whose rows are not all in memory, so no write takes
/// them for the stored ones (MEDULLA-DURABLE-KERNEL-R064.5).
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
        let stats = core.decay_sweep_in_memory(now, half_life_secs, floor, prune);
        total.nodes_decayed += stats.nodes_decayed;
        total.edges_decayed += stats.edges_decayed;
        total.nodes_pruned += stats.nodes_pruned;
        total.edges_pruned += stats.edges_pruned;
    }
    total
}

/// Write what the indexes of the graphs in memory hold back for their next reader.
pub async fn write_waiting_index_entries<S: ResidentProjectionHost + Send + Sync>(
    state: &Arc<RwLock<S>>,
) {
    let graphs = state.read().await.resident_graphs();
    // A task that panicked is reported by the runtime; the next round tries again.
    let _ = tokio::task::spawn_blocking(move || {
        for (_, core) in graphs {
            core.indexes().write_waiting();
        }
    })
    .await;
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
    use super::*;

    struct OneGraph(Arc<GraphCore>);

    impl ResidentProjectionHost for OneGraph {
        fn resident_graphs(&self) -> Vec<(String, Arc<GraphCore>)> {
            vec![("g".to_string(), Arc::clone(&self.0))]
        }
    }

    /// MEDULLA-DURABLE-KERNEL-R064.5: after a sweep that only memory sees, a write reads the store.
    // spec: MEDULLA-DURABLE-KERNEL-R064.5
    #[tokio::test]
    async fn a_graph_decayed_in_memory_is_no_base_for_a_write() {
        let core = Arc::new(GraphCore::new());
        core.add_node("a".to_string(), b"\x81\xaaconfidence\x01".to_vec());
        assert!(core.snapshot_to_install().1);
        let host = Arc::new(RwLock::new(OneGraph(Arc::clone(&core))));
        decay_all(&host, 60.0, 0.0, false).await;
        assert!(!core.snapshot_to_install().1);
    }

    /// The sweep stores nothing, so the graph keeps its stored version: a graph that stood one
    /// above it would refuse every later write.
    // spec: MEDULLA-DURABLE-KERNEL-R031.6
    #[tokio::test]
    async fn a_decay_sweep_in_memory_keeps_the_stored_version() {
        let core = Arc::new(GraphCore::new());
        let aged = b"\x82\xaaconfidence\xcb\x3f\xf0\0\0\0\0\0\0\xablast_access\x01".to_vec();
        core.add_node("a".to_string(), aged);
        core.mark_dirty_at(7);
        let host = Arc::new(RwLock::new(OneGraph(Arc::clone(&core))));
        let stats = decay_all(&host, 60.0, 0.0, false).await;
        assert_eq!(stats.nodes_decayed, 1);
        assert_eq!(core.version(), 7);
    }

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
