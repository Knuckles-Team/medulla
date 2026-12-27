//! Automatic migration at open (MEDULLA-DURABLE-KERNEL-R070.1), against genuine
//! predecessor files in disposable directories: it migrates under the held
//! lock and keeps the rows, it is idempotent, an interrupted run resumes, the
//! switch off keeps the old refusal, and too old or too new formats are
//! refused by name and never written.

use std::ops::ControlFlow;

use super::auto_migrate::{migrate_with, parse_switch, read_journal_states, Step};
use super::tests::{
    confirmed as options, data_dir, file_digest as digest, get, identity, inspect, kv_row,
    leave_unclean, old_agent_library, old_kv_store, statuses, KV_FILE,
};
use super::*;
use medulla_persistence_records::agent_library::AGENT_LIBRARY_FILE;
use medulla_storage::{
    create_predecessor_owner_file, LayoutPredecessor, OwnerLayout, AGENT_LIBRARY_REVISIONS,
    BLOB_BEFORE_HOLDERS,
};
use medulla_store::redb_store::shard::SHARD_PHYSICAL_STORE;

/// A graph shard whose table set no build ever wrote: its layout digest is
/// outside this build's lineage, as a newer build's shard is.
const SHARD_FROM_A_NEWER_BUILD: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::GraphShard,
    label: "graph shard with a table no build of this lineage declares",
    owner_tables: &["medulla_future_table"],
    data_lost: "not applicable: no build of this lineage wrote this file",
    file_name: "graph-0.redb",
};

fn lock(dir: &Path) -> medulla_core_lifecycle::persist_lock::PersistDirLock {
    medulla_core_lifecycle::persist_lock::acquire(&dir.to_string_lossy()).unwrap()
}

/// A previous-patch data directory: one key-value store and one Agent Library,
/// each in a registered predecessor generation and holding one row.
fn previous_patch_store(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    (old_kv_store(dir), old_agent_library(dir))
}

fn assert_rows_kept(values: &Path, library: &Path) {
    assert_eq!(kv_row(values), b"kept value");
    assert_eq!(
        get(library, AGENT_LIBRARY_REVISIONS, ("tenant-a", "agent-a", 1)),
        b"kept agent revision"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn open_migrates_a_previous_patch_store_under_the_held_lock_and_keeps_rows() {
    let dir = data_dir();
    let (values, library) = previous_patch_store(dir.path());
    let held = lock(dir.path());
    assert!(refuse_upgradable_stores(dir.path())
        .unwrap_err()
        .contains("KV_FORMAT_UPGRADE_REQUIRED"));

    let migration = migrate_on_open(dir.path(), &held).unwrap();

    assert!(!migration.resumed);
    assert!(migration.refused.is_empty(), "{:?}", migration.refused);
    assert!(migration.startup_refusal().is_none());
    let upgraded: Vec<_> = migration
        .stores
        .iter()
        .map(|store| (store.file.as_str(), store.outcome))
        .collect();
    assert_eq!(
        upgraded,
        [
            (KV_FILE, StoreStatus::Upgraded),
            (AGENT_LIBRARY_FILE, StoreStatus::Upgraded)
        ]
    );
    assert_rows_kept(&values, &library);
    assert_eq!(refuse_upgradable_stores(dir.path()), Ok(()));
    assert_eq!(read_journal_states(dir.path()), None, "journal is cleared");
    drop(held);
    let inspected = inspect(dir.path());
    assert_eq!(
        inspected.exit_code,
        EXIT_NOTHING_TO_DO,
        "{}",
        inspected.render()
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn the_first_open_also_migrates_a_store_that_was_not_closed_cleanly() {
    let dir = data_dir();
    let (values, library) = previous_patch_store(dir.path());
    leave_unclean(&library);
    let held = lock(dir.path());

    let migration = migrate_on_open(dir.path(), &held).unwrap();

    let upgraded: Vec<_> = migration
        .stores
        .iter()
        .map(|store| (store.file.as_str(), store.outcome))
        .collect();
    assert_eq!(
        upgraded,
        [
            (KV_FILE, StoreStatus::Upgraded),
            (AGENT_LIBRARY_FILE, StoreStatus::Upgraded)
        ]
    );
    assert_rows_kept(&values, &library);
    assert_eq!(refuse_upgradable_stores(dir.path()), Ok(()));
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn open_is_idempotent_and_writes_nothing_on_a_current_store() {
    let dir = data_dir();
    let (values, library) = previous_patch_store(dir.path());
    let held = lock(dir.path());
    migrate_on_open(dir.path(), &held).unwrap();
    let before = (digest(&values), digest(&library));

    let again = migrate_on_open(dir.path(), &held).unwrap();

    assert!(again.stores.is_empty() && again.refused.is_empty() && !again.resumed);
    assert_eq!(before, (digest(&values), digest(&library)));
    assert_eq!(read_journal_states(dir.path()), None);
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn open_creates_nothing_in_a_fresh_data_directory() {
    // An empty directory is how a new store is recognised, so the migration
    // must not leave its staging directory behind when it has nothing to do.
    let dir = data_dir();
    let held = lock(dir.path());

    let migration = migrate_on_open(dir.path(), &held).unwrap();

    assert!(migration.stores.is_empty() && migration.refused.is_empty());
    let entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(
        entries,
        ["engine.lock"],
        "migration wrote into a fresh directory"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn an_interrupted_migration_resumes_at_the_next_open() {
    let dir = data_dir();
    let (values, library) = previous_patch_store(dir.path());
    let held = lock(dir.path());

    // Stop after the first store: the state a crash between two upgrades
    // leaves. The first store is current, the library is not, the journal stays.
    let first = migrate_with(dir.path(), &held, options(), |step| match step {
        Step::Journaled => ControlFlow::Break(()),
        _ => ControlFlow::Continue(()),
    })
    .unwrap();
    assert_eq!(first.stores.len(), 1);
    assert_eq!(
        read_journal_states(dir.path()),
        Some(vec![
            (KV_FILE.to_string(), "upgraded"),
            (AGENT_LIBRARY_FILE.to_string(), "pending"),
        ])
    );
    drop(held);
    let halfway = inspect(dir.path());
    assert_eq!(
        statuses(&halfway),
        [
            (KV_FILE, StoreStatus::Current),
            (AGENT_LIBRARY_FILE, StoreStatus::UpgradeAvailable)
        ]
    );

    let held = lock(dir.path());
    let resumed = migrate_on_open(dir.path(), &held).unwrap();

    assert!(resumed.resumed);
    assert_eq!(resumed.stores.len(), 1);
    assert_eq!(resumed.stores[0].file, AGENT_LIBRARY_FILE);
    assert_eq!(resumed.stores[0].outcome, StoreStatus::Upgraded);
    assert_eq!(read_journal_states(dir.path()), None);
    assert_rows_kept(&values, &library);
    drop(held);
    assert_eq!(inspect(dir.path()).exit_code, EXIT_NOTHING_TO_DO);
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn a_run_stopped_after_any_step_is_finished_by_the_next_open() {
    let mut seen = Vec::new();
    for stop in 0.. {
        let dir = data_dir();
        let (values, library) = previous_patch_store(dir.path());
        leave_unclean(&library);
        let held = lock(dir.path());
        let mut steps = Vec::new();
        migrate_with(dir.path(), &held, options(), |step| {
            steps.push(step);
            if steps.len() > stop {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .unwrap();

        let next = migrate_on_open(dir.path(), &held).unwrap();

        assert!(next.refused.is_empty(), "{steps:?}: {:?}", next.refused);
        assert_rows_kept(&values, &library);
        assert_eq!(
            get(
                &library,
                AGENT_LIBRARY_REVISIONS,
                ("tenant-a", "agent-b", 2)
            ),
            b"committed before the kill",
            "{steps:?}"
        );
        assert_eq!(refuse_upgradable_stores(dir.path()), Ok(()), "{steps:?}");
        assert_eq!(read_journal_states(dir.path()), None, "{steps:?}");
        if steps.len() <= stop {
            seen = steps;
            break;
        }
    }
    assert_eq!(
        seen,
        [
            Step::Recovered,
            Step::CheckedOne,
            Step::CheckedOne,
            Step::Checked,
            Step::Planned,
            Step::Upgraded,
            Step::Journaled,
            Step::Upgraded,
            Step::Journaled,
            Step::Finished,
        ]
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn a_damaged_store_stops_the_start_by_path_and_is_left_as_it_is() {
    let dir = data_dir();
    let (_, library) = previous_patch_store(dir.path());
    std::fs::write(&library, b"these bytes are no store").unwrap();
    let before = digest(&library);
    let held = lock(dir.path());

    let migration = migrate_on_open(dir.path(), &held).unwrap();

    let refusal = migration.startup_refusal().expect("a damaged store");
    assert_eq!(refusal.code(), "STORE_RECOVERY_FAILED");
    assert!(
        refusal.to_string().contains(&library.display().to_string()),
        "{refusal}"
    );
    assert_eq!(digest(&library), before);
}

/// A graph shard of this layout that holds one node.
fn store_with_a_node(dir: &Path) {
    let path = dir.join(SHARD_FROM_A_NEWER_BUILD.file_name);
    let shard = medulla_store::redb_store::shard::Shard::open(&path).unwrap();
    let row = rmp_serde::to_vec_named(&serde_json::json!({"type": "Page"})).unwrap();
    let plain = medulla_store::redb_store::DurableCrypto::none();
    let rows = [("node-a".to_string(), row)];
    medulla_store_apply::redb_store::checkpoint::restore_graph_rows(
        &shard,
        "graph-a",
        &rows,
        &[],
        &[],
        1,
        plain,
    )
    .unwrap();
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn an_empty_store_file_stops_the_start_only_beside_graphs_that_hold_nodes() {
    let dir = data_dir();
    let library = dir.path().join(AGENT_LIBRARY_FILE);
    std::fs::write(&library, b"").unwrap();
    let held = lock(dir.path());
    let first = migrate_on_open(dir.path(), &held).unwrap();
    assert!(first.refused.is_empty(), "{:?}", first.refused);

    store_with_a_node(dir.path());
    let beside_data = migrate_on_open(dir.path(), &held).unwrap();

    let refusal = beside_data.startup_refusal().expect("an emptied store");
    assert_eq!(refusal.code(), "STORE_RECOVERY_FAILED");
    assert!(
        refusal.to_string().contains(AGENT_LIBRARY_FILE),
        "{refusal}"
    );
    assert_eq!(std::fs::metadata(&library).unwrap().len(), 0);
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn the_switch_is_on_by_default_and_off_keeps_the_named_refusal() {
    assert_eq!(parse_switch(None), Ok(true));
    for on in ["", "1", "true", "TRUE", "on", "yes"] {
        assert_eq!(parse_switch(Some(on)), Ok(true), "{on}");
    }
    for off in ["0", "false", "False", "off", "no"] {
        assert_eq!(parse_switch(Some(off)), Ok(false), "{off}");
    }
    let invalid = parse_switch(Some("sometimes")).unwrap_err();
    assert_eq!(invalid.code(), "STORE_AUTO_MIGRATE_INVALID_SWITCH");

    // Switch off: the engine migrates nothing, and the startup check refuses
    // with the store's named error and the manual command, as before.
    let dir = data_dir();
    let (values, library) = previous_patch_store(dir.path());
    let before = (digest(&values), digest(&library));
    let refusal = refuse_upgradable_stores(dir.path()).unwrap_err();
    assert!(
        refusal.starts_with("KV_FORMAT_UPGRADE_REQUIRED: "),
        "{refusal}"
    );
    assert!(refusal.contains("store-upgrade apply"), "{refusal}");
    assert_eq!(before, (digest(&values), digest(&library)));
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn a_too_new_shard_is_refused_by_name_and_stops_startup_untouched() {
    let dir = data_dir();
    let shard = dir.path().join(SHARD_FROM_A_NEWER_BUILD.file_name);
    create_predecessor_owner_file(
        &shard,
        identity(SHARD_PHYSICAL_STORE),
        &SHARD_FROM_A_NEWER_BUILD,
    )
    .unwrap();
    let before = digest(&shard);
    let held = lock(dir.path());

    let migration = migrate_on_open(dir.path(), &held).unwrap();

    let refusal = migration
        .startup_refusal()
        .expect("a too-new shard stops startup");
    assert_eq!(refusal.code(), "STORE_FORMAT_TOO_NEW");
    assert!(refusal.to_string().contains("graph-0.redb"), "{refusal}");
    assert!(migration.stores.is_empty());
    assert_eq!(digest(&shard), before);
    assert_eq!(read_journal_states(dir.path()), None);
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn a_too_old_lazy_store_is_refused_by_name_and_left_to_its_own_open() {
    let dir = data_dir();
    let blob = dir.path().join(BLOB_BEFORE_HOLDERS.file_name);
    create_predecessor_owner_file(&blob, identity("test:blob"), &BLOB_BEFORE_HOLDERS).unwrap();
    let before = digest(&blob);
    let held = lock(dir.path());

    let migration = migrate_on_open(dir.path(), &held).unwrap();

    assert_eq!(migration.refused.len(), 1);
    assert_eq!(migration.refused[0].error.code(), "STORE_FORMAT_TOO_OLD");
    assert!(!migration.refused[0].blocks_startup);
    assert!(migration.startup_refusal().is_none());
    assert!(migration.refused[0]
        .error
        .to_string()
        .contains("move blob.redb aside"));
    assert_eq!(digest(&blob), before);

    // Beside stores that wait for an upgrade it stops the start, and none of them is changed.
    let (values, library) = previous_patch_store(dir.path());
    let waiting = (digest(&values), digest(&library));
    let migration = migrate_on_open(dir.path(), &held).unwrap();
    assert_eq!(
        migration.startup_refusal().unwrap().code(),
        "STORE_FORMAT_TOO_OLD"
    );
    assert!(migration.stores.is_empty());
    assert_eq!(waiting, (digest(&values), digest(&library)));

    // With the file moved aside, the next start upgrades them.
    std::fs::remove_file(&blob).unwrap();
    let migration = migrate_on_open(dir.path(), &held).unwrap();
    assert_eq!(migration.stores.len(), 2);
    assert_rows_kept(&values, &library);
}

#[cfg(feature = "metrics")]
// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn every_step_is_counted_on_the_metrics_registry() {
    let dir = data_dir();
    previous_patch_store(dir.path());
    let held = lock(dir.path());
    migrate_on_open(dir.path(), &held).unwrap();

    let rendered = medulla_kernel::metrics::process().render();
    for needle in [
        "medulla_store_migration_steps_total{outcome=\"written\",step=\"journal\"}",
        "medulla_store_migration_steps_total{outcome=\"upgraded\",step=\"store\"}",
        "medulla_store_migration_steps_total{outcome=\"cleared\",step=\"journal\"}",
        "medulla_store_migration_steps_total{outcome=\"migrated\",step=\"run\"}",
    ] {
        assert!(
            rendered.contains(needle),
            "{needle} missing from\n{rendered}"
        );
    }
}
