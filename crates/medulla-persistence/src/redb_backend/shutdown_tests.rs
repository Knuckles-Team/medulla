use super::*;
use medulla_storage::StoreOpenOptions;
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(60);

/// Whoever drops a backend can open its store again at once, also when the closing scan is slow.
// spec: MEDULLA-DURABLE-KERNEL-R006.9
#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_backend_is_open_again_at_once_after_a_slow_closing_scan() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let dir = tempfile::tempdir().expect("directory");
    let open = || RedbBackend::open_with_shards(dir.path().to_string_lossy().to_string(), 64, 1);
    let backend = open().expect("open");
    backend
        .raft_log_append(0, vec![(1, vec![1; 32])])
        .await
        .expect("durable write");
    let scanned = Arc::new(AtomicBool::new(false));
    let slow = Arc::clone(&scanned);
    medulla_storage::physical::clean_marker::hook_closing_scan(
        std::path::Path::new(&backend.shards[0].db_path),
        move || {
            std::thread::sleep(Duration::from_millis(1500));
            slow.store(true, Ordering::SeqCst);
        },
    );

    drop(backend);

    assert!(
        scanned.load(Ordering::SeqCst),
        "the drop waits for the scan"
    );
    let reopened = open().expect("the store opens at once");
    assert_eq!(reopened.close(), Ok(()));
}

/// A backend that can not release its store says so to the caller.
// spec: MEDULLA-DURABLE-KERNEL-R006.9
#[tokio::test(flavor = "multi_thread")]
async fn a_store_that_is_still_held_is_an_error_of_the_close() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let dir = tempfile::tempdir().expect("directory");
    let open = || RedbBackend::open_with_shards(dir.path().to_string_lossy().to_string(), 64, 1);
    let first = open().expect("open");
    first.shutdown();
    let holder = open().expect("a second holder");
    let error = first.close().expect_err("the file is held");
    assert!(error.contains("graph-0.redb"), "{error}");
    assert_eq!(holder.close(), Ok(()));
    assert_eq!(first.close(), Ok(()));
}

/// A stop tells every shard before it waits for one: while the first shard is still busy, the
/// second one closes its file. The stop then waits for the first one until it is closed as well.
// spec: MEDULLA-DURABLE-KERNEL-R006.9
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_first_shard_delays_no_other_close_and_is_waited_for() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let dir = tempfile::tempdir().expect("directory");
    let (control, entered, release_tx) = RedbGroupCommitTestControl::new();
    let backend = Arc::new(
        RedbBackend::open_with_shards_and_config(
            dir.path().to_string_lossy().to_string(),
            64,
            2,
            RedbGroupCommitConfig {
                linger: Duration::from_millis(2),
                shallow_threshold: 32,
                enqueue_timeout: Duration::from_secs(5),
                test_control: Some(control),
            },
            StoreOpenOptions::default(),
            &medulla_kernel::crypto::AtRestConfig::from_env().expect("crypto"),
        )
        .expect("open"),
    );
    let mut release = ReleaseOnDrop::new(release_tx);
    let slow = std::path::PathBuf::from(&backend.shards[0].db_path);
    let other = std::path::PathBuf::from(&backend.shards[1].db_path);

    // Hold the writer of the first shard inside a commit that nobody was answered for.
    let (done, answered) = oneshot::channel();
    backend.shards[0]
        .tx
        .send(Cmd::RaftLogAppend {
            group_id: 0,
            entries: vec![(1, vec![1; 32])],
            done,
        })
        .expect("writer thread alive");
    tokio::task::spawn_blocking(move || {
        medulla_kernel::test_rendezvous::recv_within(&entered, "the first shard's writer");
    })
    .await
    .expect("the writer is held");

    let stopping = {
        let backend = Arc::clone(&backend);
        tokio::task::spawn_blocking(move || backend.shutdown())
    };
    let started = Instant::now();
    while medulla_storage::store_closed_cleanly(&other) != Ok(true) {
        assert!(started.elapsed() < PATIENCE, "the second shard stays open");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        !stopping.is_finished(),
        "the stop waits for the first shard"
    );
    assert_ne!(medulla_storage::store_closed_cleanly(&slow), Ok(true));

    release.release().expect("the writer is still held");
    stopping.await.expect("the stop ends");
    answered
        .await
        .expect("the writer answers")
        .expect("the held write is durable");
    assert_eq!(medulla_storage::store_closed_cleanly(&slow), Ok(true));
}
