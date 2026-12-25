// CONCEPT:MEDULLA-KG.storage.read-through-seam-exercised — read-through-on-RAM-miss seam (medulla-core side).
//
// Under redb-AUTHORITATIVE mode (CONCEPT:MEDULLA-KG.backend.authoritative-dispatch) the per-graph node cap may
// EVICT a node from RAM (drop it from `GraphCore`) once it is provably durable in
// redb, to keep a shard's memory bounded. Without a way to serve an evicted node,
// dropping it would make it unreadable — so M2 made eviction advisory. This module
// restores safe eviction by giving `GraphCore` a way to fetch a missing node's
// stored properties back from the durable tier on a RAM miss.
//
// DAG-CRITICAL: medulla-core sits BELOW the facade in the crate DAG and must NOT depend
// on the facade's `PersistenceBackend` (that would form a cycle medulla-core → facade).
// So the durable read is abstracted behind these two traits, DEFINED HERE in
// medulla-core. The facade implements them over its redb backend and injects a factory
// into the registry at startup; medulla-core only ever sees the trait objects. No
// facade type leaks downward — the DAG stays acyclic.

use std::sync::Arc;

/// A per-graph read-through into the durable tier. Implemented in the facade over
/// the redb backend, scoped to ONE graph (it already holds that graph's sanitized
/// file name), and injected into each `GraphCore`.
///
/// `read_node_blob` returns the node's stored property MessagePack blob — exactly
/// the bytes a `GetNodeProperties` read serves and the same shape the redb backend
/// persisted on `AddNode`. `None` means the node is not present durably (a genuine
/// absence, not an eviction). The call is allowed to BLOCK (it does a durable
/// point-read); it is only ever invoked on a RAM MISS — never on the resident hot
/// path — so the cost is paid only when a node was actually evicted.
/// The outcome of one durable node point-read (MEDULLA-DURABLE-KERNEL-R086.1).
///
/// `Unavailable` is a durable-tier fault and is never `Absent`: a caller that
/// claims durability surfaces it as an error instead of a missing node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeReadOutcome {
    /// The durable tier holds the node's property blob.
    Present(Vec<u8>),
    /// The durable tier answered and the node does not exist.
    Absent,
    /// The durable tier could not answer; the string names the fault.
    Unavailable(String),
}

impl NodeReadOutcome {
    /// Map an `Option` answer from a store that cannot fail.
    pub fn from_option(blob: Option<Vec<u8>>) -> Self {
        blob.map_or(Self::Absent, Self::Present)
    }
}

/// A durable read the tier could not answer (MEDULLA-DURABLE-KERNEL-R086.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadThroughError {
    /// The node whose durable read failed.
    pub node_id: String,
    /// Why the durable tier could not answer.
    pub reason: String,
}

impl std::fmt::Display for ReadThroughError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "durable read of node '{}' unavailable: {}",
            self.node_id, self.reason
        )
    }
}

impl std::error::Error for ReadThroughError {}

/// A per-graph read-through into the durable tier, injected into each `GraphCore`; only ever consulted on a RAM miss.
pub trait ReadThrough: std::fmt::Debug + Send + Sync {
    /// Point-read the node's stored property blob from the durable tier.
    fn read_node_blob(&self, node_id: &str) -> NodeReadOutcome;

    /// The answers for `node_ids`, in their order. A tier that opens a view of the store for each
    /// read opens one for all of them.
    fn read_node_blobs(&self, node_ids: &[&str]) -> Vec<NodeReadOutcome> {
        node_ids.iter().map(|id| self.read_node_blob(id)).collect()
    }
}

/// Builds a per-graph [`ReadThrough`] for a logical graph name. One factory is set
/// on the registry at startup; the registry
/// asks it for a read-through whenever a `GraphCore` is created, so every graph —
/// existing and future — transparently gains read-through with a single wiring
/// point. The factory sanitizes the logical name to the durable key itself, so
/// medulla-core never needs the facade's filename-sanitization rule.
pub trait ReadThroughFactory: Send + Sync {
    /// The read-through for one logical graph name.
    fn for_graph(&self, graph_name: &str) -> Arc<dyn ReadThrough>;
}
