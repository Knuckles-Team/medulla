use medulla_storage::kernel::create_physical;
use medulla_storage::owner::registry::SEMANTIC_BINDINGS;
use medulla_storage::recovery::semantic_merge::*;
use medulla_storage::OwnerLayout;
use medulla_storage::PhysicalStoreIdentity;

#[test]
fn owner_partition_rejects_a_cross_tenant_semantic_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("semantic.redb");
    let identity = PhysicalStoreIdentity::new("semantic-partition-test").unwrap();
    let store = create_physical(&path, identity.clone(), None, OwnerLayout::SemanticIndex).unwrap();
    let write = store.database().unwrap().begin_write().unwrap();
    write
        .open_table(SEMANTIC_BINDINGS)
        .unwrap()
        .insert(("tenant-b", "binding-a", 1), b"planted".as_slice())
        .unwrap();
    write.commit().unwrap();
    drop(store);
    assert!(
        prove_semantic_owner_partition_read_only(&path, &identity, "tenant-a", "binding-a")
            .is_err()
    );
    assert!(
        prove_semantic_owner_partition_read_only(&path, &identity, "tenant-b", "binding-a").is_ok()
    );
}
