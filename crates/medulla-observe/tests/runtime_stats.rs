//! The runtime sampler.

use std::time::Duration;

use medulla_observe::runtime_stats::{is_spinning, RuntimeSampler};

// spec: MEDULLA-OBSERVE-R006.3
// The flagging rule over given window readings, with no runtime and no clock: a worker is
// flagged when its ratio is at least the threshold in the last window and the one before it.
#[test]
fn a_worker_busy_across_two_windows_is_flagged() {
    let previous = [0.95, 0.95, 0.10];
    let last = [0.95, 0.40, 0.99];
    assert!(is_spinning(Some(&last), Some(&previous), 0, 0.5));
    assert!(!is_spinning(Some(&last), Some(&previous), 1, 0.5));
    assert!(!is_spinning(Some(&last), Some(&previous), 2, 0.5));
}

// spec: MEDULLA-OBSERVE-R006.3
#[test]
fn one_busy_window_or_a_missing_window_flags_nothing() {
    let busy = [1.0];
    assert!(!is_spinning(Some(&busy), None, 0, 0.5));
    assert!(!is_spinning(None, Some(&busy), 0, 0.5));
    assert!(!is_spinning(None, None, 0, 0.5));
    assert!(!is_spinning(Some(&busy), Some(&busy), 3, 0.5));
    assert!(is_spinning(Some(&busy), Some(&busy), 0, 1.0));
}

// spec: MEDULLA-OBSERVE-R006.3
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_runtime_reports_no_spinning_worker() {
    let sampler = RuntimeSampler::with_window(Duration::from_millis(50));
    let handle = tokio::runtime::Handle::current();
    sampler.snapshot(&handle);
    for _ in 0..3 {
        tokio::time::sleep(Duration::from_millis(60)).await;
        let snapshot = sampler.snapshot(&handle);
        assert!(snapshot.workers.iter().all(|worker| !worker.spinning));
        assert!(snapshot
            .workers
            .iter()
            .all(|worker| (0.0..=1.0).contains(&worker.busy_ratio)));
    }
}
