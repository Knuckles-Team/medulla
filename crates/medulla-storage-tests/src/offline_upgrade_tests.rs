//! The registry rows are declared predecessors, their refusal names the
//! operator command, classification is read-only, and every row upgrades a
//! genuine predecessor file to the current layout exactly once. Row bytes
//! across an upgrade are asserted by the operator command's tests and by each
//! upgrade's own tests.

use medulla_direct_state::direct_state::private_local_tempdir;
use medulla_storage::owner::domain::KvOwner;
use medulla_storage::owner::identity::PhysicalStoreIdentity;
use medulla_storage::owner::layout::OwnerLayout;
use medulla_storage::owner::lineage::layout_predecessors;
use medulla_storage::owner::lineage::AGENT_LIBRARY_BEFORE_MCP_CATALOG;
use medulla_storage::owner::lineage::AGENT_LIBRARY_BEFORE_RETRY_ALLOWANCES;
use medulla_storage::owner::lineage::BLOB_BEFORE_HOLDERS;
use medulla_storage::owner::lineage::GRAPH_SHARD_BEFORE_DECISION_CERTIFICATES;
use medulla_storage::owner::lineage::GRAPH_SHARD_BEFORE_OBSERVER_EVENTS;
use medulla_storage::owner::lineage::GRAPH_SHARD_BEFORE_WORK_ITEM_TRANSITIONS;
use medulla_storage::owner::lineage::GRAPH_SHARD_BEFORE_WRITE_LEDGER;
use medulla_storage::owner::lineage::JOBS_BEFORE_TASK_DEAD_LETTER;
use medulla_storage::owner::lineage::JOBS_BEFORE_TASK_QUEUE;
use medulla_storage::owner::offline_upgrade::*;
use medulla_storage::owner::persisted_layout::create_predecessor_owner_file;
use medulla_storage::owner::persisted_layout::LayoutPredecessor;
use medulla_storage::StorageKernel;
use sha2::{Digest, Sha256};
use std::path::Path;

const KV_UNDECLARED_GENERATION: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::Kv,
    label: "kv store generation that no lineage declares",
    // The ledger tables alone: neither the current Kv census (`kv`) nor the retired cold-cache
    // generation, so no lineage declares it.
    owner_tables: &[],
    data_lost: "nothing is known about it",
    file_name: "kv.redb",
};

fn identity() -> PhysicalStoreIdentity {
    PhysicalStoreIdentity::new("physical:test:offline-upgrade-registry").unwrap()
}

fn options(path: &Path) -> OfflineUpgradeInspectionOptions {
    OfflineUpgradeInspectionOptions::new(
        path.parent().unwrap().join("offline-upgrade-inspection"),
        256 * 1024 * 1024,
    )
    .unwrap()
}

fn file_digest(path: &Path) -> Vec<u8> {
    Sha256::digest(std::fs::read(path).unwrap()).to_vec()
}

fn ordinary_open(path: &Path, layout: OwnerLayout) -> Result<(), String> {
    medulla_storage::kernel::open_physical_with(
        path,
        identity(),
        None,
        layout,
        medulla_storage::StoreOpenOptions::default(),
    )
    .map(drop)
}

#[test]
fn every_registered_upgrade_starts_from_one_declared_predecessor() {
    for (index, upgrade) in OFFLINE_STORE_UPGRADES.iter().enumerate() {
        let predecessor = upgrade.predecessor;
        assert!(
            layout_predecessors(predecessor.layout).contains(predecessor),
            "{} is registered but not declared in the lineage",
            predecessor.label
        );
        assert!(
            OFFLINE_STORE_UPGRADES[..index]
                .iter()
                .all(|earlier| earlier.predecessor != predecessor),
            "{} is registered twice",
            predecessor.label
        );
        assert!(offline_upgrades_for(predecessor.layout)
            .any(|candidate| candidate.predecessor == predecessor));
    }
}

#[test]
fn the_refusal_names_the_command_only_where_an_upgrade_is_registered() {
    let dir = tempfile::tempdir().unwrap();
    for (index, upgrade) in OFFLINE_STORE_UPGRADES.iter().enumerate() {
        let predecessor = upgrade.predecessor;
        let path = dir.path().join(format!("registered-{index}"));
        create_predecessor_owner_file(&path, identity(), predecessor).unwrap();
        let before = file_digest(&path);
        let error = ordinary_open(&path, predecessor.layout).unwrap_err();
        assert!(error.starts_with(&predecessor.error_code()), "{error}");
        assert!(error.contains(OFFLINE_UPGRADE_APPLY_COMMAND), "{error}");
        assert!(!error.contains("a fresh store is created"), "{error}");
        assert!(error.ends_with(&predecessor.operator_step()), "{error}");
        assert!(upgrade
            .refusal(&path)
            .ends_with(&predecessor.operator_step()));
        assert_eq!(file_digest(&path), before, "the refusal must not write");
    }
    let path = dir.path().join("unregistered");
    create_predecessor_owner_file(&path, identity(), &BLOB_BEFORE_HOLDERS).unwrap();
    let error = ordinary_open(&path, OwnerLayout::Blob).unwrap_err();
    assert!(error.contains("move blob.redb aside"), "{error}");
    assert!(!error.contains(OFFLINE_UPGRADE_APPLY_COMMAND), "{error}");
}

#[test]
fn classification_reads_each_format_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let current = dir.path().join("current");
    drop(StorageKernel::create_owner::<KvOwner>(&current, identity(), None).unwrap());
    let registered = dir.path().join("registered");
    create_predecessor_owner_file(&registered, identity(), &AGENT_LIBRARY_BEFORE_MCP_CATALOG)
        .unwrap();
    let unregistered = dir.path().join("unregistered");
    create_predecessor_owner_file(&unregistered, identity(), &BLOB_BEFORE_HOLDERS).unwrap();
    let unknown = dir.path().join("unknown");
    create_predecessor_owner_file(&unknown, identity(), &KV_UNDECLARED_GENERATION).unwrap();
    let before: Vec<_> = [&current, &registered, &unregistered, &unknown]
        .map(|path| file_digest(path))
        .to_vec();

    assert!(matches!(
        classify_owner_store_format(&current),
        Ok(OwnerStoreFormat::Current(OwnerLayout::Kv))
    ));
    assert!(matches!(
        classify_owner_store_format(&registered),
        Ok(OwnerStoreFormat::UpgradeAvailable(upgrade))
            if *upgrade.predecessor == AGENT_LIBRARY_BEFORE_MCP_CATALOG
    ));
    assert!(matches!(
        classify_owner_store_format(&unregistered),
        Ok(OwnerStoreFormat::NoUpgrade(predecessor)) if *predecessor == BLOB_BEFORE_HOLDERS
    ));
    assert!(matches!(
        classify_owner_store_format(&unknown),
        Ok(OwnerStoreFormat::Unknown(OwnerLayout::Kv))
    ));
    assert!(classify_owner_store_format(&dir.path().join("absent")).is_err());

    let after: Vec<_> = [&current, &registered, &unregistered, &unknown]
        .map(|path| file_digest(path))
        .to_vec();
    assert_eq!(before, after, "classification must not write");
}

#[test]
fn every_registered_upgrade_runs_once_and_reaches_the_current_layout() {
    for (index, upgrade) in OFFLINE_STORE_UPGRADES.iter().enumerate() {
        let predecessor = upgrade.predecessor;
        let directory = private_local_tempdir();
        let path = directory.path().join(format!("registered-{index}"));
        create_predecessor_owner_file(&path, identity(), predecessor).unwrap();
        assert!(ordinary_open(&path, predecessor.layout).is_err());

        let inspected = upgrade
            .inspect(&path, identity(), None, options(&path))
            .unwrap();
        let report = inspected.apply().unwrap();

        assert_eq!(
            report.current_layout_digest,
            medulla_storage::test_access::layout_digest(predecessor.layout)
        );
        assert_ne!(report.previous_layout_digest, report.current_layout_digest);
        assert_eq!(
            report.previous_authority_epoch + 1,
            report.current_authority_epoch
        );
        assert!(matches!(
            classify_owner_store_format(&path),
            Ok(OwnerStoreFormat::Current(layout)) if layout == predecessor.layout
        ));
        assert!(upgrade
            .inspect(&path, identity(), None, options(&path))
            .is_err());
        ordinary_open(&path, predecessor.layout).unwrap();
    }
}

// spec: MEDULLA-DECISION-ENGINE-R036.105.1
#[test]
fn graph_shard_upgrade_creates_empty_decision_certificate_table() {
    use medulla_storage::owner::graph_shard::{
        NODES, XSHARD_DECISION, XSHARD_DECISION_CERTIFICATE,
    };
    use redb::{ReadableDatabase, ReadableTableMetadata};

    let predecessor = &GRAPH_SHARD_BEFORE_DECISION_CERTIFICATES;
    let upgrade = registered_offline_upgrade(predecessor).expect("a registered upgrade");

    // Every pre-existing row survives, and a pre-upgrade decision row stays a
    // row (it is legacy evidence, not certified evidence).
    let directory = private_local_tempdir();
    let path = directory.path().join("graph-upgrade");
    create_predecessor_owner_file(&path, identity(), predecessor).unwrap();
    {
        let database = redb::Database::open(&path).unwrap();
        let write = database.begin_write().unwrap();
        write
            .open_table(NODES)
            .unwrap()
            .insert(("graph-a", "node-a"), b"kept node".as_slice())
            .unwrap();
        write
            .open_table(XSHARD_DECISION)
            .unwrap()
            .insert("txn-legacy", 1u8)
            .unwrap();
        write.commit().unwrap();
    }
    let inspected = upgrade
        .inspect(&path, identity(), None, options(&path))
        .unwrap();
    inspected.apply().unwrap();
    let database = redb::Database::open(&path).unwrap();
    let read = database.begin_read().unwrap();
    assert_eq!(
        read.open_table(NODES)
            .unwrap()
            .get(("graph-a", "node-a"))
            .unwrap()
            .unwrap()
            .value(),
        b"kept node"
    );
    let decisions = read.open_table(XSHARD_DECISION).unwrap();
    assert_eq!(decisions.len().unwrap(), 1);
    assert_eq!(decisions.get("txn-legacy").unwrap().unwrap().value(), 1u8);
    assert_eq!(
        read.open_table(XSHARD_DECISION_CERTIFICATE)
            .unwrap()
            .len()
            .unwrap(),
        0,
        "the new table is created empty"
    );
    drop(read);
    drop(database);
    ordinary_open(&path, predecessor.layout).unwrap();

    // A source changed between inspection and apply refuses, and the file
    // stays a predecessor.
    let changed = directory.path().join("graph-changed");
    create_predecessor_owner_file(&changed, identity(), predecessor).unwrap();
    let inspected = upgrade
        .inspect(&changed, identity(), None, options(&changed))
        .unwrap();
    {
        let database = redb::Database::open(&changed).unwrap();
        let write = database.begin_write().unwrap();
        write
            .open_table(NODES)
            .unwrap()
            .insert(
                ("graph-a", "node-b"),
                b"changed after inspection".as_slice(),
            )
            .unwrap();
        write.commit().unwrap();
    }
    assert!(inspected.apply().is_err());
    assert!(ordinary_open(&changed, predecessor.layout).is_err());
}

// spec: MEDULLA-IDENTITY-R700.7
#[test]
fn graph_shard_upgrade_creates_empty_write_ledger_tables() {
    use medulla_storage::owner::graph_shard::{GRAPH_CREATOR, NODES, WRITE_DAYS};
    use redb::{ReadableDatabase, ReadableTableMetadata};

    let predecessor = &GRAPH_SHARD_BEFORE_WRITE_LEDGER;
    let upgrade = registered_offline_upgrade(predecessor).expect("a registered upgrade");
    let directory = private_local_tempdir();
    let path = directory.path().join("graph-upgrade");
    create_predecessor_owner_file(&path, identity(), predecessor).unwrap();
    {
        let database = redb::Database::open(&path).unwrap();
        let write = database.begin_write().unwrap();
        write
            .open_table(NODES)
            .unwrap()
            .insert(("graph-a", "node-a"), b"kept node".as_slice())
            .unwrap();
        write.commit().unwrap();
    }
    let inspected = upgrade
        .inspect(&path, identity(), None, options(&path))
        .unwrap();
    inspected.apply().unwrap();
    let database = redb::Database::open(&path).unwrap();
    let read = database.begin_read().unwrap();
    assert_eq!(
        read.open_table(NODES)
            .unwrap()
            .get(("graph-a", "node-a"))
            .unwrap()
            .unwrap()
            .value(),
        b"kept node"
    );
    assert_eq!(read.open_table(WRITE_DAYS).unwrap().len().unwrap(), 0);
    assert_eq!(read.open_table(GRAPH_CREATOR).unwrap().len().unwrap(), 0);
    drop(read);
    drop(database);
    ordinary_open(&path, predecessor.layout).unwrap();
}

// spec: MEDULLA-DURABLE-KERNEL-R028.2.1
#[test]
fn graph_shard_upgrade_creates_empty_work_item_transitions_table() {
    use medulla_storage::owner::graph_shard::{NODES, WORK_ITEM_TRANSITIONS};
    use redb::{ReadableDatabase, ReadableTableMetadata};

    let predecessor = &GRAPH_SHARD_BEFORE_WORK_ITEM_TRANSITIONS;
    let upgrade = registered_offline_upgrade(predecessor).expect("a registered upgrade");
    let directory = private_local_tempdir();
    let path = directory.path().join("graph-upgrade");
    create_predecessor_owner_file(&path, identity(), predecessor).unwrap();
    {
        let database = redb::Database::open(&path).unwrap();
        let write = database.begin_write().unwrap();
        write
            .open_table(NODES)
            .unwrap()
            .insert(("graph-a", "node-a"), b"kept node".as_slice())
            .unwrap();
        write.commit().unwrap();
    }
    let inspected = upgrade
        .inspect(&path, identity(), None, options(&path))
        .unwrap();
    inspected.apply().unwrap();
    let database = redb::Database::open(&path).unwrap();
    let read = database.begin_read().unwrap();
    assert_eq!(
        read.open_table(NODES)
            .unwrap()
            .get(("graph-a", "node-a"))
            .unwrap()
            .unwrap()
            .value(),
        b"kept node"
    );
    // History starts at the first write after the upgrade: the table is created empty.
    assert_eq!(
        read.open_table(WORK_ITEM_TRANSITIONS)
            .unwrap()
            .len()
            .unwrap(),
        0
    );
    drop(read);
    drop(database);
    ordinary_open(&path, predecessor.layout).unwrap();
}

// spec: MEDULLA-IDENTITY-R023.16
#[test]
fn graph_shard_upgrade_creates_empty_observer_events_table() {
    use medulla_storage::owner::graph_shard::{NODES, OBSERVER_EVENTS};
    use redb::{ReadableDatabase, ReadableTableMetadata};

    let predecessor = &GRAPH_SHARD_BEFORE_OBSERVER_EVENTS;
    let upgrade = registered_offline_upgrade(predecessor).expect("a registered upgrade");
    let directory = private_local_tempdir();
    let path = directory.path().join("graph-upgrade");
    create_predecessor_owner_file(&path, identity(), predecessor).unwrap();
    {
        let database = redb::Database::open(&path).unwrap();
        let write = database.begin_write().unwrap();
        write
            .open_table(NODES)
            .unwrap()
            .insert(("graph-a", "node-a"), b"kept node".as_slice())
            .unwrap();
        write.commit().unwrap();
    }
    let inspected = upgrade
        .inspect(&path, identity(), None, options(&path))
        .unwrap();
    inspected.apply().unwrap();
    let database = redb::Database::open(&path).unwrap();
    let read = database.begin_read().unwrap();
    assert_eq!(
        read.open_table(NODES)
            .unwrap()
            .get(("graph-a", "node-a"))
            .unwrap()
            .unwrap()
            .value(),
        b"kept node"
    );
    // The log starts at the first event after the upgrade: the table is created empty.
    assert_eq!(read.open_table(OBSERVER_EVENTS).unwrap().len().unwrap(), 0);
    drop(read);
    drop(database);
    ordinary_open(&path, predecessor.layout).unwrap();
}

// spec: MEDULLA-DECISION-ENGINE-R113.3.1.1
#[test]
fn agent_library_upgrade_creates_empty_retry_allowance_table() {
    use medulla_storage::owner::domain::AgentLibraryOwner;
    use medulla_storage::owner::registry::{AGENT_LIBRARY_REVISIONS, DECISION_RETRY_ALLOWANCES};
    use redb::{ReadableDatabase, ReadableTableMetadata};

    let upgrade = registered_offline_upgrade(&AGENT_LIBRARY_BEFORE_RETRY_ALLOWANCES)
        .expect("the retry-allowance generation has a registered upgrade");
    let directory = private_local_tempdir();
    let path = directory.path().join("agent_library.redb");
    create_predecessor_owner_file(&path, identity(), &AGENT_LIBRARY_BEFORE_RETRY_ALLOWANCES)
        .unwrap();
    {
        let database = redb::Database::open(&path).unwrap();
        let write = database.begin_write().unwrap();
        write
            .open_table(AGENT_LIBRARY_REVISIONS)
            .unwrap()
            .insert(("tenant-a", "agent-a", 1), &b"kept revision"[..])
            .unwrap();
        write.commit().unwrap();
    }
    // An ordinary open refuses the predecessor by its named code.
    let refusal = StorageKernel::open_owner::<AgentLibraryOwner>(&path, identity(), None)
        .err()
        .expect("a predecessor must not open");
    assert!(
        refusal.starts_with("AGENT_LIBRARY_FORMAT_UPGRADE_REQUIRED"),
        "{refusal}"
    );
    let report = upgrade
        .inspect(&path, identity(), None, options(&path))
        .unwrap()
        .apply()
        .unwrap();
    assert_eq!(
        report.current_layout_digest,
        medulla_storage::test_access::layout_digest(OwnerLayout::AgentLibrary)
    );
    assert_eq!(
        report.previous_layout_digest,
        medulla_storage::owner::lineage::AGENT_LIBRARY_PRE_RETRY_ALLOWANCES_DIGEST
    );
    let database = redb::Database::open(&path).unwrap();
    let read = database.begin_read().unwrap();
    assert_eq!(
        read.open_table(DECISION_RETRY_ALLOWANCES)
            .unwrap()
            .len()
            .unwrap(),
        0
    );
    let kept = read
        .open_table(AGENT_LIBRARY_REVISIONS)
        .unwrap()
        .get(("tenant-a", "agent-a", 1))
        .unwrap()
        .unwrap()
        .value()
        .to_vec();
    assert_eq!(kept, b"kept revision");
    drop(read);
    drop(database);
    StorageKernel::open_owner::<AgentLibraryOwner>(&path, identity(), None).unwrap();
}

// spec: MEDULLA-INGEST-WORKER-R001.4.1
#[test]
fn jobs_upgrade_creates_empty_task_queue_tables() {
    use medulla_storage::owner::domain::JobsOwner;
    use medulla_storage::owner::registry::{TASK_QUEUE_OLDEST, TASK_QUEUE_TOTALS};
    use redb::{ReadableDatabase, ReadableTableMetadata};

    let upgrade = registered_offline_upgrade(&JOBS_BEFORE_TASK_QUEUE)
        .expect("the pre-task-queue jobs generation has a registered upgrade");
    let directory = private_local_tempdir();
    let path = directory.path().join("jobs.redb");
    create_predecessor_owner_file(&path, identity(), &JOBS_BEFORE_TASK_QUEUE).unwrap();
    // An ordinary open refuses the predecessor.
    assert!(StorageKernel::open_owner::<JobsOwner>(&path, identity(), None).is_err());
    let report = upgrade
        .inspect(&path, identity(), None, options(&path))
        .unwrap()
        .apply()
        .unwrap();
    assert_eq!(
        report.current_layout_digest,
        medulla_storage::test_access::layout_digest(OwnerLayout::Jobs)
    );
    assert_eq!(
        report.previous_layout_digest,
        medulla_storage::owner::lineage::JOBS_PRE_TASK_QUEUE_DIGEST
    );
    let database = redb::Database::open(&path).unwrap();
    let read = database.begin_read().unwrap();
    assert_eq!(
        read.open_table(TASK_QUEUE_TOTALS).unwrap().len().unwrap(),
        0
    );
    assert_eq!(
        read.open_table(TASK_QUEUE_OLDEST).unwrap().len().unwrap(),
        0
    );
    drop(read);
    drop(database);
    StorageKernel::open_owner::<JobsOwner>(&path, identity(), None).unwrap();
}

// spec: MEDULLA-INGEST-WORKER-R001.9
#[test]
fn jobs_upgrade_creates_empty_dead_letter_table() {
    use medulla_storage::owner::domain::JobsOwner;
    use medulla_storage::owner::registry::TASK_DEAD_LETTERS;
    use redb::{ReadableDatabase, ReadableTableMetadata};

    let upgrade = registered_offline_upgrade(&JOBS_BEFORE_TASK_DEAD_LETTER)
        .expect("the pre-dead-letter jobs generation has a registered upgrade");
    let directory = private_local_tempdir();
    let path = directory.path().join("jobs.redb");
    create_predecessor_owner_file(&path, identity(), &JOBS_BEFORE_TASK_DEAD_LETTER).unwrap();
    assert!(StorageKernel::open_owner::<JobsOwner>(&path, identity(), None).is_err());
    let report = upgrade
        .inspect(&path, identity(), None, options(&path))
        .unwrap()
        .apply()
        .unwrap();
    assert_eq!(
        report.current_layout_digest,
        medulla_storage::test_access::layout_digest(OwnerLayout::Jobs)
    );
    assert_eq!(
        report.previous_layout_digest,
        medulla_storage::owner::lineage::JOBS_PRE_TASK_DEAD_LETTER_DIGEST
    );
    let database = redb::Database::open(&path).unwrap();
    let read = database.begin_read().unwrap();
    assert_eq!(
        read.open_table(TASK_DEAD_LETTERS).unwrap().len().unwrap(),
        0
    );
    drop(read);
    drop(database);
    StorageKernel::open_owner::<JobsOwner>(&path, identity(), None).unwrap();
}

// spec: MEDULLA-IDENTITY-R765.6
#[test]
fn the_owner_upgrade_records_every_tenant_graph_once_and_is_a_no_op_on_the_second_run() {
    use medulla_persistence_ops::store_upgrade::record_tenant_graph_owners;
    use medulla_protocol_types_result_contract::support_04::GraphType;
    use medulla_store::redb_store::shard::Shard;
    use medulla_store::redb_store::store_read::{
        decode_meta_record, write_graph_meta_with_incarnation, GraphMetaRecord,
    };
    use medulla_store::redb_store::{sanitize, GRAPH_META};
    use redb::ReadableTable;
    use std::collections::HashMap;

    /// The store of a deployment that predates the recorded ownership: every
    /// graph_meta row as the engine's own durable writer left it, without an
    /// owner field.
    fn plant_store(path: &Path, graphs: &[(&str, GraphType, &str)]) {
        let shard = Shard::open(path).unwrap();
        for (name, graph_type, incarnation) in graphs {
            write_graph_meta_with_incarnation(
                &shard,
                &sanitize(name),
                name,
                *graph_type,
                incarnation,
            )
            .unwrap();
        }
    }

    fn rows_of(path: &Path) -> HashMap<String, GraphMetaRecord> {
        let shard = Shard::open(path).unwrap();
        let control = shard.control_read().unwrap();
        let catalog = control.open_owner_table(GRAPH_META).unwrap();
        let mut rows = HashMap::new();
        for row in catalog.iter().unwrap() {
            let (key, value) = row.unwrap();
            let record = decode_meta_record(key.value(), value.value()).unwrap();
            rows.insert(record.name.clone(), record);
        }
        rows
    }

    let directory = private_local_tempdir();
    let path = directory.path().join("graph-0.redb");
    // The canonical `tenant__<slug>__<base>` forms of two tenants — the
    // packaged-default base and the literal `"default"` — plus one graph that
    // is not a tenant graph at all and must be left as it is.
    let planted = [
        (
            "tenant__acme__default",
            GraphType::Agent,
            "incarnation:acme",
        ),
        (
            "tenant__bravo____commons__",
            GraphType::Agent,
            "incarnation:bravo",
        ),
        ("plain-graph", GraphType::Global, "incarnation:plain"),
    ];
    plant_store(&path, &planted);

    // The upgrade records every existing tenant graph from its canonical
    // name, once: the two tenant graphs are rewritten with their owning
    // tenant, the non-tenant graph is not.
    assert_eq!(record_tenant_graph_owners(&path).unwrap(), 2);
    let rows = rows_of(&path);
    let acme = rows.get("tenant__acme__default").unwrap();
    assert_eq!(acme.graph_type, GraphType::Tenant);
    assert_eq!(acme.owner.as_deref(), Some("acme"));
    assert_eq!(
        acme.incarnation_id, "incarnation:acme",
        "the row's durable identity is preserved"
    );
    let bravo = rows.get("tenant__bravo____commons__").unwrap();
    assert_eq!(bravo.graph_type, GraphType::Tenant);
    assert_eq!(bravo.owner.as_deref(), Some("bravo"));
    let plain = rows.get("plain-graph").unwrap();
    assert_eq!(plain.graph_type, GraphType::Global);
    assert_eq!(plain.owner, None, "a non-tenant graph keeps its record");

    // The second run is a no-op: every entry already records its owning
    // tenant, so the store is left byte-identical.
    let before = file_digest(&path);
    assert_eq!(record_tenant_graph_owners(&path).unwrap(), 0);
    assert_eq!(file_digest(&path), before, "the second run writes nothing");

    // A name that claims the tenant prefix without a canonical form refuses
    // the step rather than guessing an owning tenant: the store keeps its
    // records byte-identical.
    let corrupt = directory.path().join("graph-corrupt.redb");
    plant_store(
        &corrupt,
        &[("tenant__broken", GraphType::Agent, "incarnation:broken")],
    );
    let before = file_digest(&corrupt);
    let error = record_tenant_graph_owners(&corrupt).unwrap_err();
    assert!(error.contains("tenant__broken"), "{error}");
    assert_eq!(
        file_digest(&corrupt),
        before,
        "a refused step writes nothing"
    );
}
