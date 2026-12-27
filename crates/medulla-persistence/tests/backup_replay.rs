//! Point-in-time restore from archive segments (`MEDULLA-ENGINE-PARITY-R016.2`
//! and `MEDULLA-ENGINE-PARITY-R016.3`).
#![cfg(all(feature = "redb", feature = "object-store", feature = "test-support"))]

use medulla_persistence::backup_replay::{archive_bounds, replay_archive};
use medulla_persistence::redb_backend::RedbBackend;
use medulla_persistence_shardops::backup::restore_bundle;
use medulla_protocol_types::mutation_batch::VersionExpectation;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_storage::ledger_scope_key;
use medulla_storage_recovery::object::archive::ArchivePolicy;
use medulla_storage_recovery::recovery::archive::{replay_to, ArchiveRefusal, ReplayTarget};
use medulla_store_apply::redb_store::scrub::ScrubBudget;

#[path = "common/replay_archive.rs"]
mod replay_archive;
use crate::replay_fixture;
use replay_archive::{archive, bundle_of, TENANT};
use replay_fixture::{batch, commit_range, commit_range_after, GRAPH};

/// The scope key the store committed the fixture batches under: the store binds the identity a
/// batch commits to, so the key is read from the stored record rather than rebuilt from the batch.
async fn stored_scope(backend: &RedbBackend) -> String {
    let record = PersistenceBackend::read_mutation_batch(backend, GRAPH, "b0")
        .await
        .unwrap()
        .expect("the first batch is stored");
    ledger_scope_key(&record.identity)
}

// spec: MEDULLA-ENGINE-PARITY-R016.2
#[tokio::test(flavor = "multi_thread")]
async fn replay_applies_segments_to_the_target_and_refuses_past_the_end() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let root = tempfile::tempdir().unwrap();
    let source_dir = root.path().join("source");
    let bundle = root.path().join("bundle");
    let archive = archive();

    // 10 batches inside the bundle, 20 further batches only in the archive.
    let source = RedbBackend::open(source_dir.to_string_lossy().into_owned(), 64).unwrap();
    commit_range(&source, 0..10).await;
    bundle_of(&source, &bundle);
    // The backup folded the rows, and so does the scrub at the end of the graph. Each is a commit
    // of the store itself, at sequence 11 and 22.
    commit_range_after(&source, 10..20, 1).await;
    let whole = ScrubBudget { rows: 1_000 };
    source.scrub_step(whole).await.unwrap();
    commit_range_after(&source, 20..30, 2).await;
    let scope = stored_scope(&source).await;
    let policy = ArchivePolicy {
        segment_bytes: 4 * 1024,
        retain_s: 3_600,
        interval_s: 10,
    };
    let pass = source
        .archive_pass(&archive, TENANT, &policy)
        .await
        .unwrap();
    // Every commit is drained with one record of the shard's control scope; the archive holds
    // the data scope's records only.
    assert_eq!(pass.records_archived, 32);
    drop(source);

    assert_eq!(
        archive.list_scopes(TENANT).await.unwrap(),
        vec![scope.clone()]
    );

    // A target past the archive end refuses and the destination stays untouched.
    let bounds = archive_bounds(&archive, TENANT).await.unwrap();
    assert_eq!(bounds.end_sequence, 32);
    let past = ReplayTarget::Sequence(33);
    assert!(matches!(
        replay_to(&past, &bounds),
        Err(ArchiveRefusal::TargetPastArchiveEnd { .. })
    ));
    let untouched = root.path().join("untouched");
    assert!(!untouched.exists());

    // A target inside the archive replays exactly the records between.
    let restored = root.path().join("restored");
    restore_bundle(&bundle, &restored, 1, None).unwrap();
    let report = replay_archive(&restored, 1, &archive, TENANT, &ReplayTarget::Sequence(25))
        .await
        .unwrap();
    assert_eq!(report.records_applied, 14);
    assert_eq!(report.final_sequence.get(&scope), Some(&25));
    assert!(report.segments_replayed >= 1);

    let reopened =
        RedbBackend::open_with_shards(restored.to_string_lossy().into_owned(), 64, 1).unwrap();
    for index in 0..23 {
        let record =
            PersistenceBackend::read_mutation_batch(&reopened, GRAPH, &format!("b{index}"))
                .await
                .unwrap();
        assert!(record.is_some(), "batch b{index} is in the restored ledger");
    }
    for index in 23..30 {
        let record =
            PersistenceBackend::read_mutation_batch(&reopened, GRAPH, &format!("b{index}"))
                .await
                .unwrap();
        assert!(record.is_none(), "batch b{index} is past the target");
    }
    // The restore's shard migration appends one graft marker to the scope, so the restored
    // ledger runs one sequence ahead of the archive: the target 25 becomes 26.
    assert_eq!(
        reopened.last_committed_sequences().unwrap().get(&scope),
        Some(&26)
    );

    // The restored engine is a working one: it accepts the next commit of the scope, written
    // against the restored scope's own version, whose control-scope drain record is written
    // afresh by the shard itself.
    let mut next_batch = batch(23);
    next_batch.version_expectation = VersionExpectation::Graph(26);
    PersistenceBackend::commit_mutation_batch(&reopened, GRAPH, &next_batch, None, 2_000)
        .await
        .expect("the restored store commits the next batch");
    let next = PersistenceBackend::read_mutation_batch(&reopened, GRAPH, "b23")
        .await
        .unwrap();
    assert!(next.is_some(), "the restored store holds the next batch");
    assert_eq!(
        reopened.last_committed_sequences().unwrap().get(&scope),
        Some(&27)
    );
}

// spec: MEDULLA-ENGINE-PARITY-R016.2
#[tokio::test(flavor = "multi_thread")]
async fn replay_refuses_a_batch_not_bound_to_the_store_being_restored() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let root = tempfile::tempdir().unwrap();
    let store =
        RedbBackend::open(root.path().join("store").to_string_lossy().into_owned(), 64).unwrap();
    commit_range(&store, 0..1).await;
    let stored = PersistenceBackend::read_mutation_batch(&store, GRAPH, "b0")
        .await
        .unwrap()
        .expect("the first batch is stored");

    // A caller batch carries the caller's tenant, not the shard identity: replay never binds it.
    let caller = store
        .commit_bound_mutation_batch(GRAPH, &batch(1), None, 2_000)
        .await
        .unwrap_err();
    assert!(caller.contains("BATCH_NOT_BOUND_TO_STORE"), "{caller}");

    // A batch bound to another graph's shard scope is refused, never rebound to this one.
    let other = store
        .commit_bound_mutation_batch("another-graph", &stored.batch, None, 2_000)
        .await
        .unwrap_err();
    assert!(other.contains("BATCH_NOT_BOUND_TO_STORE"), "{other}");

    // The refusals wrote nothing: the scope is still at its first commit.
    assert!(PersistenceBackend::read_mutation_batch(&store, GRAPH, "b1")
        .await
        .unwrap()
        .is_none());
}

// spec: MEDULLA-ENGINE-PARITY-R016.3
#[ignore = "nightly restore drill"]
#[tokio::test(flavor = "multi_thread")]
async fn restore_drill_has_no_lost_sequences() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let root = tempfile::tempdir().unwrap();
    let source_dir = root.path().join("source");
    let bundle = root.path().join("bundle");
    let archive = archive();
    let mut since = std::time::Instant::now();
    let mut stage = |name: &str| {
        println!("drill stage: {name} {:.1} s", since.elapsed().as_secs_f64());
        since = std::time::Instant::now();
    };

    let source = RedbBackend::open(source_dir.to_string_lossy().into_owned(), 1024).unwrap();
    bundle_of(&source, &bundle);
    commit_range(&source, 0..100_000).await;
    stage("write 100,000 records");
    let scope = stored_scope(&source).await;
    let policy = ArchivePolicy {
        segment_bytes: 64 * 1024 * 1024,
        retain_s: 3_600,
        interval_s: 10,
    };
    let pass = source
        .archive_pass(&archive, TENANT, &policy)
        .await
        .unwrap();
    assert_eq!(pass.records_archived, 100_000);
    stage("archive");
    drop(source);
    stage("close the source");

    let restored = root.path().join("restored");
    restore_bundle(&bundle, &restored, 1, None).unwrap();
    stage("restore the bundle");
    let target = ReplayTarget::Sequence(50_000);
    let report = replay_archive(&restored, 1, &archive, TENANT, &target)
        .await
        .unwrap();
    assert_eq!(report.final_sequence.get(&scope), Some(&50_000));
    assert_eq!(report.records_applied, 50_000);
    stage("replay 50,000 records and close");

    let reopened =
        RedbBackend::open_with_shards(restored.to_string_lossy().into_owned(), 1024, 1).unwrap();
    stage("open the restored store");
    for index in 0..50_000u64 {
        let record =
            PersistenceBackend::read_mutation_batch(&reopened, GRAPH, &format!("b{index}"))
                .await
                .unwrap();
        assert!(record.is_some(), "sequence {} is missing", index + 1);
    }
    let after = PersistenceBackend::read_mutation_batch(&reopened, GRAPH, "b50000")
        .await
        .unwrap();
    assert!(after.is_none(), "no sequence past the target is restored");
    stage("read 50,000 records");
    drop(reopened);
    stage("close the restored store");

    // The same restore again is a no-op.
    let again = replay_archive(&restored, 1, &archive, TENANT, &target)
        .await
        .unwrap();
    assert_eq!(again.records_applied, 0);
}
