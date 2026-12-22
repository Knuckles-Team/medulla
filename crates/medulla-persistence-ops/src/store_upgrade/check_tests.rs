//! The check before the first write (MEDULLA-DURABLE-KERNEL-R070.1): every refusal an upgrade
//! can give is found while all stores are unchanged, and the refusal names every problem.

use std::path::PathBuf;

use super::tests::{
    confirmed, data_dir, file_digest, identity, inspect, old_agent_library, old_graph_shard, put,
};
use super::*;
use medulla_persistence_records::agent_library::AGENT_LIBRARY_FILE;
use medulla_storage::owner::lineage::JOBS_BEFORE_JOB_MACHINE;
use medulla_storage::owner::registry::ANALYTICS_JOBS_BEFORE_JOB_MACHINE;
use medulla_storage::{create_predecessor_owner_file, StorageKernel, BLOB_BEFORE_HOLDERS};
use medulla_storage_recovery::shard_tables::{CAPACITY_LEASES, RESOURCE_RESERVATIONS};
use medulla_store::redb_store::shard::SHARD_PHYSICAL_STORE;
use medulla_store::redb_store::store_types::GRAPH_META;
use serde_json::json;

/// Not a MessagePack map: no record of any table reads it.
const UNREADABLE: &[u8] = b"\xc1";

/// Plants one problem in a directory and returns the texts its refusal must hold.
type Plant = fn(&Path) -> Vec<&'static str>;

fn reservation(state: &str, tombstone: bool) -> Vec<u8> {
    rmp_serde::to_vec_named(&json!({ "record": { "state": state, "tombstone": tombstone } }))
        .unwrap()
}

fn shard(dir: &Path) -> PathBuf {
    dir.join("graph-0.redb")
}

/// Every refusal of a layout upgrade or of the owner records, one store each.
const PROBLEMS: &[(&str, Plant)] = &[
    ("reservations that disagree with their state", |dir| {
        let rows = [
            ("first", reservation("reserved", true)),
            ("second", reservation("released", false)),
        ];
        for (id, row) in &rows {
            put(&shard(dir), RESOURCE_RESERVATIONS, ("graph-a", *id), row);
        }
        vec![
            "RESERVATION_TOMBSTONE_DISAGREES: graph-a/first",
            "RESERVATION_TOMBSTONE_DISAGREES: graph-a/second",
        ]
    }),
    ("an unreadable reservation and an unreadable lease", |dir| {
        let key = ("graph-a", "row");
        put(&shard(dir), RESOURCE_RESERVATIONS, key, UNREADABLE);
        put(&shard(dir), CAPACITY_LEASES, key, UNREADABLE);
        vec![
            "RESERVATION_ROW_UNREADABLE: graph-a/row",
            "CAPACITY_LEASE_ROW_UNREADABLE: graph-a/row",
        ]
    }),
    ("an unreadable graph record", |dir| {
        put(&shard(dir), GRAPH_META, "graph-a", UNREADABLE);
        vec!["the record of graph graph-a is unreadable"]
    }),
    ("jobs that map to no state", |dir| {
        let jobs = dir.join("jobs.redb");
        create_predecessor_owner_file(
            &jobs,
            identity(discover::JOBS_PHYSICAL_STORE),
            &JOBS_BEFORE_JOB_MACHINE,
        )
        .unwrap();
        for job in ["job-1", "job-2"] {
            put(&jobs, ANALYTICS_JOBS_BEFORE_JOB_MACHINE, job, UNREADABLE);
        }
        vec![
            "jobs.redb",
            "JOBS_RECORD_UNMAPPABLE: job-1",
            "JOBS_RECORD_UNMAPPABLE: job-2",
        ]
    }),
    ("a store no upgrade starts from", |dir| {
        let blob = dir.join(BLOB_BEFORE_HOLDERS.file_name);
        create_predecessor_owner_file(&blob, identity("test:blob"), &BLOB_BEFORE_HOLDERS).unwrap();
        vec!["STORE_FORMAT_TOO_OLD", "blob.redb"]
    }),
    ("a damaged store", |dir| {
        std::fs::write(dir.join("kv.redb"), b"these bytes are no store").unwrap();
        vec!["STORE_RECOVERY_FAILED", "kv.redb"]
    }),
    ("a table the layout does not declare", |dir| {
        const STRAY: redb::TableDefinition<&str, &[u8]> = redb::TableDefinition::new("stray");
        put(&shard(dir), STRAY, "planted", b"x");
        vec!["graph-0.redb", "table census is not exact"]
    }),
];

/// Every file below `dir` with its digest, without the lock file of the engine.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file() && !path.ends_with("engine.lock"))
        .map(|path| (path.clone(), file_digest(&path)))
        .collect();
    found.sort();
    found
}

/// The start, the check and the manual upgrade all refuse with every text of `expected`, and no
/// file changes.
fn assert_refused_unchanged(dir: &Path, options: &ApplyOptions, expected: &[&str], case: &str) {
    let before = files(dir);
    let held = medulla_core_lifecycle::persist_lock::acquire(&dir.to_string_lossy()).unwrap();
    let migration =
        auto_migrate::migrate_with(dir, &held, options.clone(), |_| ControlFlow::Continue(()))
            .unwrap();
    drop(held);
    let refusal = migration.startup_refusal().expect(case).to_string();
    let applied = apply(dir, options);
    let inspected = super::inspect(dir, options);
    for text in expected {
        assert!(refusal.contains(text), "{case}: {text} not in {refusal}");
    }
    assert!(migration.stores.is_empty(), "{case}");
    assert!(migration.unchanged_note().starts_with("No store was"));
    let rendered = inspected.render();
    let refused = applied.render();
    assert_ne!(applied.exit_code, EXIT_NOTHING_TO_DO, "{case}: {refused}");
    assert_eq!(inspected.exit_code, EXIT_FAILED, "{case}: {rendered}");
    assert!(rendered.contains("result: refused"), "{case}: {rendered}");
    for text in expected
        .iter()
        .filter(|text| **text != "STORE_UPGRADE_REFUSED")
    {
        assert!(rendered.contains(text), "{case}: {text} not in {rendered}");
        assert!(refused.contains(text), "{case}: {text} not in {refused}");
    }
    assert_eq!(files(dir), before, "{case}: a file changed");
    assert!(
        !dir.join(DEFAULT_STAGING_DIRECTORY).exists(),
        "{case}: the staging directory stays"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn every_refusal_of_an_upgrade_comes_before_the_first_write() {
    for (case, plant) in PROBLEMS {
        let dir = data_dir();
        old_graph_shard(dir.path());
        old_agent_library(dir.path());
        assert_eq!(inspect(dir.path()).result, Some(Verdict::Ready));
        let expected = plant(dir.path());
        assert_refused_unchanged(dir.path(), &confirmed(), &expected, case);
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn the_refusal_lists_the_problems_of_every_store() {
    let dir = data_dir();
    old_graph_shard(dir.path());
    old_agent_library(dir.path());
    let mut expected = vec!["STORE_UPGRADE_REFUSED"];
    // The stray table hides the row problems of its own store, so it is not planted here.
    for (_, plant) in &PROBLEMS[..PROBLEMS.len() - 1] {
        expected.extend(plant(dir.path()));
    }
    assert_refused_unchanged(dir.path(), &confirmed(), &expected, "all together");
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn a_store_past_the_staging_budget_is_refused_before_the_first_write() {
    let dir = data_dir();
    old_graph_shard(dir.path());
    old_agent_library(dir.path());
    let options = ApplyOptions {
        max_store_bytes: Some(4096),
        ..confirmed()
    };
    let expected = ["graph-0.redb", AGENT_LIBRARY_FILE, "preview budget"];
    assert_refused_unchanged(dir.path(), &options, &expected, "a small budget");
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn a_current_shard_with_an_unreadable_graph_record_stops_the_upgrade_of_the_others() {
    let dir = data_dir();
    drop(
        StorageKernel::create_owner::<medulla_storage::GraphShardOwner>(
            &shard(dir.path()),
            identity(SHARD_PHYSICAL_STORE),
            None,
        )
        .unwrap(),
    );
    put(&shard(dir.path()), GRAPH_META, "graph-a", UNREADABLE);
    old_agent_library(dir.path());
    let expected = ["the record of graph graph-a is unreadable"];
    assert_refused_unchanged(dir.path(), &confirmed(), &expected, "a current shard");
}

#[cfg(feature = "query")]
// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn a_sql_catalog_that_can_not_be_converted_stops_the_upgrade_of_the_others() {
    let dir = data_dir();
    old_graph_shard(dir.path());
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
    let table = medulla_storage::owner::registry::SQL_CATALOG;
    let serial = json!({ "name": "t", "columns": [{ "name": "id", "serial": true }] });
    put(
        &catalog,
        table,
        "t",
        &rmp_serde::to_vec_named(&serial).unwrap(),
    );
    let before = file_digest(&catalog);
    let expected = ["serial columns but no tenant scope"];
    assert_refused_unchanged(dir.path(), &confirmed(), &expected, "a serial column");
    for entry in ["u", "v"] {
        put(&catalog, table, entry, UNREADABLE);
    }
    assert_ne!(file_digest(&catalog), before);
    let before = file_digest(&catalog);
    let expected = ["SQL catalog entry `u`", "SQL catalog entry `v`"];
    assert_refused_unchanged(dir.path(), &confirmed(), &expected, "unreadable entries");
    assert_eq!(file_digest(&catalog), before);
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn the_free_space_is_judged_for_the_whole_run() {
    let dir = data_dir();
    old_graph_shard(dir.path());
    old_agent_library(dir.path());
    let bytes = |name: &str| std::fs::metadata(dir.path().join(name)).unwrap().len();
    // Room for the larger scratch copy alone, but not for the growth of both stores.
    static LARGER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let larger = scratch_budget(&shard(dir.path()))
        .unwrap()
        .max(scratch_budget(&dir.path().join(AGENT_LIBRARY_FILE)).unwrap());
    LARGER.store(larger, std::sync::atomic::Ordering::Relaxed);
    let options = ApplyOptions {
        available_bytes: Some(|_| Ok(LARGER.load(std::sync::atomic::Ordering::Relaxed))),
        ..confirmed()
    };
    let needed = larger
        + [bytes("graph-0.redb"), bytes(AGENT_LIBRARY_FILE)]
            .map(|bytes| bytes / 4 + 1024 * 1024)
            .iter()
            .sum::<u64>();
    let expected = [&*format!("needs {needed} bytes of free space")];
    assert_refused_unchanged(dir.path(), &options, &expected, "a full disk");
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn an_unreadable_receipt_of_a_current_store_stops_the_upgrade_of_the_others() {
    let dir = data_dir();
    let library = dir.path().join(AGENT_LIBRARY_FILE);
    drop(
        StorageKernel::create_owner::<medulla_storage::AgentLibraryOwner>(
            &library,
            identity(medulla_persistence_shardops::durable_stores::AGENT_LIBRARY_PHYSICAL_STORE),
            None,
        )
        .unwrap(),
    );
    let batches = medulla_storage_recovery::tables::BATCHES;
    put(&library, batches, ("scope", "batch-1"), UNREADABLE);
    old_graph_shard(dir.path());
    let expected = [AGENT_LIBRARY_FILE, "receipt batch-1 is unreadable"];
    assert_refused_unchanged(dir.path(), &confirmed(), &expected, "a receipt");
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn the_check_ends_with_one_result_and_its_exit_status() {
    let reason = || vec!["a reason".to_string()];
    for (problems, no_way_back, line, code) in [
        (vec![], vec![], "result: ready", 0),
        (vec![], reason(), "result: ready, but no way back", 3),
        (reason(), vec![], "result: refused; no store was changed", 1),
        (
            reason(),
            reason(),
            "result: refused; no store was changed",
            1,
        ),
    ] {
        let explained = !(problems.is_empty() && no_way_back.is_empty());
        let report = Report::checked(Path::new("/data"), Vec::new(), problems, no_way_back);
        let rendered = report.render();
        assert_eq!(report.exit_code, code, "{rendered}");
        assert!(rendered.lines().any(|found| found == line), "{rendered}");
        assert_eq!(rendered.contains("  a reason\n"), explained, "{rendered}");
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R070.1
#[test]
fn a_start_after_a_kill_during_the_check_checks_only_what_is_left() {
    use super::auto_migrate::Step;
    let dir = data_dir();
    let library = old_agent_library(dir.path());
    old_graph_shard(dir.path());
    let held =
        medulla_core_lifecycle::persist_lock::acquire(&dir.path().to_string_lossy()).unwrap();
    let run = |stop: Option<Step>| {
        let mut steps = Vec::new();
        let migration = auto_migrate::migrate_with(dir.path(), &held, confirmed(), |step| {
            steps.push(step);
            if stop == Some(step) {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .unwrap();
        (steps, migration.stores.len())
    };
    // Killed after the first store, then after the second one: no store is checked twice.
    assert_eq!(run(Some(Step::CheckedOne)), (vec![Step::CheckedOne], 0));
    assert_eq!(run(Some(Step::CheckedOne)), (vec![Step::CheckedOne], 0));
    assert_eq!(run(Some(Step::Checked)), (vec![Step::Checked], 0));

    // A store that changed since is checked again.
    let key = ("tenant-a", "agent-b", 2);
    put(
        &library,
        medulla_storage::AGENT_LIBRARY_REVISIONS,
        key,
        b"later",
    );
    let (steps, upgraded) = run(None);
    assert_eq!(steps[..2], [Step::CheckedOne, Step::Checked]);
    assert_eq!(upgraded, 2);
    assert!(!dir
        .path()
        .join(DEFAULT_STAGING_DIRECTORY)
        .join("auto-migrate.checked.json")
        .exists());
}
