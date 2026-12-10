use crate::lineage_fixtures;
use crate::lineage_fixtures::{
    recorded_identity, RecordedLayout, BEFORE_AUDIT_REQUESTS, BEFORE_ENRICHMENT,
};
use medulla_direct_state::direct_state::private_local_tempdir;
use medulla_storage::owner::agent_library_upgrade::*;
use medulla_storage::owner::domain::AgentLibraryOwner;
use medulla_storage::owner::domain::GraphShardOwner;
use medulla_storage::owner::domain::KvOwner;
use medulla_storage::owner::graph_shard::{AUDIT_CHAIN, AUDIT_REQUESTS, NODES};
use medulla_storage::owner::identity::PhysicalStoreIdentity;
use medulla_storage::owner::layout::layout_digest_over;
use medulla_storage::owner::layout::OwnerLayout;
use medulla_storage::owner::lineage::AGENT_LIBRARY_BEFORE_MCP_CATALOG;
use medulla_storage::owner::lineage::GRAPH_SHARD_BEFORE_CURRENT_PLANS;
use medulla_storage::owner::lineage::KV_BEFORE_NAMESPACE_COLD;
use medulla_storage::owner::persisted_layout::create_predecessor_owner_file;
use medulla_storage::owner::persisted_layout::LayoutPredecessor;
use medulla_storage::owner::registry::{
    AGENT_LIBRARY_REVISIONS, KV, KV_COLD, MCP_CATALOG_CONFIGS, MCP_CATALOG_SCOPES,
};
use medulla_storage::physical::manifest::TableOwnership;
use medulla_storage::StorageKernel;
use redb::Database;
use redb::{ReadableDatabase, ReadableTableMetadata};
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
        medulla_storage::owner::lineage::AGENT_LIBRARY_PRE_MCP_CATALOG_DIGEST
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

/// One graph-shard generation that has an offline upgrade: the manifest and
/// census its build recorded, and the tables the upgrade must create.
struct GraphGeneration {
    recorded: &'static str,
    source: GraphShardSource,
    added: &'static [&'static str],
}

const GRAPH_GENERATIONS: [GraphGeneration; 2] = [
    GraphGeneration {
        recorded: BEFORE_ENRICHMENT,
        source: GraphShardSource::BeforeEnrichment,
        added: &[
            "repository_enrichment_budgets",
            "repository_enrichment_policy_revisions",
            "repository_enrichment_supersessions",
            "repository_enrichment_parks",
            "audit_requests",
            "work_item_current_plans",
            "work_item_run_checkpoints",
            "work_item_effect_receipts",
            "work_item_admitted_requests",
            "xshard_decision_certificate",
            "write_days",
            "graph_creator",
            "work_item_transitions",
            "observer_events",
        ],
    },
    GraphGeneration {
        recorded: BEFORE_AUDIT_REQUESTS,
        source: GraphShardSource::BeforeAuditRequests,
        added: &[
            "audit_requests",
            "work_item_current_plans",
            "work_item_run_checkpoints",
            "work_item_effect_receipts",
            "work_item_admitted_requests",
            "xshard_decision_certificate",
            "write_days",
            "graph_creator",
            "work_item_transitions",
            "observer_events",
        ],
    },
];

const NODE_KEY: (&str, &str) = ("graph-a", "node-a");
const AUDIT_KEY: (&str, u64) = ("graph-a", 0);

impl GraphGeneration {
    fn identity(&self) -> PhysicalStoreIdentity {
        recorded_identity(self.recorded)
    }

    /// A file of this generation holding one node and one audit-chain entry,
    /// proven byte-identical in manifest and census to the recorded build
    /// before any row is added.
    fn create_with_rows(&self, path: &Path) {
        let predecessor =
            medulla_storage::test_access::graph_shard_declared_generation(self.source);
        create_predecessor_owner_file(path, self.identity(), predecessor).unwrap();
        assert_eq!(
            RecordedLayout::read(path),
            RecordedLayout::parse(self.recorded)
        );
        let database = Database::open(path).unwrap();
        let write = database.begin_write().unwrap();
        write
            .open_table(NODES)
            .unwrap()
            .insert(NODE_KEY, b"preserved node".as_slice())
            .unwrap();
        write
            .open_table(AUDIT_CHAIN)
            .unwrap()
            .insert(AUDIT_KEY, b"preserved audit entry".as_slice())
            .unwrap();
        write.commit().unwrap();
    }

    fn inspect(&self, path: &Path) -> Result<ValidatedGraphShardUpgrade, String> {
        inspect_graph_shard_upgrade(path, self.identity(), None, options(path), self.source)
    }

    fn open(&self, path: &Path) -> Result<StorageKernel, String> {
        StorageKernel::open_owner::<GraphShardOwner>(path, self.identity(), None)
    }
}

fn assert_rows_survived_and_tables_were_added(path: &Path, added: &[&str]) {
    let database = Database::open(path).unwrap();
    let read = database.begin_read().unwrap();
    let nodes = read.open_table(NODES).unwrap();
    assert_eq!(
        nodes.get(NODE_KEY).unwrap().unwrap().value(),
        b"preserved node"
    );
    let audit = read.open_table(AUDIT_CHAIN).unwrap();
    assert_eq!(
        audit.get(AUDIT_KEY).unwrap().unwrap().value(),
        b"preserved audit entry"
    );
    let present: Vec<String> = read
        .list_tables()
        .unwrap()
        .map(|table| table.name().to_string())
        .collect();
    for name in added {
        assert!(present.iter().any(|table| table == name), "{name}");
    }
    assert_eq!(read.open_table(AUDIT_REQUESTS).unwrap().len().unwrap(), 0);
}

/// The table contracts the upgrader accepts for each generation are exactly
/// the ones the recorded build persisted, and hash to its frozen digest.
#[test]
fn frozen_graph_predecessor_contracts_match_the_recorded_manifests() {
    for generation in &GRAPH_GENERATIONS {
        let recorded = RecordedLayout::parse(generation.recorded).manifest();
        let target = UpgradeTarget::GraphShard(generation.source);
        assert_eq!(
            recorded.layout_digest,
            medulla_storage::test_access::graph_shard_frozen_digest(generation.source)
        );
        let contracts = contracts_for(&recorded, target).unwrap();
        assert_eq!(contracts, recorded.tables);
        assert_eq!(
            layout_digest_over(OwnerLayout::GraphShard, &contracts),
            medulla_storage::test_access::graph_shard_frozen_digest(generation.source)
        );
    }
}

/// A store at each recorded layout is refused by the ordinary open, upgraded
/// in place by the explicit offline upgrade with every row kept, gains the
/// tables it lacked, and then opens normally. The upgrade does not run twice.
#[test]
fn graph_upgrades_preserve_rows_add_the_missing_tables_and_run_once() {
    for generation in &GRAPH_GENERATIONS {
        let directory = private_local_tempdir();
        let path = directory.path().join("graph-0.redb");
        generation.create_with_rows(&path);
        let refusal = generation.open(&path).err().unwrap();
        assert!(
            refusal.starts_with("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED: "),
            "{refusal}"
        );
        let token = generation.inspect(&path).unwrap();
        let (kernel, report) = upgrade_graph_shard(token).unwrap();
        assert_eq!(
            report.previous_layout_digest,
            medulla_storage::test_access::graph_shard_frozen_digest(generation.source)
        );
        assert_eq!(
            report.current_layout_digest,
            medulla_storage::test_access::layout_digest(OwnerLayout::GraphShard)
        );
        assert_eq!(
            report.previous_authority_epoch + 1,
            report.current_authority_epoch
        );
        drop(kernel);
        assert_rows_survived_and_tables_were_added(&path, generation.added);
        assert!(generation.inspect(&path).is_err());
        generation.open(&path).unwrap();
    }
}

/// An inspection accepts only the generation it names, and a graph upgrade is
/// not finished with another store's token.
#[test]
fn a_graph_upgrade_refuses_another_generation_and_another_stores_token() {
    let [older, newer] = &GRAPH_GENERATIONS;
    let directory = private_local_tempdir();
    let old_path = directory.path().join("graph-0.redb");
    let new_path = directory.path().join("graph-1.redb");
    older.create_with_rows(&old_path);
    newer.create_with_rows(&new_path);
    for (path, wrong) in [(&old_path, newer.source), (&new_path, older.source)] {
        let inspected =
            inspect_graph_shard_upgrade(path, older.identity(), None, options(path), wrong);
        assert!(inspected.is_err(), "{wrong:?}");
    }
    let library = directory.path().join("agent_library.redb");
    create_predecessor_owner_file(&library, identity(), &AGENT_LIBRARY_BEFORE_MCP_CATALOG).unwrap();
    let token =
        inspect_agent_library_mcp_catalog_upgrade(&library, identity(), None, options(&library))
            .unwrap();
    assert!(upgrade_graph_shard(token).is_err());
    assert!(StorageKernel::open_owner::<AgentLibraryOwner>(&library, identity(), None).is_err());
}

/// Both private-snapshot generations must reject ordinary opens and preserve
/// unrelated native rows when their explicitly named predecessor is upgraded.
fn assert_graph_upgrade_preserves_rows<K: redb::Key + 'static>(
    predecessor: &LayoutPredecessor,
    expected_digest: [u8; 32],
    source: GraphShardSource,
    added: redb::TableDefinition<'_, K, &[u8]>,
) {
    let directory = private_local_tempdir();
    let path = directory.path().join("graph-snapshot-predecessor.redb");
    create_predecessor_owner_file(&path, identity(), predecessor).unwrap();
    let recorded = RecordedLayout::read(&path);
    assert_eq!(recorded.manifest().layout_digest, expected_digest);
    let database = Database::open(&path).unwrap();
    let write = database.begin_write().unwrap();
    write
        .open_table(NODES)
        .unwrap()
        .insert(NODE_KEY, b"preserved native row".as_slice())
        .unwrap();
    write.commit().unwrap();
    drop(database);
    let refused = StorageKernel::open_owner::<GraphShardOwner>(&path, identity(), None)
        .err()
        .expect("normal open refuses old layout");
    assert!(refused.starts_with("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED:"));
    let token =
        inspect_graph_shard_upgrade(&path, identity(), None, options(&path), source).unwrap();
    drop(upgrade_graph_shard(token).unwrap());
    drop(StorageKernel::open_owner::<GraphShardOwner>(&path, identity(), None).unwrap());
    let database = Database::open(&path).unwrap();
    let read = database.begin_read().unwrap();
    assert_eq!(
        read.open_table(NODES)
            .unwrap()
            .get(NODE_KEY)
            .unwrap()
            .unwrap()
            .value(),
        b"preserved native row"
    );
    assert_eq!(read.open_table(added).unwrap().len().unwrap(), 0);
}

// spec: MEDULLA-DURABLE-KERNEL-R028.5
#[test]
fn current_plan_upgrade_preserves_existing_graph_rows() {
    assert_graph_upgrade_preserves_rows(
        &medulla_storage::owner::lineage::GRAPH_SHARD_BEFORE_CURRENT_PLANS,
        medulla_storage::owner::lineage::GRAPH_SHARD_PRE_CURRENT_PLANS_DIGEST,
        GraphShardSource::BeforeCurrentPlans,
        medulla_storage::owner::graph_shard::CURRENT_PLANS,
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R028.1.1
#[test]
fn checkpoint_upgrade_preserves_existing_graph_rows() {
    assert_graph_upgrade_preserves_rows(
        &medulla_storage::owner::lineage::GRAPH_SHARD_BEFORE_RUN_CHECKPOINTS,
        medulla_storage::owner::lineage::GRAPH_SHARD_PRE_RUN_CHECKPOINTS_DIGEST,
        GraphShardSource::BeforeRunCheckpoints,
        medulla_storage::owner::graph_shard::RUN_CHECKPOINTS,
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R820.4
#[test]
fn effect_receipt_upgrade_preserves_existing_graph_rows() {
    assert_graph_upgrade_preserves_rows(
        &medulla_storage::owner::lineage::GRAPH_SHARD_BEFORE_EFFECT_RECEIPTS,
        medulla_storage::owner::lineage::GRAPH_SHARD_PRE_EFFECT_RECEIPTS_DIGEST,
        GraphShardSource::BeforeEffectReceipts,
        medulla_storage::owner::graph_shard::EFFECT_RECEIPTS,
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
        medulla_storage::owner::lineage::KV_PRE_NAMESPACE_COLD_DIGEST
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
        medulla_storage::owner::lineage::KV_PRE_NAMESPACE_COLD_DIGEST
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
