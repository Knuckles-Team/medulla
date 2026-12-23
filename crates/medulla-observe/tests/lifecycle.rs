//! The lifecycle token ends every background loop under it before the writer is flushed.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use medulla_observe::lifecycle::Lifecycle;

// spec: MEDULLA-DURABLE-KERNEL-R006.7
#[tokio::test]
async fn a_stopped_token_ends_a_running_loop_and_quiesce_answers_once_it_has() {
    let lifecycle = Lifecycle::new();
    let turns = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&turns);
    let handle = lifecycle.spawn_until_stopped(async move {
        loop {
            counter.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(lifecycle.live(), 1, "the loop runs under the token");
    assert!(turns.load(Ordering::SeqCst) > 1, "the loop turns");
    assert!(!lifecycle.is_stopping());

    lifecycle.stop();
    assert!(lifecycle.quiesce(Duration::from_secs(5)).await);
    handle.await.expect("the loop ended without panicking");
    assert_eq!(lifecycle.live(), 0);
    let at_stop = turns.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        turns.load(Ordering::SeqCst),
        at_stop,
        "no turn after the stop"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R006.7
#[tokio::test]
async fn a_loop_started_after_the_stop_ends_at_once() {
    let lifecycle = Lifecycle::new();
    lifecycle.stop();
    let ran_a_turn = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ran_a_turn);
    lifecycle
        .spawn_until_stopped(async move {
            flag.store(true, Ordering::SeqCst);
            std::future::pending::<()>().await;
        })
        .await
        .expect("the loop ended without panicking");
    assert!(
        !ran_a_turn.load(Ordering::SeqCst),
        "a stopped token starts no turn"
    );
    assert!(lifecycle.quiesce(Duration::from_secs(1)).await);
}

// spec: MEDULLA-DURABLE-KERNEL-R006.7
#[tokio::test]
async fn quiesce_gives_up_at_its_limit_while_a_loop_still_runs() {
    let lifecycle = Lifecycle::new();
    let claim = lifecycle.enter();
    assert!(!lifecycle.quiesce(Duration::from_millis(50)).await);
    drop(claim);
    assert!(lifecycle.quiesce(Duration::from_millis(50)).await);
}

// spec: MEDULLA-DURABLE-KERNEL-R006.10
#[tokio::test]
async fn a_stopped_token_lets_no_work_in_and_waits_for_the_work_it_let_in() {
    let lifecycle = Lifecycle::new();
    let running = lifecycle.admit().expect("work before the stop is let in");
    lifecycle.stop();
    assert!(
        lifecycle.admit().is_none(),
        "work after the stop is refused"
    );
    assert_eq!(
        lifecycle.live(),
        1,
        "a refused piece of work is not counted"
    );
    assert!(!lifecycle.quiesce(Duration::from_millis(50)).await);
    drop(running);
    assert!(lifecycle.quiesce(Duration::from_millis(50)).await);
}
