//! The durable shard layout every shard file shares: the stable graph-to-shard
//! routing function and the file-wide control tables that offline migration,
//! online backup and the shard writer all name.

use redb::TableDefinition;

/// Stable FNV-1a routing of a graph's sanitized fname to a shard index (CONCEPT:MEDULLA-KG.backend.sharded-k-way-durable).
/// Deterministic across processes/restarts (NOT `DefaultHasher` randomness) — a graph
/// MUST resolve to the same shard every boot or its durable rows become unreachable.
pub fn shard_index(graph_fname: &str, k: usize) -> usize {
    if k <= 1 {
        return 0;
    }
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in graph_fname.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    (hash % k as u64) as usize
}

/// Per-group Raft metadata (vote, applied-state pointers, last-purged), keyed by
/// `(group_id, key)`. Lives in the authoritative shard alongside the log; Raft-only, so it
/// is a file-wide control table rather than part of the shared graph store.
pub const RAFT_META: TableDefinition<(u64, &str), &[u8]> = TableDefinition::new("raft_meta");
/// Encryption-at-rest key-mismatch canary (GOC-16 / BUG-248). The table carries one
/// AEAD-sealed canary row plus one non-secret, versioned key-binding row. The sealed
/// plaintext includes the binding, so changing the plaintext metadata alone cannot
/// make a different key reference appear valid. `ShardWriter::open` verifies both
/// before spawning a writer thread or binding a listener.
///
/// The table is copied verbatim by online backup, offline shard migration, and
/// restore. A backup therefore preserves the key identity/version boundary; restore
/// never silently re-establishes a canary under whatever key happens to be present.
/// A changed key reference is an explicit rotation boundary and fails closed until
/// the documented offline re-encryption ceremony has completed.
pub const ENCRYPTION_CANARY: TableDefinition<&str, &[u8]> =
    TableDefinition::new("encryption_canary");
/// The key of the non-secret, versioned key-binding row in [`ENCRYPTION_CANARY`].
#[cfg(feature = "security")]
pub const ENCRYPTION_KEY_BINDING_KEY: &str = "key-binding-v1";
