use medulla_storage::owner::identity::PhysicalStoreIdentity;
use medulla_storage::owner::layout::OwnerLayout;
use medulla_storage::recovery::evidence::*;
use medulla_storage::SemanticIndexOwner;
use medulla_storage::StorageKernel;
use medulla_storage_recovery::physical::read_only::open_read_only;

#[test]
fn semantic_read_only_census_matches_live_census_without_touching_source_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("semantic.redb");
    let identity = PhysicalStoreIdentity::new("semantic:read-only-census").unwrap();
    let live =
        StorageKernel::create_owner::<SemanticIndexOwner>(&path, identity.clone(), None).unwrap();
    let expected = strict_recovery_evidence(&live).unwrap();
    drop(live);
    let before = std::fs::read(&path).unwrap();
    let read = open_read_only(&path, None).unwrap();
    let actual =
        strict_recovery_evidence_read_only(&read, &identity, OwnerLayout::SemanticIndex).unwrap();
    assert_eq!(actual, expected);
    assert!(actual.tables.iter().any(|table| table.table_id == "eg_ann"));
    drop(read);
    assert_eq!(std::fs::read(path).unwrap(), before);
}
