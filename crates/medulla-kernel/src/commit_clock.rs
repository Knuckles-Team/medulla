//! Where the seconds of one shared commit go (MEDULLA-TYPED-PACKS-R106.35).
//!
//! A writer that wants to know opens a [`CommitClock`] for its commit. Every stage the commit
//! passes notes its time on the clock of the running task or thread; without a clock a note costs
//! one look at a thread-local. A clock only measures: no stage reads it.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// A stage of a commit. `Sync` is a part of `Write`; `Hold` of `Publish`, `Indexes` of `Hold` and
/// `Text` of `Indexes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The evaluation before the lane of the graph is taken.
    Evaluate,
    /// The wait for what the writer named before its lane.
    Ready,
    /// The wait for the lane of the graph.
    Lane,
    /// The wait for the writer thread of the store file.
    Queue,
    /// The work of the writer thread, with `Sync`.
    Write,
    /// The end of the durable commit: the ledger is sealed and the file is synced.
    Sync,
    /// The rows and index entries are prepared for readers beside `Write`, on a thread of its own.
    Prepare,
    /// The rows are put into the graph that readers ask, with `Hold`.
    Publish,
    /// The readers of that graph wait while its rows are replaced, with `Indexes`.
    Hold,
    /// The indexes of that graph, the text index among them, are brought to its version.
    Indexes,
    /// The text index writes and shows its documents.
    Text,
}

const STAGES: usize = 11;

/// The seconds of one commit, by stage.
#[derive(Debug, Default)]
pub struct CommitClock([AtomicU64; STAGES]);

impl CommitClock {
    /// Add `took` to `stage`.
    pub fn add(&self, stage: Stage, took: Duration) {
        let nanos = u64::try_from(took.as_nanos()).unwrap_or(u64::MAX);
        self.0[stage as usize].fetch_add(nanos, Ordering::Relaxed);
    }

    /// The time noted for `stage` so far.
    pub fn of(&self, stage: Stage) -> Duration {
        Duration::from_nanos(self.0[stage as usize].load(Ordering::Relaxed))
    }
}

thread_local! {
    static OF_THREAD: RefCell<Option<Arc<CommitClock>>> = const { RefCell::new(None) };
}

#[cfg(feature = "server")]
tokio::task_local! {
    static OF_TASK: Arc<CommitClock>;
}

/// The clock of the running task or thread.
pub fn current() -> Option<Arc<CommitClock>> {
    #[cfg(feature = "server")]
    if let Ok(clock) = OF_TASK.try_with(Arc::clone) {
        return Some(clock);
    }
    OF_THREAD.with(|clock| clock.borrow().clone())
}

/// Note `took` for `stage` on the current clock, if there is one.
pub fn note(stage: Stage, took: Duration) {
    if let Some(clock) = current() {
        clock.add(stage, took);
    }
}

/// Run `work` of an async task under `clock`.
#[cfg(feature = "server")]
pub async fn under<F: std::future::Future>(clock: Arc<CommitClock>, work: F) -> F::Output {
    OF_TASK.scope(clock, work).await
}

/// Run `work` on this thread under `clock`. The one before is back afterwards, also when `work`
/// panics.
pub fn on_this_thread<T>(clock: Option<Arc<CommitClock>>, work: impl FnOnce() -> T) -> T {
    struct Back(Option<Arc<CommitClock>>);
    impl Drop for Back {
        fn drop(&mut self) {
            let before = self.0.take();
            OF_THREAD.with(|clock| *clock.borrow_mut() = before);
        }
    }
    let _back = Back(OF_THREAD.with(|held| held.replace(clock)));
    work()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-TYPED-PACKS-R106.35
    #[test]
    fn a_stage_is_noted_on_the_clock_it_runs_under() {
        note(Stage::Write, Duration::from_secs(9));
        let (outer, inner) = (Arc::<CommitClock>::default(), Arc::<CommitClock>::default());
        on_this_thread(Some(Arc::clone(&outer)), || {
            note(Stage::Write, Duration::from_secs(1));
            let failed = std::panic::catch_unwind(|| {
                on_this_thread(Some(Arc::clone(&inner)), || {
                    note(Stage::Sync, Duration::from_secs(2));
                    panic!("a stage that ends early");
                })
            });
            assert!(failed.is_err());
            note(Stage::Write, Duration::from_secs(3));
        });
        assert!(current().is_none());
        assert_eq!(outer.of(Stage::Write), Duration::from_secs(4));
        assert_eq!(outer.of(Stage::Sync), Duration::ZERO);
        assert_eq!(inner.of(Stage::Sync), Duration::from_secs(2));
    }
}
