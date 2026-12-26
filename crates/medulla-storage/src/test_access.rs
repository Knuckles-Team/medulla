//! Test-only access for the white-box suite in `medulla-storage-tests`.
//!
//! Compiled only under `cfg(test)` or the `test-support` feature. Each item
//! forwards to a crate-private member of a type this crate exports, so the
//! exported type's production surface stays exactly as it is.

use crate::capability::{PhysicalWriteCapability, ScopedRead};
use crate::owner::agent_library_upgrade::GraphShardSource;
use crate::owner::domain::OwnerDomain;
use crate::owner::handle::OwnedStoreHandle;
use crate::owner::layout::OwnerLayout;
use crate::owner::persisted_layout::LayoutPredecessor;
use crate::owner::table_api::OwnerTableAccess;
use crate::physical::fault_latch::StorageFaultLatch;
use crate::physical::manifest::OwnerManifest;
use crate::physical::root::PhysicalStore;
use medulla_mutation_types::mutation_scope::MutationScopeIdentity;

/// Open a write capability on `store` for `owner`, as the kernel does.
pub fn open_write_capability<'a, D: OwnerDomain>(
    store: &'a PhysicalStore,
    owner: &OwnedStoreHandle<D>,
) -> Result<PhysicalWriteCapability<'a, D>, String> {
    PhysicalWriteCapability::open(store, owner)
}

/// Open a scoped read on `store` for `owner`, as the kernel does.
pub fn open_scoped_read<'a, D: OwnerDomain>(
    store: &'a PhysicalStore,
    owner: &OwnedStoreHandle<D>,
) -> Result<ScopedRead<'a, D>, String> {
    ScopedRead::open(store, owner)
}

/// Whether `layout` serves the scope `identity` names.
pub fn layout_accepts(layout: OwnerLayout, identity: &MutationScopeIdentity) -> bool {
    layout.accepts(identity)
}

/// The compiled layout digest of `layout`.
pub fn layout_digest(layout: OwnerLayout) -> [u8; 32] {
    layout.digest()
}

/// Whether `manifest` is exactly the declared predecessor generation.
pub fn predecessor_matches(predecessor: &LayoutPredecessor, manifest: &OwnerManifest) -> bool {
    predecessor.matches(manifest)
}

/// The declared predecessor generation a graph-shard upgrade source starts from.
pub fn graph_shard_declared_generation(source: GraphShardSource) -> &'static LayoutPredecessor {
    source.declared_generation()
}

/// The frozen layout digest of a graph-shard upgrade source.
pub fn graph_shard_frozen_digest(source: GraphShardSource) -> [u8; 32] {
    source.frozen_digest()
}

/// The access class of one declared owner table.
pub fn owner_table_access(table: &str) -> OwnerTableAccess {
    crate::owner::table_api::owner_table_access(table)
}

/// The file `store` stands in.
pub fn physical_path(store: &PhysicalStore) -> &std::path::Path {
    store.physical_path()
}

/// A store over an open `database`, with the latch its file sets when it has one.
pub fn physical_store(
    database: redb::Database,
    handle: crate::physical::root::StoreHandle,
    path: std::path::PathBuf,
    manifest: OwnerManifest,
    fault: Option<std::sync::Arc<StorageFaultLatch>>,
) -> PhysicalStore {
    let store = PhysicalStore::from_parts(database, handle, path, None, manifest);
    match fault {
        Some(fault) => store.with_fault(fault),
        None => store,
    }
}
