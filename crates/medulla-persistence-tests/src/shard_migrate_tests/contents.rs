//! A move between shard files carries every table of every scope.
//!
//! The stores here hold a row in each table that the registry declares, and the scopes that a
//! file binds besides its graphs: a read-audit chain and an observer log.

use super::*;
use medulla_persistence_shardops::backup::restore_bundle;
use medulla_persistence_shardops::online_reshard::{graft_graph_from, reserve_graft_destination};
use medulla_persistence_shardops::tenant_catalog::TenantCatalog;
use medulla_storage::{
    export_graph_table_rows, owner_row_key, owner_table_names, visit_graph_scoped_tables,
    GraphTableVisitor, OwnerLayout, RowKey, ShardContents, TABLES_NOT_MOVED,
};
use medulla_storage_recovery::shard_tables::{GRAPH_BLOCKS, GRAPH_HEADS, GRAPH_PIECES};
use medulla_storage_recovery::tables::TableRows;
use medulla_store::redb_store::store_read::encode_meta_with_incarnation;
use medulla_store::redb_store::XSHARD_DECISION_CERTIFICATE;
use std::collections::{BTreeMap, BTreeSet};

const AUDIT: &str = "read-audit~3atenant~2falpha";
const OBSERVER: &str = "observer-log~3atenant";

/// Writes one row of `graph` into every graph-scoped table.
struct SeedRows<'m, 'g> {
    member: &'m medulla_transaction::AdmittedOwnerWrite<'g, GraphShardOwner>,
    graph: &'m str,
}

impl GraphTableVisitor for SeedRows<'_, '_> {
    fn visit<K, V>(&mut self, definition: TableDefinition<'static, K, V>) -> Result<(), String>
    where
        K: redb::Key + 'static,
        for<'k> K::SelfType<'k>: OwnerRowScope + OwnerRowScopeStart<'k>,
        V: redb::Value + 'static,
    {
        let key: K::SelfType<'_> = OwnerRowScopeStart::scope_start(self.graph);
        let value = match V::fixed_width() {
            Some(width) => vec![1_u8; width],
            None => format!("row of {}", self.graph).into_bytes(),
        };
        self.member
            .open_scoped_table(definition)?
            .insert(key, V::from_bytes(&value))
    }
}

/// Fill the shard file at `path`: every table of each scope, and a catalog row for each graph.
/// With `file_rows`, also one row of its own in every table that belongs to the whole file.
fn seed_every_table(path: &Path, scopes: &[&str], file_rows: Option<u64>) {
    let shard = Shard::open(path).unwrap();
    let members = shard.graph_members(scopes).unwrap();
    let (group, batches) = shard
        .admit_maintenance(&members, "seed-every-table")
        .unwrap();
    let write = ShardWrite::open(&shard, &group, &members, &batches).unwrap();
    for graph in scopes {
        let member = write.graph(graph).unwrap();
        visit_graph_scoped_tables(&mut SeedRows { member, graph }).unwrap();
        if ![AUDIT, OBSERVER].contains(graph) {
            let meta =
                encode_meta_with_incarnation(graph, GraphType::Global, "incarnation:test").unwrap();
            let mut catalog = write.control().open_table(GRAPH_META).unwrap();
            catalog.insert(*graph, meta.as_slice()).unwrap();
        }
    }
    if let Some(file) = file_rows {
        let (name, row) = (format!("row-{file}"), format!("value-{file}"));
        let control = write.control();
        macro_rules! by_name {
            ($($table:expr),+) => {$(
                control.open_table($table).unwrap().insert(name.as_str(), row.as_bytes()).unwrap();
            )+};
        }
        by_name!(
            XSHARD_DECISION_CERTIFICATE,
            medulla_storage_recovery::shard_tables::MATVIEWS,
            medulla_storage_recovery::shard_tables::PLAN_MATVIEWS,
            medulla_storage_recovery::shard_tables::MATVIEW_OPERATOR_STATE,
            medulla_storage_recovery::shard_tables::SERIES_META,
            medulla_storage_recovery::shard_tables::SERIES_PROJECTION_STATE
        );
        let mut prepared = control.open_table(XSHARD_PREPARE).unwrap();
        prepared.insert((name.as_str(), 1), row.as_bytes()).unwrap();
        let mut decisions = control.open_table(XSHARD_DECISION).unwrap();
        decisions.insert(name.as_str(), 1_u8).unwrap();
        let mut log = control.open_table(RAFT_LOG).unwrap();
        log.insert((file, 7), row.as_bytes()).unwrap();
        let mut meta = control.open_table(RAFT_META).unwrap();
        meta.insert((file, "vote"), row.as_bytes()).unwrap();
        let mut chunks = control
            .open_table(medulla_storage_recovery::shard_tables::SERIES_CHUNKS)
            .unwrap();
        chunks.insert((name.as_str(), 0), row.as_bytes()).unwrap();
    }
    write.finish().unwrap();
    shard.commit_drain(group, &batches, 1).unwrap();
}

/// What each scope of the store holds, read table by table through its own scope.
fn scopes_of(dir: &Path) -> BTreeMap<String, Vec<TableRows>> {
    let mut scopes = BTreeMap::new();
    for path in discover_indexed_shards(dir).unwrap() {
        let shard = Shard::open(&path).unwrap();
        for name in shard.kernel().bound_graph_scopes().unwrap() {
            let handle = shard.graph(&name).unwrap();
            let read = shard.read(&handle).unwrap();
            let mut tables = export_graph_table_rows(&read).unwrap();
            macro_rules! paged {
                ($table:expr) => {
                    TableRows {
                        table: name_of($table).to_string(),
                        rows: read
                            .scoped_owner_table($table)
                            .unwrap()
                            .scope_rows()
                            .unwrap()
                            .map(|row| (Vec::new(), row.unwrap().1.value().to_vec()))
                            .collect(),
                    }
                };
            }
            tables.push(paged!(GRAPH_BLOCKS));
            tables.push(paged!(GRAPH_HEADS));
            tables.push(paged!(GRAPH_PIECES));
            assert!(scopes.insert(name, tables).is_none());
        }
    }
    scopes
}

/// The rows of every file-wide table of the store that a move carries, by table.
fn file_rows_of(dir: &Path) -> BTreeMap<&'static str, usize> {
    let mut counts = BTreeMap::new();
    for path in discover_indexed_shards(dir).unwrap() {
        macro_rules! count {
            ($($table:expr),+ $(,)?) => {$(
                *counts.entry(name_of($table)).or_insert(0) += control_row_count(&path, $table);
            )+};
        }
        count!(
            GRAPH_META,
            RAFT_LOG,
            RAFT_META,
            XSHARD_PREPARE,
            XSHARD_DECISION,
            XSHARD_DECISION_CERTIFICATE,
            medulla_storage_recovery::shard_tables::MATVIEWS,
            medulla_storage_recovery::shard_tables::PLAN_MATVIEWS,
            medulla_storage_recovery::shard_tables::MATVIEW_OPERATOR_STATE,
            medulla_storage_recovery::shard_tables::SERIES_CHUNKS,
            medulla_storage_recovery::shard_tables::SERIES_META,
            medulla_storage_recovery::shard_tables::SERIES_PROJECTION_STATE,
        );
    }
    counts
}

fn name_of<K: redb::Key + 'static, V: redb::Value + 'static>(
    table: TableDefinition<'static, K, V>,
) -> &'static str {
    let name = redb::TableHandle::name(&table).to_string();
    owner_table_names(OwnerLayout::GraphShard)
        .iter()
        .copied()
        .find(|declared| *declared == name)
        .expect("a declared table")
}

fn contents_of(dir: &Path) -> ShardContents {
    let mut contents = ShardContents::default();
    for path in discover_indexed_shards(dir).unwrap() {
        contents.add(Shard::open(&path).unwrap().kernel()).unwrap();
    }
    contents
}

/// Three shard files with a row in every table, each scope on the file it hashes to.
fn full_store(dir: &Path) -> Vec<&'static str> {
    std::fs::create_dir_all(dir).unwrap();
    let scopes = vec!["alpha", "beta", "gamma", "delta", AUDIT, OBSERVER];
    for file in 0..3 {
        let here: Vec<&str> = scopes
            .iter()
            .copied()
            .filter(|scope| shard_index(scope, 3) == file)
            .collect();
        seed_every_table(&dir.join(shard_filename(file)), &here, Some(file as u64));
    }
    scopes
}

/// The registry decides what a move carries: a table that is declared and neither moved nor named
/// as left out fails here, as does a scope without a catalog row.
// spec: MEDULLA-DURABLE-KERNEL-R862.4
#[test]
fn a_move_carries_every_table_of_every_scope() {
    let root = local_test_dir("contents-move");
    let source = root.join("source");
    let scopes = full_store(&source);
    let before = scopes_of(&source);
    let file_rows = file_rows_of(&source);

    // The proof is as strong as its store: a row in each declared table.
    let declared = owner_table_names(OwnerLayout::GraphShard);
    let by_scope: BTreeSet<&str> = declared
        .iter()
        .copied()
        .filter(|name| owner_row_key(name, OwnerLayout::GraphShard) == RowKey::ScopePrefixed)
        .collect();
    assert_eq!(before.len(), scopes.len());
    for (scope, tables) in &before {
        for name in &by_scope {
            assert!(
                tables
                    .iter()
                    .any(|table| table.table == *name && !table.rows.is_empty()),
                "{scope} has no row in {name}"
            );
        }
    }
    for name in declared.iter().filter(|name| !by_scope.contains(*name)) {
        let left_out = TABLES_NOT_MOVED.iter().any(|(table, _)| table == name);
        let rows = file_rows.get(name).copied().unwrap_or_default();
        assert!(
            left_out != (rows > 0),
            "{name}: {rows} rows, left out: {left_out}"
        );
    }

    let untouched = digests_of(&source);
    for k in [1, 2, 3, 5] {
        let target = root.join(format!("k{k}"));
        let report = copy_to_shards(&source, &target, k).unwrap();
        assert_eq!(report.graphs, 4, "k={k}");
        assert_eq!(scopes_of(&target), before, "k={k}");
        assert_eq!(file_rows_of(&target), file_rows, "k={k}");
        for scope in &scopes {
            let home = Shard::open(&target.join(shard_filename(shard_index(scope, k)))).unwrap();
            assert!(home
                .kernel()
                .bound_graph_scopes()
                .unwrap()
                .contains(&scope.to_string()));
        }
        assert_eq!(digests_of(&source), untouched, "k={k}: the source changed");
        assert!(!target.join(".shard-migrate-source").exists());
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// The comparison names the table and the scope of a row that is missing or changed.
// spec: MEDULLA-DURABLE-KERNEL-R862.4
#[test]
fn a_lost_or_changed_row_is_named() {
    let root = local_test_dir("contents-named");
    let (full, moved) = (root.join("full"), root.join("moved"));
    full_store(&full);
    let before = contents_of(&full);
    copy_to_shards(&full, &moved, 2).unwrap();
    before.require_moved_to(&contents_of(&moved)).unwrap();

    let alpha = moved.join(shard_filename(shard_index("alpha", 2)));
    let change = |operation: &str, remove: bool| {
        let shard = Shard::open(&alpha).unwrap();
        let members = shard.graph_members(&["alpha"]).unwrap();
        let (group, batches) = shard.admit_maintenance(&members, operation).unwrap();
        let write = ShardWrite::open(&shard, &group, &members, &batches).unwrap();
        {
            let member = write.graph("alpha").unwrap();
            let mut blocks = member.open_scoped_table(GRAPH_BLOCKS).unwrap();
            if remove {
                blocks.remove(("alpha", 0)).unwrap();
            } else {
                blocks.insert(("alpha", 0), &b"other"[..]).unwrap();
            }
        }
        write.finish().unwrap();
        shard.commit_drain(group, &batches, 2).unwrap();
    };
    change("change-a-row", false);
    let changed = before.require_moved_to(&contents_of(&moved)).unwrap_err();
    assert!(changed.starts_with("MOVE_INCOMPLETE"), "{changed}");
    assert!(
        changed.contains(
            "table graph_blocks of 'alpha': 1 rows before, 1 rows after, with other content"
        ),
        "{changed}"
    );
    change("remove-a-row", true);
    let lost = before.require_moved_to(&contents_of(&moved)).unwrap_err();
    assert!(
        lost.contains("table graph_blocks of 'alpha': 1 rows before, 0 rows after"),
        "{lost}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// A store with a table this build does not know is refused by the name of the table.
// spec: MEDULLA-DURABLE-KERNEL-R862.4
#[test]
fn an_unknown_table_is_refused_by_name() {
    let root = local_test_dir("contents-unknown");
    let source = root.join("source");
    std::fs::create_dir(&source).unwrap();
    let path = source.join(shard_filename(0));
    seed_every_table(&path, &["alpha"], None);
    let database = redb::Database::open(&path).unwrap();
    let write = database.begin_write().unwrap();
    write
        .open_table(TableDefinition::<&str, &str>::new(
            "table_of_a_later_release",
        ))
        .unwrap()
        .insert("key", "value")
        .unwrap();
    write.commit().unwrap();
    drop(database);
    let error = copy_to_shards(&source, &root.join("target"), 2).unwrap_err();
    assert!(error.contains("table_of_a_later_release"), "{error}");
    std::fs::remove_dir_all(root).unwrap();
}

/// Rows that an earlier online move left behind in the old file are named and do not stop the move
/// of the graph, which lives in another file.
// spec: MEDULLA-DURABLE-KERNEL-R862.4
#[test]
fn rows_left_by_an_earlier_online_move_are_named() {
    let root = local_test_dir("contents-left");
    let source = root.join("source");
    full_store(&source);
    let before = scopes_of(&source);
    let other = source.join(shard_filename((shard_index("alpha", 3) + 1) % 3));
    let database = redb::Database::open(&other).unwrap();
    let write = database.begin_write().unwrap();
    write
        .open_table(TableDefinition::<(&str, &str), &[u8]>::new(
            "work_item_run_checkpoints",
        ))
        .unwrap()
        .insert(("alpha", "left"), &b"old"[..])
        .unwrap();
    write.commit().unwrap();
    drop(database);
    let target = root.join("target");
    let report = copy_to_shards(&source, &target, 2).unwrap();
    assert_eq!(
        report.unbound_rows,
        ["1 rows of 'alpha' in work_item_run_checkpoints"]
    );
    assert!(report.uncatalogued_scopes.is_empty());
    assert_eq!(scopes_of(&target), before);
    std::fs::remove_dir_all(root).unwrap();
}

fn backup_of(dir: &Path, bundle: &Path) {
    let backend = RedbBackend::open(dir.to_string_lossy().to_string(), 64).unwrap();
    backend
        .backup(bundle, "test-engine", 1_700_000_000, "nightly", &[])
        .unwrap();
    backend.shutdown();
}

/// Backup and restore, four times in a row and with other shard counts, reproduce the store. An
/// explicit placement is followed each time: the graph lies where the engine looks for it.
// spec: MEDULLA-DURABLE-KERNEL-R862.4
#[tokio::test(flavor = "multi_thread")]
async fn a_restored_store_is_backed_up_and_restored_again() {
    #[cfg(feature = "security")]
    let _env_lock = medulla_kernel::crypto::acquire_test_env_lock().await;
    let root = local_test_dir("contents-chain");
    let mut store = root.join("store-0");
    std::fs::create_dir_all(&store).unwrap();
    let pinned = (shard_index("alpha", 3) + 1) % 3;
    {
        let catalog = TenantCatalog::open(store.to_str().unwrap()).unwrap();
        catalog.assign("alpha", pinned as u32, None).unwrap();
        for file in 0..3 {
            let here: Vec<&str> = ["alpha", "beta", "gamma", AUDIT, OBSERVER]
                .into_iter()
                .filter(|scope| catalog.resolve_shard(scope, 3) == file)
                .collect();
            seed_every_table(&store.join(shard_filename(file)), &here, None);
        }
    }
    let before = scopes_of(&store);
    assert_eq!(before.len(), 5);
    for (step, k) in [3, 2, 5, 3].into_iter().enumerate() {
        let bundle = root.join(format!("bundle-{step}"));
        backup_of(&store, &bundle);
        store = root.join(format!("store-{}", step + 1));
        restore_bundle(&bundle, &store, k, None)
            .unwrap_or_else(|error| panic!("restore {step} at {k} shards: {error}"));
        assert_eq!(scopes_of(&store), before, "restore {step} at {k} shards");
        let home = Shard::open(&store.join(shard_filename(pinned % k))).unwrap();
        assert!(home
            .kernel()
            .bound_graph_scopes()
            .unwrap()
            .contains(&"alpha".to_string()));
    }

    // The same for a change of the shard count in place, twice.
    for k in [4, 3] {
        migrate_in_place(store.to_str().unwrap(), k).unwrap();
        assert_eq!(scopes_of(&store), before, "in place at {k} shards");
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// A graph that was moved online, then moved again by a change of the shard count, is found by a
/// server that starts on the result, and can be moved online once more.
// spec: MEDULLA-DURABLE-KERNEL-R862.4
#[tokio::test(flavor = "multi_thread")]
async fn a_graph_moved_online_is_found_after_a_change_of_the_shard_count() {
    #[cfg(feature = "security")]
    let _env_lock = medulla_kernel::crypto::acquire_test_env_lock().await;
    let root = local_test_dir("contents-online");
    let dir = root.to_string_lossy().to_string();
    let graphs = ["alpha", "beta"];
    seed_at_k(&dir, 4, &graphs).await;
    drop(TenantCatalog::open(&dir).unwrap());
    let found = |backend: &RedbBackend| {
        for graph in graphs {
            let dump = backend.read_graph_dump_blocking(graph).unwrap().unwrap();
            assert_eq!((dump.nodes.len(), dump.edges.len()), (2, 1), "{graph}");
        }
    };
    for k in [4, 8, 4] {
        if k != 4 || discover_indexed_shards(&root).unwrap().len() != 4 {
            migrate_in_place(&dir, k).unwrap();
        }
        let backend = RedbBackend::open(dir.clone(), 256).unwrap();
        assert_eq!(backend.shard_count(), k);
        found(&backend);
        let now = backend.catalog().unwrap().resolve_shard("alpha", k);
        backend
            .reshard_graph("alpha", ((now + 1) % k) as u32)
            .await
            .unwrap_or_else(|error| panic!("online move at {k} shards: {error}"));
        found(&backend);
        backend.shutdown();
    }
    let _ = std::fs::remove_dir_all(root);
}

/// A bundle never holds the state of a move, so a backup and a move refuse each other.
// spec: MEDULLA-DURABLE-KERNEL-R862.10.1
#[tokio::test(flavor = "multi_thread")]
async fn a_backup_and_an_online_move_refuse_each_other() {
    #[cfg(feature = "security")]
    let _env_lock = medulla_kernel::crypto::acquire_test_env_lock().await;
    let root = local_test_dir("contents-backup-move");
    let store = root.join("store");
    std::fs::create_dir_all(&store).unwrap();
    let dir = store.to_string_lossy().to_string();
    seed_at_k(&dir, 2, &["alpha"]).await;
    drop(TenantCatalog::open(&dir).unwrap());
    let backend = RedbBackend::open(dir, 256).unwrap();
    let now = backend.catalog().unwrap().resolve_shard("alpha", 2);
    let target = 1 - now as u32;
    let back_up = |name: &str| {
        backend.backup_checked(
            &root.join(name),
            "test-engine",
            1_700_000_000,
            "",
            &[],
            None,
        )
    };

    let moving = backend.move_or_backup().start_move().unwrap();
    let refused = back_up("during-a-move").unwrap_err();
    assert_eq!(
        refused.check,
        medulla_persistence_shardops::refused_check::RefusedCheck::MovingGraph
    );
    assert!(!root.join("during-a-move").exists());
    drop(moving);
    back_up("after-the-move").unwrap();

    let running = backend.move_or_backup().start_backup().unwrap();
    let refused = backend.reshard_graph("alpha", target).await.unwrap_err();
    assert!(refused.starts_with("BACKUP_RUNNING: "), "{refused}");
    assert_eq!(
        backend.catalog().unwrap().resolve_shard("alpha", 2),
        now,
        "the graph stays where it was"
    );
    drop(running);
    backend.reshard_graph("alpha", target).await.unwrap();
    back_up("after-both").unwrap();
    backend.shutdown();
    std::fs::remove_dir_all(root).unwrap();
}

/// A graph that leaves a shard and comes back continues its audit chain where the other shard left
/// it, not where this shard's writer had stopped.
// spec: MEDULLA-DURABLE-KERNEL-R862.4
#[cfg(feature = "security")]
#[tokio::test(flavor = "multi_thread")]
async fn an_audit_chain_continues_after_a_move_there_and_back() {
    use medulla_store::redb_store::audit_machine::AUDIT_MACHINE;
    let _env_lock = medulla_kernel::crypto::acquire_test_env_lock().await;
    let root = local_test_dir("contents-audit");
    let dir = root.to_string_lossy().to_string();
    seed_at_k(&dir, 2, &["alpha"]).await;
    drop(TenantCatalog::open(&dir).unwrap());
    let backend = RedbBackend::open(dir, 256).unwrap();
    let mut lines = Vec::new();
    for request in 0..4 {
        let event = medulla_store::redb_store::OperationAuditEvent {
            tenant: "tenant".to_string(),
            principal: "principal".to_string(),
            op: "RecordEffectReceipt".to_string(),
            surface: "engine".to_string(),
            params_sha256: "a".repeat(64),
            status: AUDIT_MACHINE.initial,
            request_id: format!("request-{request}"),
            audit_class: "event".to_string(),
            subject_iri: None,
            policy_iri: None,
            evidence: Default::default(),
        };
        lines.push(backend.audit_append("alpha", event).await.unwrap().seq);
        let report = backend.audit_verify_blocking("alpha").unwrap();
        assert!(report.ok, "after line {request}: {}", report.detail);
        let now = backend.catalog().unwrap().resolve_shard("alpha", 2);
        backend
            .reshard_graph("alpha", 1 - now as u32)
            .await
            .unwrap();
    }
    assert!(
        lines.windows(2).all(|pair| pair[1] == pair[0] + 1),
        "{lines:?}"
    );
    backend.shutdown();
    std::fs::remove_dir_all(root).unwrap();
}

/// An online move refuses a destination with rows that it did not write, also when they lie in one
/// table only. It completes on the reservation of a move that was cut off, and nobody else writes
/// there in between.
// spec: MEDULLA-DURABLE-KERNEL-R862.6
#[test]
fn an_online_move_does_not_replace_another_copy() {
    let root = local_test_dir("contents-destination");
    let file = |name: &str| {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(shard_filename(0))
    };
    seed_every_table(&file("source"), &["alpha"], None);
    seed_every_table(&file("whole"), &["alpha"], None);
    // One row, in a table that no other check looks at, and no catalog row.
    const CHECKPOINTS: TableDefinition<'static, (&str, &str), &[u8]> =
        TableDefinition::new("work_item_run_checkpoints");
    {
        let shard = Shard::open(&file("one")).unwrap();
        let members = shard.graph_members(&["alpha"]).unwrap();
        let (group, batches) = shard.admit_maintenance(&members, "one-row").unwrap();
        let write = ShardWrite::open(&shard, &group, &members, &batches).unwrap();
        write
            .graph("alpha")
            .unwrap()
            .open_scoped_table(CHECKPOINTS)
            .unwrap()
            .insert(("alpha", "run"), &b"only copy"[..])
            .unwrap();
        write.finish().unwrap();
        shard.commit_drain(group, &batches, 1).unwrap();
    }
    let source_before = contents_of(&root.join("source"));
    for name in ["whole", "one"] {
        let before = scopes_of(&root.join(name));
        {
            let source = Shard::open(&file("source")).unwrap();
            let destination = Shard::open(&file(name)).unwrap();
            for refusal in [
                reserve_graft_destination(&destination, &source, "alpha").unwrap_err(),
                graft_graph_from(&destination, &source, "alpha").unwrap_err(),
            ] {
                assert!(
                    refusal.starts_with("GRAPH_COPY_ON_DESTINATION: "),
                    "{refusal}"
                );
                assert!(refusal.contains("work_item_run_checkpoints"), "{refusal}");
            }
        }
        assert_eq!(scopes_of(&root.join(name)), before, "{name}");
    }
    assert_eq!(contents_of(&root.join("source")), source_before);

    let rows = scopes_of(&root.join("source"));
    {
        let source = Shard::open(&file("source")).unwrap();
        let destination = Shard::open(&file("cut-off")).unwrap();
        reserve_graft_destination(&destination, &source, "alpha").unwrap();
        let members = destination.graph_members(&["alpha"]).unwrap();
        assert!(destination
            .admit_maintenance(&members, "wrong-route")
            .is_err());
        reserve_graft_destination(&destination, &source, "alpha").unwrap();
        graft_graph_from(&destination, &source, "alpha").unwrap();
    }
    assert_eq!(scopes_of(&root.join("cut-off")), rows);
    std::fs::remove_dir_all(root).unwrap();
}
