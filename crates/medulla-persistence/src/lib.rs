//! medulla-persistence: durable persistence backends. Split out of the `medulla-engine` facade (MEDULLA-CONTRACT-R056.11);
//! layer 3 of the crate layering (MEDULLA-CONTRACT-R056).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// ---- merged from the moved module root (src/server/persistence/mod.rs) ----
// Authoritative durable graph-store contract (CONCEPT:MEDULLA-KG.storage.kg-kg).
//
// The served engine has one implementation, [`redb_backend::RedbBackend`]. The
// trait keeps mutation, recovery, read-through, backup, and Raft consumers on one
// contract without exposing storage internals. Every public mutation is committed
// before acknowledgement; bounded queues apply backpressure and never drop work.

#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod redb_backend;

/// The read and claim audit sink (MEDULLA-IDENTITY-R610.5).
#[cfg(feature = "redb")]
pub mod read_audit;

/// Recovers the concrete [`redb_backend::RedbBackend`] from a
/// `dyn PersistenceBackend` (the former `PersistenceBackend::as_redb`).
#[cfg(feature = "redb")]
pub trait AsRedb {
    /// The concrete redb backend, or `None` for any other backend.
    fn as_redb(&self) -> Option<&redb_backend::RedbBackend>;
}

#[cfg(feature = "redb")]
impl<'a> AsRedb for dyn medulla_server_api::api::persistence::PersistenceBackend + 'a {
    fn as_redb(&self) -> Option<&redb_backend::RedbBackend> {
        self.as_any()
            .and_then(|any| any.downcast_ref::<redb_backend::RedbBackend>())
    }
}

// Provenance anchoring (CONCEPT:MEDULLA-KG.sharding.row-level-security): the periodic sweep that Merkle-anchors
// each resident graph's `:ToolCall`/`:RunTrace` provenance-node window into the
// SAME tamper-evident audit chain `security` already maintains. Redb-only (the
// audit chain and its `PROVENANCE_ANCHOR_MEMBERS` side table are redb tables).
#[cfg(feature = "security")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod provenance_anchor;

// MEDULLA-OBJECT-STORAGE-BACKEND-R003 — the object-store persistence backend.
// Commit-before-ack: the local redb store is a cache the root overrides; the
// ack is the object store's confirmation of the conditional `HEAD` put.
// Feature-gated like the storage-authority `object-archive` seam; no default
// feature links the object-store SDK.
#[cfg(feature = "object-store")]
pub mod object_store_backend;

/// Point-in-time restore from archive segments (`MEDULLA-ENGINE-PARITY-R016.2`).
#[cfg(all(feature = "redb", feature = "object-store"))]
pub mod backup_replay;

// Cluster node-info store (CONCEPT:MEDULLA-KG.sharding.cluster-topology, ADR-1 / W1.1): durable
// node_id -> {raft_addr, advertised_client_addr, tls_server_name} map that backs
// `Method::ClusterMembers`/`PlacementRoute.endpoints`, replacing the static
// `GRAPH_RAFT_GROUP_ENDPOINTS` client map. Mirrors `tenant_catalog`'s own-file,
// in-memory-cache shape. Redb-only, like its M3 siblings above.
#[cfg(feature = "redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod node_info_store;

// VIZ-1: durable cache for the computed hierarchical-Leiden cluster tree
// (CONCEPT:MEDULLA-KG.compute.leiden-hierarchy) one graph's `Method::ClusterHierarchyRefresh`
// produces. Own-file, own-table, keyed by graph name -- mirrors `node_info_store`'s
// shape (own redb file under the same `persist_dir`) but carries NO replication
// story (unlike node_info's Raft self-report): this is a plain per-node cache of a
// value that is always re-derivable from the live graph, never authoritative,
// never a KG node/edge write (see the `Method::ClusterHierarchyRefresh` doc for
// why membership is deliberately NOT represented as graph edges). Redb-only, like
// every other own-file side store in this module.
// MEDULLA-FEDERATED-QUERY-R081.101.1: the derived retrieval document-state owner file.
#[cfg(feature = "redb")]
pub mod import_marker;

#[cfg(feature = "redb")]
pub mod doc_state_store;
// MEDULLA-DURABLE-KERNEL-R076.2: the durable scheduler policy owner file.
#[cfg(feature = "redb")]
pub mod scheduler_config_store;
// MEDULLA-OBSERVE-R008.2: the durable startup reports of the last boots, one owner file.
#[cfg(feature = "redb")]
pub mod observe_startup_store;
// MEDULLA-MEDIA-VOCAB-R001.102.2: the durable graph-sourced semantic binding registry owner file.
#[cfg(feature = "redb")]
pub mod graph_source_binding_store;

/// Test-support: a durable redb backend behind the full cold-offload server-state stack.
/// The backend construction stayed with `RedbBackend` when the object-store partition
/// moved down; the state assembly it feeds lives in the partition's `cold_offload`.
#[cfg(all(feature = "redb", any(test, feature = "test-support")))]
pub async fn test_redb_state(
    secret: &str,
    dir_s: &str,
    isolation: medulla_isolation::isolation::IsolationLayer,
    page_size: usize,
) -> std::sync::Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>> {
    let backend: std::sync::Arc<dyn medulla_server_api::api::persistence::PersistenceBackend> =
        std::sync::Arc::new(
            crate::redb_backend::RedbBackend::open(dir_s.to_string(), page_size).expect("open"),
        );
    medulla_persistence_auxiliary_stores::cold_offload::test_state_with_backend(
        secret, dir_s, backend, isolation,
    )
    .await
}

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
