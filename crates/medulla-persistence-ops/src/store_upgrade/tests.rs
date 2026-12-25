//! The command against genuine predecessor files in disposable directories:
//! what each verb reports, that an upgrade keeps the exact row bytes and runs
//! once, what is refused, and that nothing the command does not upgrade is
//! ever written.

use super::discover::served_identity;
use super::*;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::agent_library::AGENT_LIBRARY_FILE;
use medulla_persistence_shardops::durable_stores::AGENT_LIBRARY_PHYSICAL_STORE;
use medulla_storage::{
    create_predecessor_owner_file, AgentLibraryOwner, GraphShardOwner, LayoutPredecessor,
    OwnerLayout, StorageKernel, AGENT_LIBRARY_BEFORE_MCP_CATALOG, AGENT_LIBRARY_REVISIONS,
    BLOB_BEFORE_HOLDERS, GRAPH_SHARD_BEFORE_AUDIT_REQUESTS, GRAPH_SHARD_BEFORE_EFFECT_RECEIPTS,
    GRAPH_SHARD_BEFORE_ENRICHMENT, OFFLINE_STORE_UPGRADES,
};
use medulla_store::redb_layout::shard_filename;
use medulla_store::redb_store::shard::SHARD_PHYSICAL_STORE;
use medulla_store::redb_store::NODES;
use redb::ReadableDatabase;
use sha2::{Digest, Sha256};

/// A key-value file holding only its cold-cache table: no build ever wrote
/// one, so its layout digest is outside every lineage.
const KV_COLD_CACHE_ONLY: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::Kv,
    label: "key-value file with only the cold-cache table",
    owner_tables: &["eg_kvcache_cold"],
    data_lost: "not applicable: no build wrote this file",
    file_name: "kv.redb",
};
const STRAY: redb::TableDefinition<&str, &[u8]> = redb::TableDefinition::new("stray_table");

/// A private data directory on local disk, under this package's build output.
pub(super) fn data_dir() -> tempfile::TempDir {
    let parent = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    std::fs::create_dir_all(&parent).unwrap();
    tempfile::Builder::new()
        .prefix("store-upgrade-test-")
        .tempdir_in(parent)
        .unwrap()
}

pub(super) fn identity(name: &str) -> PhysicalStoreIdentity {
    PhysicalStoreIdentity::new(name).unwrap()
}

/// The check with the default staging directory and budget.
pub(super) fn inspect(dir: &Path) -> Report {
    super::inspect(dir, &ApplyOptions::default())
}

pub(super) fn file_digest(path: &Path) -> Vec<u8> {
    Sha256::digest(std::fs::read(path).unwrap()).to_vec()
}

pub(super) fn confirmed() -> ApplyOptions {
    ApplyOptions {
        confirm: true,
        ..ApplyOptions::default()
    }
}

pub(super) fn put<K: redb::Key + 'static>(
    path: &Path,
    table: redb::TableDefinition<K, &'static [u8]>,
    key: K::SelfType<'_>,
    value: &[u8],
) {
    let database = redb::Database::open(path).unwrap();
    let write = database.begin_write().unwrap();
    write.open_table(table).unwrap().insert(key, value).unwrap();
    write.commit().unwrap();
}

pub(super) fn get<K: redb::Key + 'static>(
    path: &Path,
    table: redb::TableDefinition<K, &'static [u8]>,
    key: K::SelfType<'_>,
) -> Vec<u8> {
    let database = redb::Database::open(path).unwrap();
    let read = database.begin_read().unwrap();
    let table = read.open_table(table).unwrap();
    let row = table.get(key).unwrap().expect("the row is present");
    row.value().to_vec()
}

/// A predecessor Agent Library with one revision row.
pub(super) fn old_agent_library(dir: &Path) -> std::path::PathBuf {
    let path = dir.join(AGENT_LIBRARY_FILE);
    create_predecessor_owner_file(
        &path,
        identity(AGENT_LIBRARY_PHYSICAL_STORE),
        &AGENT_LIBRARY_BEFORE_MCP_CATALOG,
    )
    .unwrap();
    put(
        &path,
        AGENT_LIBRARY_REVISIONS,
        ("tenant-a", "agent-a", 1),
        b"kept agent revision",
    );
    path
}

/// A predecessor graph shard, of the generation every existing shard has,
/// with one node row.
pub(super) fn old_graph_shard(dir: &Path) -> std::path::PathBuf {
    old_graph_shard_of(dir, 0, &GRAPH_SHARD_BEFORE_AUDIT_REQUESTS)
}

fn old_graph_shard_of(
    dir: &Path,
    index: usize,
    predecessor: &LayoutPredecessor,
) -> std::path::PathBuf {
    let path = dir.join(shard_filename(index));
    create_predecessor_owner_file(&path, identity(SHARD_PHYSICAL_STORE), predecessor).unwrap();
    put(&path, NODES, ("graph-a", "node-a"), b"kept node");
    path
}

pub(super) fn statuses(report: &Report) -> Vec<(&str, StoreStatus)> {
    report
        .stores
        .iter()
        .map(|store| (store.file.as_str(), store.outcome))
        .collect()
}

fn summary(report: &Report) -> serde_json::Value {
    let rendered = report.render();
    serde_json::from_str(rendered.lines().last().unwrap()).unwrap()
}

#[test]
fn every_registered_upgrade_is_one_the_command_can_run() {
    for upgrade in OFFLINE_STORE_UPGRADES {
        let layout = upgrade.predecessor.layout;
        if layout == OwnerLayout::Sql && !cfg!(feature = "query") {
            continue;
        }
        // A semantic index tenant file's identity names the file itself.
        assert!(
            served_identity(layout).is_some() || layout == OwnerLayout::SemanticIndex,
            "{} is registered, but this command knows no physical identity for a {} store",
            upgrade.predecessor.label,
            layout.canonical_name()
        );
    }
}

#[test]
fn inspect_finds_nothing_to_do_on_current_stores_and_writes_nothing() {
    let dir = data_dir();
    let library = dir.path().join(AGENT_LIBRARY_FILE);
    let shard = dir.path().join(shard_filename(0));
    drop(
        StorageKernel::create_owner::<AgentLibraryOwner>(
            &library,
            identity(AGENT_LIBRARY_PHYSICAL_STORE),
            None,
        )
        .unwrap(),
    );
    drop(
        StorageKernel::create_owner::<GraphShardOwner>(
            &shard,
            identity(SHARD_PHYSICAL_STORE),
            None,
        )
        .unwrap(),
    );
    let before = (file_digest(&library), file_digest(&shard));
    // The setup's graceful closes leave clean-shutdown markers beside each
    // store (MEDULLA-DURABLE-KERNEL-R006.3); inspect must add or remove nothing.
    let entries_before = entry_names(dir.path());

    let report = inspect(dir.path());

    assert_eq!(report.exit_code, EXIT_NOTHING_TO_DO, "{}", report.render());
    assert_eq!(report.outcome, "nothing_to_do");
    assert_eq!(
        statuses(&report),
        [
            ("graph-0.redb", StoreStatus::Current),
            (AGENT_LIBRARY_FILE, StoreStatus::Current)
        ]
    );
    assert_eq!(before, (file_digest(&library), file_digest(&shard)));
    assert_eq!(
        entry_names(dir.path()),
        entries_before,
        "inspect created something in the data directory"
    );
}

/// Every entry name in `dir`, sorted, so a test can prove an operation added
/// or removed nothing.
fn entry_names(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn inspect_reports_an_available_upgrade_without_changing_the_store() {
    let dir = data_dir();
    let library = old_agent_library(dir.path());
    let before = file_digest(&library);

    let report = inspect(dir.path());

    assert_eq!(report.exit_code, EXIT_NOTHING_TO_DO, "{}", report.render());
    assert_eq!(
        statuses(&report),
        [(AGENT_LIBRARY_FILE, StoreStatus::UpgradeAvailable)]
    );
    assert_eq!(report.stores[0].layout, Some("agent_library"));
    // The fixture writes the file without the engine, so it has no marker.
    assert_eq!(report.stores[0].closed, Some(Closed::WithoutMarker));
    assert!(report.stores[0]
        .detail
        .contains(OFFLINE_UPGRADE_APPLY_COMMAND));
    assert!(report
        .render()
        .contains("  agent_library.redb [agent_library] upgrade_available: "));
    assert_eq!(summary(&report)["stores"][0]["status"], "upgrade_available");
    assert_eq!(summary(&report)["outcome"], "upgrade_available");
    assert_eq!(summary(&report)["exit_code"], EXIT_NOTHING_TO_DO);
    assert_eq!(file_digest(&library), before);
}

#[test]
fn apply_upgrades_each_predecessor_keeps_its_rows_and_runs_once() {
    let dir = data_dir();
    let library = old_agent_library(dir.path());
    let shard = old_graph_shard(dir.path());
    let older_shard = old_graph_shard_of(dir.path(), 1, &GRAPH_SHARD_BEFORE_ENRICHMENT);
    use medulla_core_lifecycle::content_upgrade::{
        fire, state, ContentUpgradeEvent, ContentUpgradeState,
    };
    assert_eq!(state(dir.path()).unwrap(), ContentUpgradeState::Current);

    let report = apply(dir.path(), &confirmed());

    assert_eq!(report.exit_code, EXIT_NOTHING_TO_DO, "{}", report.render());
    // The graphs of an earlier release can hold retired addresses (MEDULLA-DURABLE-KERNEL-R070.7).
    assert_eq!(state(dir.path()).unwrap(), ContentUpgradeState::Pending);
    fire(dir.path(), ContentUpgradeEvent::EndPass, true).unwrap();
    assert_eq!(
        statuses(&report),
        [
            ("graph-0.redb", StoreStatus::Upgraded),
            ("graph-1.redb", StoreStatus::Upgraded),
            (AGENT_LIBRARY_FILE, StoreStatus::Upgraded)
        ]
    );
    assert!(report.stores[0]
        .detail
        .contains(GRAPH_SHARD_BEFORE_AUDIT_REQUESTS.label));
    assert!(report.stores[1]
        .detail
        .contains(GRAPH_SHARD_BEFORE_ENRICHMENT.label));
    assert_eq!(
        get(&older_shard, NODES, ("graph-a", "node-a")),
        b"kept node"
    );
    let line = summary(&report);
    assert_eq!(line["command"], "store-upgrade");
    assert_eq!(line["verb"], "apply");
    assert_eq!(line["outcome"], "upgraded");
    assert_eq!(line["pre_upgrade_copy"], "none");
    assert_eq!(line["stores"][0]["status"], "upgraded");
    assert_eq!(
        get(
            &library,
            AGENT_LIBRARY_REVISIONS,
            ("tenant-a", "agent-a", 1)
        ),
        b"kept agent revision"
    );
    assert_eq!(get(&shard, NODES, ("graph-a", "node-a")), b"kept node");
    drop(
        StorageKernel::open_owner::<GraphShardOwner>(&shard, identity(SHARD_PHYSICAL_STORE), None)
            .unwrap(),
    );

    let upgraded = (file_digest(&library), file_digest(&shard));
    let again = apply(dir.path(), &confirmed());
    assert_eq!(again.exit_code, EXIT_NOTHING_TO_DO, "{}", again.render());
    assert_eq!(again.outcome, "nothing_to_do");
    assert_eq!(
        state(dir.path()).unwrap(),
        ContentUpgradeState::Current,
        "a current store has nothing to bring up to date"
    );
    assert_eq!(
        statuses(&again),
        [
            ("graph-0.redb", StoreStatus::Current),
            ("graph-1.redb", StoreStatus::Current),
            (AGENT_LIBRARY_FILE, StoreStatus::Current)
        ]
    );
    assert_eq!(upgraded, (file_digest(&library), file_digest(&shard)));
    assert_eq!(inspect(dir.path()).exit_code, EXIT_NOTHING_TO_DO);
}

#[cfg(feature = "query")]
#[test]
fn apply_upgrades_a_sql_catalog_and_keeps_its_rows() {
    const SQL_ROWS: redb::TableDefinition<(&str, u64), &[u8]> =
        redb::TableDefinition::new("__sql_rows__");
    let dir = data_dir();
    let catalogs = dir
        .path()
        .join(medulla_storage_schema::sql_names::SQL_CATALOG_DIR);
    std::fs::create_dir(&catalogs).unwrap();
    let catalog = catalogs.join("tenant-catalog").with_extension("redb");
    create_predecessor_owner_file(
        &catalog,
        identity(discover::SQL_PHYSICAL_STORE),
        &medulla_storage::SQL_BEFORE_SOURCE_CHECKPOINTS,
    )
    .unwrap();
    put(&catalog, SQL_ROWS, ("tenant-a:table", 7), b"kept sql row");
    let refusal = refuse_upgradable_stores(dir.path()).unwrap_err();
    assert!(
        refusal.starts_with("SQL_FORMAT_UPGRADE_REQUIRED: "),
        "{refusal}"
    );

    let report = apply(dir.path(), &confirmed());

    assert_eq!(report.exit_code, EXIT_NOTHING_TO_DO, "{}", report.render());
    assert_eq!(report.stores[0].outcome, StoreStatus::Upgraded);
    assert_eq!(report.stores[0].layout, Some("sql"));
    assert_eq!(
        get(&catalog, SQL_ROWS, ("tenant-a:table", 7)),
        b"kept sql row"
    );
    assert_eq!(refuse_upgradable_stores(dir.path()), Ok(()));
    assert_eq!(apply(dir.path(), &confirmed()).outcome, "nothing_to_do");
    // The table store accepts the upgraded file, so the physical identity
    // this command expects of a SQL catalog is the one that store declares.
    let authority = medulla_kernel::store_authority::process_authority();
    drop(
        medulla_table_store::tables::TableStore::open_scoped(
            &catalog,
            "tenant-a",
            medulla_kernel::store_authority::process_verifier(),
            authority.principal(),
            &authority.proof(),
        )
        .unwrap(),
    );
}

#[test]
fn both_verbs_refuse_while_an_engine_holds_the_data_directory() {
    let dir = data_dir();
    let library = old_agent_library(dir.path());
    let before = file_digest(&library);
    let engine =
        medulla_core_lifecycle::persist_lock::acquire(dir.path().to_str().unwrap()).unwrap();

    let applied = apply(dir.path(), &confirmed());
    assert_eq!(applied.exit_code, EXIT_FAILED, "{}", applied.render());
    assert!(applied.error.as_deref().unwrap().contains("already locked"));
    assert!(applied.stores.is_empty());
    assert_eq!(summary(&applied)["outcome"], "failed");
    let inspected = inspect(dir.path());
    assert_eq!(inspected.exit_code, EXIT_FAILED, "{}", inspected.render());
    assert!(inspected
        .error
        .as_deref()
        .unwrap()
        .contains("engine is running"));
    assert_eq!(file_digest(&library), before);

    drop(engine);
    assert_eq!(inspect(dir.path()).exit_code, EXIT_NOTHING_TO_DO);
}

#[test]
fn apply_without_confirmation_opens_nothing() {
    let dir = data_dir();
    let library = old_agent_library(dir.path());
    let before = file_digest(&library);
    let entries_before = entry_names(dir.path());

    let report = apply(dir.path(), &ApplyOptions::default());

    assert_eq!(report.exit_code, EXIT_FAILED);
    assert!(report.error.as_deref().unwrap().contains("--confirm"));
    assert_eq!(file_digest(&library), before);
    assert_eq!(entry_names(dir.path()), entries_before);
}

#[test]
fn a_format_with_no_upgrade_is_reported_and_never_modified() {
    let dir = data_dir();
    let unknown = dir.path().join(KV_COLD_CACHE_ONLY.file_name);
    create_predecessor_owner_file(&unknown, identity("test:kv"), &KV_COLD_CACHE_ONLY).unwrap();
    let retired = dir.path().join(BLOB_BEFORE_HOLDERS.file_name);
    create_predecessor_owner_file(&retired, identity("test:blob"), &BLOB_BEFORE_HOLDERS).unwrap();
    let before = (file_digest(&unknown), file_digest(&retired));
    let expected = [
        (KV_COLD_CACHE_ONLY.file_name, StoreStatus::UnknownFormat),
        (BLOB_BEFORE_HOLDERS.file_name, StoreStatus::NoUpgrade),
    ];

    let inspected = inspect(dir.path());
    assert_eq!(inspected.exit_code, EXIT_FAILED, "{}", inspected.render());
    assert_eq!(inspected.result, Some(Verdict::Refused));
    assert_eq!(statuses(&inspected), expected);
    assert!(inspected.stores[1].detail.contains("move blob.redb aside"));
    assert_eq!(refuse_upgradable_stores(dir.path()), Ok(()));

    let applied = apply(dir.path(), &confirmed());
    assert_eq!(applied.exit_code, EXIT_BLOCKED, "{}", applied.render());
    assert_eq!(applied.outcome, "blocked");
    assert_eq!(statuses(&applied), expected);
    assert_eq!(before, (file_digest(&unknown), file_digest(&retired)));
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn apply_changes_no_store_while_one_has_a_problem() {
    let dir = data_dir();
    let shard = old_graph_shard(dir.path());
    put(&shard, STRAY, "planted", b"x");
    let library = old_agent_library(dir.path());
    let before = (file_digest(&shard), file_digest(&library));

    let report = apply(dir.path(), &confirmed());

    assert_eq!(report.exit_code, EXIT_FAILED, "{}", report.render());
    let expected = [
        ("graph-0.redb", StoreStatus::Failed),
        (AGENT_LIBRARY_FILE, StoreStatus::UpgradeAvailable),
    ];
    assert_eq!(statuses(&report), expected);
    assert!(report
        .error
        .as_deref()
        .unwrap()
        .contains("no store was upgraded"));
    assert_eq!(before, (file_digest(&shard), file_digest(&library)));
    // Both files are still exactly the predecessor generation they were.
    assert_eq!(get(&shard, NODES, ("graph-a", "node-a")), b"kept node");
    let inspected = inspect(dir.path());
    assert_eq!(statuses(&inspected), expected);
    assert_eq!(inspected.exit_code, EXIT_FAILED);
}

// spec: MEDULLA-TYPED-PACKS-R011
#[test]
fn the_server_refuses_an_upgradable_store_and_names_the_command() {
    let dir = data_dir();
    let library = old_agent_library(dir.path());
    let before = file_digest(&library);
    let directory = dir.path().to_str().unwrap();

    let refusal = refuse_upgradable_stores(dir.path()).unwrap_err();
    assert!(
        refusal.starts_with("AGENT_LIBRARY_FORMAT_UPGRADE_REQUIRED: "),
        "{refusal}"
    );
    assert!(
        refusal.ends_with(&format!(
            "Run: medulla-server store-upgrade apply {directory} --confirm"
        )),
        "{refusal}"
    );
    let opened = AgentLibraryStore::open(directory).unwrap_err();
    assert!(
        opened.starts_with("AGENT_LIBRARY_FORMAT_UPGRADE_REQUIRED: "),
        "{opened}"
    );
    assert!(opened.contains(OFFLINE_UPGRADE_APPLY_COMMAND), "{opened}");
    assert_eq!(file_digest(&library), before, "a refusal must not write");

    assert_eq!(
        apply(dir.path(), &confirmed()).exit_code,
        EXIT_NOTHING_TO_DO
    );
    assert_eq!(refuse_upgradable_stores(dir.path()), Ok(()));
    drop(AgentLibraryStore::open(directory).unwrap());
}

#[test]
fn the_graph_store_open_names_the_command_for_an_upgradable_shard() {
    let dir = data_dir();
    old_graph_shard(dir.path());
    let directory = dir.path().to_str().unwrap().to_string();

    let refusal = refuse_upgradable_stores(dir.path()).unwrap_err();
    assert!(
        refusal.starts_with("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED: "),
        "{refusal}"
    );
    let opened = medulla_persistence::redb_backend::RedbBackend::open(directory, 16)
        .err()
        .expect("a predecessor shard must not open");
    assert!(
        opened.contains("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED"),
        "{opened}"
    );
    assert!(opened.contains(OFFLINE_UPGRADE_APPLY_COMMAND), "{opened}");
}

/// Leave `path` as an engine killed mid-flight leaves a store: its last
/// commit is durable, but the database was never closed. The bytes are
/// captured while the database is still open and written back, into the same
/// file, after it has been closed.
pub(super) fn leave_unclean(path: &Path) {
    let database = redb::Database::open(path).unwrap();
    let write = database.begin_write().unwrap();
    write
        .open_table(AGENT_LIBRARY_REVISIONS)
        .unwrap()
        .insert(
            ("tenant-a", "agent-b", 2),
            b"committed before the kill".as_slice(),
        )
        .unwrap();
    write.commit().unwrap();
    let never_closed = std::fs::read(path).unwrap();
    drop(database);
    std::fs::write(path, never_closed).unwrap();
}

// spec: MEDULLA-DURABLE-KERNEL-R070
#[test]
fn the_check_says_what_the_next_start_does_with_each_store() {
    let dir = data_dir();
    let library = dir.path().join(AGENT_LIBRARY_FILE);
    let created = StorageKernel::create_owner::<AgentLibraryOwner>(
        &library,
        identity(AGENT_LIBRARY_PHYSICAL_STORE),
        None,
    );
    // The drop closes the store and writes its marker.
    drop(created.unwrap());
    let report = inspect(dir.path());
    assert_eq!(report.stores[0].closed, Some(Closed::Cleanly));
    assert!(report.render().contains("; closed cleanly"));

    std::fs::remove_file(dir.path().join(format!("{AGENT_LIBRARY_FILE}.clean"))).unwrap();
    let report = inspect(dir.path());
    assert_eq!(report.stores[0].closed, Some(Closed::WithoutMarker));
    assert!(report
        .render()
        .contains("; complete, but the next start reads the whole store"));
}

#[test]
fn a_predecessor_left_by_an_unclean_shutdown_is_still_upgraded() {
    let dir = data_dir();
    let library = old_agent_library(dir.path());
    leave_unclean(&library);
    let before = file_digest(&library);

    // The manifest of such a file cannot be read read-only; the check recovers a private copy.
    let inspected = inspect(dir.path());
    assert_eq!(inspected.stores[0].closed, Some(Closed::NotCleanly));
    assert!(inspected.render().contains("; not closed cleanly"));
    assert_eq!(
        statuses(&inspected),
        [(AGENT_LIBRARY_FILE, StoreStatus::UpgradeAvailable)]
    );
    // Its receipts can not be compared with the limits of the earlier release.
    assert_eq!(
        inspected.exit_code,
        EXIT_NO_WAY_BACK,
        "{}",
        inspected.render()
    );
    assert!(inspected.reasons[0].contains("its receipts are not checked"));
    assert_eq!(file_digest(&library), before);

    let report = apply(dir.path(), &confirmed());
    assert_eq!(
        statuses(&report),
        [(AGENT_LIBRARY_FILE, StoreStatus::Upgraded)]
    );
    assert_eq!(report.exit_code, EXIT_NOTHING_TO_DO, "{}", report.render());
    assert_eq!(
        get(
            &library,
            AGENT_LIBRARY_REVISIONS,
            ("tenant-a", "agent-a", 1)
        ),
        b"kept agent revision"
    );
    assert_eq!(
        get(
            &library,
            AGENT_LIBRARY_REVISIONS,
            ("tenant-a", "agent-b", 2)
        ),
        b"committed before the kill"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R820.1
#[test]
fn pre_effect_receipts_shard_upgrades_offline_and_old_layout_refuses_open() {
    let dir = data_dir();
    let shard = old_graph_shard_of(dir.path(), 0, &GRAPH_SHARD_BEFORE_EFFECT_RECEIPTS);
    let directory = dir.path().to_str().unwrap().to_string();

    // The old layout refuses to open, and the refusal names the upgrade command.
    let refusal = refuse_upgradable_stores(dir.path()).unwrap_err();
    assert!(
        refusal.starts_with("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED: "),
        "{refusal}"
    );
    let opened = medulla_persistence::redb_backend::RedbBackend::open(directory, 16)
        .err()
        .expect("a pre-effect-receipts shard must not open");
    assert!(
        opened.contains("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED"),
        "{opened}"
    );
    assert!(opened.contains(OFFLINE_UPGRADE_APPLY_COMMAND), "{opened}");

    // The offline command upgrades it, keeps its rows, and the current layout opens.
    let report = apply(dir.path(), &confirmed());
    assert_eq!(report.exit_code, EXIT_NOTHING_TO_DO, "{}", report.render());
    assert_eq!(statuses(&report), [("graph-0.redb", StoreStatus::Upgraded)]);
    assert!(report.stores[0]
        .detail
        .contains(GRAPH_SHARD_BEFORE_EFFECT_RECEIPTS.label));
    assert_eq!(get(&shard, NODES, ("graph-a", "node-a")), b"kept node");
    drop(
        StorageKernel::open_owner::<GraphShardOwner>(&shard, identity(SHARD_PHYSICAL_STORE), None)
            .unwrap(),
    );
}

/// The reason a directory is held for, or none when its engine serves.
fn held_reason(dir: &Path) -> Option<String> {
    use medulla_direct_state::hold::EngineHold;
    let lease = medulla_core_lifecycle::persist_lock::acquire(&dir.to_string_lossy()).unwrap();
    admit_engine(dir, &lease).unwrap();
    let hold = EngineHold::open(dir);
    hold.held().map(|record| record.reason().to_string())
}

fn current_shard(dir: &Path) {
    let path = dir.join(shard_filename(0));
    drop(
        StorageKernel::create_owner::<GraphShardOwner>(&path, identity(SHARD_PHYSICAL_STORE), None)
            .unwrap(),
    );
}

fn copied(copy: &Path, source: &Path) {
    let options = RebindOptions {
        copied_from: Some(source.to_path_buf()),
        retire_source: false,
        snapshot: false,
        confirm: true,
    };
    let report = rebind(copy, &options);
    assert_eq!(report.exit_code, 0, "{}", report.render());
}

/// The first engine of a directory serves, on no store and on the stores of an earlier engine,
/// and its record is there before a store shows the layout of this build.
// spec: MEDULLA-DURABLE-KERNEL-R862.20
#[test]
fn a_store_from_before_the_engine_record_serves() {
    use medulla_direct_state::hold::ENGINE_RECORD_FILE;
    let new = data_dir();
    assert_eq!(held_reason(new.path()), None);
    assert!(new.path().join(ENGINE_RECORD_FILE).is_file());

    for by_the_command in [false, true] {
        let earlier = data_dir();
        old_graph_shard(earlier.path());
        if by_the_command {
            let report = apply(earlier.path(), &confirmed());
            assert_eq!(report.outcome, "upgraded", "{}", report.render());
            assert!(earlier.path().join(ENGINE_RECORD_FILE).is_file());
        }
        assert_eq!(held_reason(earlier.path()), None);
    }
}

/// A hold does not end because its record is lost, and a copy without the record does not serve.
// spec: MEDULLA-DURABLE-KERNEL-R862.20
#[test]
fn a_store_that_lost_its_engine_record_is_held() {
    use medulla_direct_state::hold::{hold_restored, ENGINE_RECORD_FILE};
    let held = data_dir();
    current_shard(held.path());
    hold_restored(held.path(), "restored", 1, 1).unwrap();
    std::fs::remove_file(held.path().join(ENGINE_RECORD_FILE)).unwrap();
    let reason = held_reason(held.path()).expect("the store shows that it had a record");
    assert!(reason.contains(ENGINE_RECORD_FILE), "{reason}");

    let copy = data_dir();
    for entry in std::fs::read_dir(held.path()).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name().to_string_lossy().ends_with(".redb") {
            std::fs::copy(entry.path(), copy.path().join(entry.file_name())).unwrap();
        }
    }
    copied(copy.path(), held.path());
    assert!(held_reason(copy.path()).is_some());
    std::fs::remove_file(copy.path().join(ENGINE_RECORD_FILE)).unwrap();
    assert!(held_reason(copy.path()).is_some());
}

/// A copy of a store of an earlier layout is held too, and losing its record does not end that.
// spec: MEDULLA-DURABLE-KERNEL-R862.22
#[test]
fn a_copy_of_an_earlier_store_stays_held_without_its_record() {
    use medulla_direct_state::hold::ENGINE_RECORD_FILE;
    let source = data_dir();
    let shard = old_graph_shard(source.path());
    let copy = data_dir();
    std::fs::copy(&shard, copy.path().join(shard_filename(0))).unwrap();
    copied(copy.path(), source.path());
    std::fs::remove_file(copy.path().join(ENGINE_RECORD_FILE)).unwrap();
    assert!(held_reason(copy.path()).is_some());
    assert_eq!(held_reason(source.path()), None, "the source goes on");
}

/// The files of a snapshot keep their identity, so only the person can say that it is one.
// spec: MEDULLA-DURABLE-KERNEL-R862.22
#[test]
fn a_snapshot_whose_stores_look_bound_is_held_when_it_is_named() {
    let options = |snapshot| RebindOptions {
        copied_from: None,
        retire_source: false,
        snapshot,
        confirm: true,
    };
    for earlier in [false, true] {
        let store = data_dir();
        if earlier {
            old_graph_shard(store.path());
        } else {
            assert_eq!(held_reason(store.path()), None);
            current_shard(store.path());
            let report = rebind(store.path(), &options(false));
            assert_eq!(report.exit_code, 0, "{}", report.render());
            assert_eq!(held_reason(store.path()), None, "its stores are bound here");
        }
        let report = rebind(store.path(), &options(true));
        assert_eq!(report.exit_code, 0, "{}", report.render());
        let reason = held_reason(store.path()).unwrap();
        assert!(reason.contains("snapshot"), "{reason}");
    }
}
