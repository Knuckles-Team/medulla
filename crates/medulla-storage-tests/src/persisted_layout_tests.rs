use medulla_storage::owner::contract::table_contract;
use medulla_storage::owner::domain::KvOwner;
use medulla_storage::owner::identity::PhysicalStoreIdentity;
use medulla_storage::owner::layout::layout_digest_over;
use medulla_storage::owner::layout::OwnerLayout;
use medulla_storage::owner::persisted_layout::*;
use medulla_storage::physical::manifest::OwnerManifest;
use medulla_storage::StorageKernel;
use sha2::{Digest, Sha256};
use std::path::Path;

/// The kv store while the cache's cold rung still had its own table: a real declared
/// predecessor of the current layout, which retired that table.
const KV_BEFORE_COLD_CACHE: LayoutPredecessor =
    medulla_storage::owner::lineage::KV_BEFORE_NAMESPACE_COLD;

fn identity() -> PhysicalStoreIdentity {
    PhysicalStoreIdentity::new("physical:test:persisted-layout").unwrap()
}

fn file_digest(path: &Path) -> Vec<u8> {
    Sha256::digest(std::fs::read(path).unwrap()).to_vec()
}

#[test]
fn a_genuine_predecessor_is_refused_by_name_without_touching_its_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kv.redb");
    create_predecessor_owner_file(&path, identity(), &KV_BEFORE_COLD_CACHE).unwrap();
    let before = file_digest(&path);
    let error = refuse_known_predecessor(&path, &KV_BEFORE_COLD_CACHE).unwrap_err();
    assert!(error.starts_with("KV_FORMAT_UPGRADE_REQUIRED: "), "{error}");
    assert!(error.contains("eg_kvcache_cold"), "{error}");
    assert_eq!(file_digest(&path), before, "the refusal must not write");
    let normal = StorageKernel::open_owner::<KvOwner>(&path, identity(), None)
        .err()
        .expect("the kernel must not open a predecessor file");
    // The manifest chokepoint every open reads through names a declared predecessor too
    // (MEDULLA-DURABLE-KERNEL-R060), so the kernel's refusal carries the same code.
    assert!(
        normal.starts_with("KV_FORMAT_UPGRADE_REQUIRED: "),
        "{normal}"
    );
}

#[test]
fn current_absent_and_other_generation_files_are_left_to_the_normal_open() {
    let dir = tempfile::tempdir().unwrap();
    let current = dir.path().join("current.redb");
    drop(StorageKernel::create_owner::<KvOwner>(&current, identity(), None).unwrap());
    assert_eq!(
        refuse_known_predecessor(&current, &KV_BEFORE_COLD_CACHE),
        Ok(())
    );
    let absent = dir.path().join("absent.redb");
    assert_eq!(
        refuse_known_predecessor(&absent, &KV_BEFORE_COLD_CACHE),
        Ok(())
    );
    let other = LayoutPredecessor {
        owner_tables: &["kv"],
        ..KV_BEFORE_COLD_CACHE
    };
    let predecessor = dir.path().join("kv.redb");
    create_predecessor_owner_file(&predecessor, identity(), &KV_BEFORE_COLD_CACHE).unwrap();
    assert_eq!(refuse_known_predecessor(&predecessor, &other), Ok(()));
}

#[test]
fn a_manifest_whose_digest_disagrees_with_its_tables_is_not_a_predecessor() {
    let mut manifest = OwnerManifest::new(identity(), OwnerLayout::Kv).unwrap();
    manifest
        .tables
        .push(table_contract("eg_kvcache_cold", Some(OwnerLayout::Kv)));
    assert!(
        !medulla_storage::test_access::predecessor_matches(&KV_BEFORE_COLD_CACHE, &manifest),
        "stale digest"
    );
    manifest.layout_digest = layout_digest_over(OwnerLayout::Kv, &manifest.tables);
    assert!(medulla_storage::test_access::predecessor_matches(
        &KV_BEFORE_COLD_CACHE,
        &manifest
    ));
    manifest.layout_digest[0] ^= 1;
    assert!(
        !medulla_storage::test_access::predecessor_matches(&KV_BEFORE_COLD_CACHE, &manifest),
        "damaged digest"
    );
}
