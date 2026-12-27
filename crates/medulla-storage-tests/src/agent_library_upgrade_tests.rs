use medulla_direct_state::direct_state::private_local_tempdir;
use medulla_storage::owner::agent_library_upgrade::*;
use medulla_storage::owner::domain::AgentLibraryOwner;
use medulla_storage::owner::domain::KvOwner;
use medulla_storage::owner::identity::PhysicalStoreIdentity;
use medulla_storage::owner::layout::layout_digest_over;
use medulla_storage::owner::layout::OwnerLayout;
use medulla_storage::owner::lineage::AGENT_LIBRARY_BEFORE_MCP_CATALOG;
use medulla_storage::owner::lineage::KV_BEFORE_NAMESPACE_COLD;
use medulla_storage::owner::persisted_layout::create_predecessor_owner_file;
use medulla_storage::owner::registry::{
    AGENT_LIBRARY_REVISIONS, KV, KV_COLD, MCP_CATALOG_CONFIGS, MCP_CATALOG_SCOPES,
};
use medulla_storage::physical::manifest::TableOwnership;
use medulla_storage::StorageKernel;
use redb::Database;
use redb::{ReadableDatabase, ReadableTableMetadata, TableHandle};
use std::path::Path;

fn identity() -> PhysicalStoreIdentity {
    PhysicalStoreIdentity::new("physical:test:agent-library-mcp-upgrade").unwrap()
}

fn options(path: &Path) -> AgentLibraryInspectionOptions {
    AgentLibraryInspectionOptions::new(
        path.parent().unwrap().join("agent-library-inspection"),
        256 * 1024 * 1024,
    )
    .unwrap()
}

fn write_agent_revision(path: &Path, bytes: &[u8]) {
    let database = Database::open(path).unwrap();
    let write = database.begin_write().unwrap();
    write
        .open_table(AGENT_LIBRARY_REVISIONS)
        .unwrap()
        .insert(("tenant-a", "agent-a", 1), bytes)
        .unwrap();
    write.commit().unwrap();
}

#[test]
fn frozen_predecessor_contract_matches_historical_digest() {
    let contracts: Vec<_> =
        medulla_storage::owner::contract::expected_table_contracts(OwnerLayout::AgentLibrary)
            .into_iter()
            .filter(|contract| {
                contract.ownership == TableOwnership::Ledger
                    || AGENT_LIBRARY_BEFORE_MCP_CATALOG
                        .owner_tables
                        .contains(&contract.table_id.as_str())
            })
            .collect();
    assert_eq!(
        layout_digest_over(OwnerLayout::AgentLibrary, &contracts),
        medulla_storage_schema::predecessors::AGENT_LIBRARY_PRE_MCP_CATALOG_DIGEST
    );
}

#[test]
fn explicit_upgrade_preserves_existing_agent_rows_and_runs_once() {
    let directory = private_local_tempdir();
    let path = directory.path().join("agent_library.redb");
    create_predecessor_owner_file(&path, identity(), &AGENT_LIBRARY_BEFORE_MCP_CATALOG).unwrap();
    write_agent_revision(&path, b"preserved agent revision");
    assert!(StorageKernel::open_owner::<AgentLibraryOwner>(&path, identity(), None).is_err());
    let token =
        inspect_agent_library_mcp_catalog_upgrade(&path, identity(), None, options(&path)).unwrap();
    let (kernel, report) = upgrade_agent_library_mcp_catalog(token).unwrap();
    assert_eq!(
        report.previous_authority_epoch + 1,
        report.current_authority_epoch
    );
    assert_ne!(report.previous_layout_digest, report.current_layout_digest);
    drop(kernel);
    let database = Database::open(&path).unwrap();
    let read = database.begin_read().unwrap();
    let row = read
        .open_table(AGENT_LIBRARY_REVISIONS)
        .unwrap()
        .get(("tenant-a", "agent-a", 1))
        .unwrap()
        .unwrap()
        .value()
        .to_vec();
    assert_eq!(row, b"preserved agent revision");
    assert_eq!(
        read.open_table(MCP_CATALOG_CONFIGS).unwrap().len().unwrap(),
        0
    );
    assert_eq!(
        read.open_table(MCP_CATALOG_SCOPES).unwrap().len().unwrap(),
        0
    );
    drop(read);
    drop(database);
    assert!(
        inspect_agent_library_mcp_catalog_upgrade(&path, identity(), None, options(&path)).is_err()
    );
    StorageKernel::open_owner::<AgentLibraryOwner>(&path, identity(), None).unwrap();
}

#[test]
fn inspected_bytes_are_rechecked_before_any_upgrade_write() {
    let directory = private_local_tempdir();
    let path = directory.path().join("agent_library.redb");
    create_predecessor_owner_file(&path, identity(), &AGENT_LIBRARY_BEFORE_MCP_CATALOG).unwrap();
    let token =
        inspect_agent_library_mcp_catalog_upgrade(&path, identity(), None, options(&path)).unwrap();
    write_agent_revision(&path, b"changed after inspection");
    assert!(upgrade_agent_library_mcp_catalog(token).is_err());
    assert!(StorageKernel::open_owner::<AgentLibraryOwner>(&path, identity(), None).is_err());
}

// spec: MEDULLA-TYPED-PACKS-R017
#[test]
fn earlier_connector_packless_layout_is_not_upgradeable() {
    let directory = private_local_tempdir();
    let path = directory.path().join("agent_library.redb");
    create_predecessor_owner_file(
        &path,
        identity(),
        &medulla_storage::owner::lineage::AGENT_LIBRARY_BEFORE_CONNECTOR_PACKS,
    )
    .unwrap();
    assert!(
        inspect_agent_library_mcp_catalog_upgrade(&path, identity(), None, options(&path)).is_err()
    );
}

fn write_kv_rows(path: &Path) {
    let database = Database::open(path).unwrap();
    let write = database.begin_write().unwrap();
    write
        .open_table(KV)
        .unwrap()
        .insert(("tenant-a", "kvcache-blocks/key"), b"kept row".as_slice())
        .unwrap();
    write
        .open_table(KV_COLD)
        .unwrap()
        .insert(b"cold-key".as_slice(), b"retired cache bytes".as_slice())
        .unwrap();
    write.commit().unwrap();
}

// spec: MEDULLA-DURABLE-KERNEL-R083.5
#[test]
fn frozen_kv_predecessor_contract_matches_the_previous_pin() {
    let contracts = medulla_storage::owner::contract::predecessor_table_contracts(
        OwnerLayout::Kv,
        KV_BEFORE_NAMESPACE_COLD.owner_tables,
    )
    .into_iter()
    .filter(|contract| {
        contract.ownership == TableOwnership::Ledger
            || KV_BEFORE_NAMESPACE_COLD
                .owner_tables
                .contains(&contract.table_id.as_str())
    })
    .collect::<Vec<_>>();
    assert_eq!(
        layout_digest_over(OwnerLayout::Kv, &contracts),
        medulla_storage_schema::predecessors::KV_PRE_NAMESPACE_COLD_DIGEST
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R083.5
#[test]
fn kv_upgrade_keeps_every_kv_row_deletes_the_cold_table_and_runs_once() {
    let directory = private_local_tempdir();
    let path = directory.path().join("kv.redb");
    create_predecessor_owner_file(&path, identity(), &KV_BEFORE_NAMESPACE_COLD).unwrap();
    write_kv_rows(&path);
    let error = StorageKernel::open_owner::<KvOwner>(&path, identity(), None)
        .err()
        .expect("a normal open must refuse the predecessor");
    assert!(error.contains("KV_FORMAT_UPGRADE_REQUIRED"), "{error}");
    let token = inspect_kv_cold_tier_upgrade(&path, identity(), None, options(&path)).unwrap();
    let (kernel, report) = upgrade_kv_cold_tier(token).unwrap();
    assert_eq!(
        report.previous_authority_epoch + 1,
        report.current_authority_epoch
    );
    assert_eq!(
        report.previous_layout_digest,
        medulla_storage_schema::predecessors::KV_PRE_NAMESPACE_COLD_DIGEST
    );
    assert_eq!(
        report.current_layout_digest,
        medulla_storage::test_access::layout_digest(OwnerLayout::Kv)
    );
    drop(kernel);
    let database = Database::open(&path).unwrap();
    let read = database.begin_read().unwrap();
    let kept = read
        .open_table(KV)
        .unwrap()
        .get(("tenant-a", "kvcache-blocks/key"))
        .unwrap()
        .unwrap()
        .value()
        .to_vec();
    assert_eq!(kept, b"kept row");
    assert!(
        read.list_tables()
            .unwrap()
            .all(|table| table.name() != "eg_kvcache_cold"),
        "the retired cold table is deleted"
    );
    drop(read);
    drop(database);
    assert!(inspect_kv_cold_tier_upgrade(&path, identity(), None, options(&path)).is_err());
    StorageKernel::open_owner::<KvOwner>(&path, identity(), None).unwrap();
}

// spec: MEDULLA-DURABLE-KERNEL-R083.5
#[test]
fn kv_inspected_bytes_are_rechecked_before_the_cold_table_is_deleted() {
    let directory = private_local_tempdir();
    let path = directory.path().join("kv.redb");
    create_predecessor_owner_file(&path, identity(), &KV_BEFORE_NAMESPACE_COLD).unwrap();
    let token = inspect_kv_cold_tier_upgrade(&path, identity(), None, options(&path)).unwrap();
    write_kv_rows(&path);
    assert!(upgrade_kv_cold_tier(token).is_err());
    assert!(StorageKernel::open_owner::<KvOwner>(&path, identity(), None).is_err());
    let database = Database::open(&path).unwrap();
    let read = database.begin_read().unwrap();
    assert_eq!(read.open_table(KV_COLD).unwrap().len().unwrap(), 1);
}
