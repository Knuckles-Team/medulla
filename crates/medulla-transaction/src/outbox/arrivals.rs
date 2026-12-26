//! Which scopes have new rows of a topic (MEDULLA-DURABLE-KERNEL-R086.19).
//!
//! A worker that follows the outboxes of many scopes asks here which of them it has to look at. It
//! needs no pass over scopes in which nothing happened. The durable rows stay the authority: this
//! is only the hint where to look, and it holds for this process.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use medulla_mutation_types::mutation_scope::MutationScopeIdentity;
use medulla_protocol_types::mutation_batch::MutationBatch;

/// The scopes with rows of one topic that the follower has not taken yet.
pub struct Arrivals {
    topic: &'static str,
    wake: Box<dyn Fn() + Send + Sync>,
    due: Mutex<BTreeSet<String>>,
    /// Rows written, counted inside the write.
    written: AtomicU64,
    /// Rows announced, counted after the commit.
    announced: AtomicU64,
    unannounced: Mutex<Unannounced>,
}

/// Rows that were written and never announced: of a write that was given up, or of a commit whose
/// announcement was lost.
#[derive(Default)]
struct Unannounced {
    last: u64,
    settled: u64,
}

fn followers() -> MutexGuard<'static, Vec<Weak<Arrivals>>> {
    static FOLLOWERS: Mutex<Vec<Weak<Arrivals>>> = Mutex::new(Vec::new());
    FOLLOWERS.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Arrivals {
    /// Follow `topic` from now on. `wake` is called after each commit with rows of it; it runs on
    /// the thread that committed and must not wait.
    pub fn follow(topic: &'static str, wake: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        let follower = Arc::new(Self {
            topic,
            wake: Box::new(wake),
            due: Mutex::default(),
            written: AtomicU64::new(0),
            announced: AtomicU64::new(0),
            unannounced: Mutex::default(),
        });
        let mut followers = followers();
        followers.retain(|held| held.strong_count() > 0);
        followers.push(Arc::downgrade(&follower));
        follower
    }

    /// Take the scopes that are due. A row that is committed from here on makes its scope due
    /// again, so a follower takes first and reads the rows afterwards.
    pub fn take(&self) -> BTreeSet<String> {
        std::mem::take(&mut *self.due.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Whether rows were written that no announcement has named, found once per such row at the
    /// second call: at the first one their commit may still run. The follower then looks at every
    /// scope. The cost does not depend on the number of scopes.
    pub fn lost_some(&self) -> bool {
        let announced = self.announced.load(Ordering::Acquire);
        let open = self
            .written
            .load(Ordering::Acquire)
            .saturating_sub(announced);
        let mut known = self
            .unannounced
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let stands = open == known.last;
        known.last = open;
        if open < known.settled {
            known.settled = open;
        }
        let lost = stands && open > known.settled;
        if lost {
            known.settled = open;
        }
        lost
    }

    fn rows_in(&self, batch: &MutationBatch) -> u64 {
        let rows = batch.outbox.iter().filter(|row| row.topic == self.topic);
        rows.count() as u64
    }
}

/// Count the rows that a write adds, before its commit.
pub(crate) fn written(topic: &str) {
    for follower in followers().iter().filter_map(Weak::upgrade) {
        if follower.topic == topic {
            follower.written.fetch_add(1, Ordering::AcqRel);
        }
    }
}

/// Announce the rows of `batches` after their commit.
pub(crate) fn committed(batches: &[&MutationBatch]) {
    #[cfg(any(test, feature = "test-support"))]
    if LOSE_ONE.swap(false, Ordering::AcqRel) {
        return;
    }
    if batches.iter().all(|batch| batch.outbox.is_empty()) {
        return;
    }
    // The wake runs without the lock: it is the code of the follower.
    let following: Vec<Arc<Arrivals>> = followers().iter().filter_map(Weak::upgrade).collect();
    for follower in following {
        let mut rows = 0;
        for batch in batches {
            let added = follower.rows_in(batch);
            if added == 0 {
                continue;
            }
            rows += added;
            if let Some(name) = name_of(&batch.identity) {
                let mut due = follower.due.lock().unwrap_or_else(PoisonError::into_inner);
                if !due.contains(name) {
                    due.insert(name.to_string());
                }
            }
        }
        if rows > 0 {
            follower.announced.fetch_add(rows, Ordering::AcqRel);
            (follower.wake)();
        }
    }
}

/// The next announcement of this process is lost.
#[cfg(any(test, feature = "test-support"))]
pub fn lose_one() {
    LOSE_ONE.store(true, Ordering::Release);
}

#[cfg(any(test, feature = "test-support"))]
static LOSE_ONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn name_of(identity: &MutationScopeIdentity) -> Option<&str> {
    identity.scope().graph_name().map(|name| name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R086.19
    #[test]
    fn a_row_without_an_announcement_is_found_once_and_not_before_the_second_look() {
        let arrivals = Arrivals::follow("arrivals.test.lost", || {});
        assert!(!arrivals.lost_some());
        written("arrivals.test.lost");
        assert!(!arrivals.lost_some(), "its commit may still run");
        assert!(arrivals.lost_some());
        assert!(!arrivals.lost_some());

        written("arrivals.test.other");
        assert!(!arrivals.lost_some(), "another topic");
        written("arrivals.test.lost");
        assert!(!arrivals.lost_some());
        arrivals.announced.fetch_add(1, Ordering::AcqRel);
        assert!(!arrivals.lost_some(), "announced after all");
        assert!(!arrivals.lost_some());
    }

    #[test]
    fn a_follower_that_ended_is_not_counted_for() {
        drop(Arrivals::follow("arrivals.test.ended", || {}));
        let _next = Arrivals::follow("arrivals.test.next", || {});
        let ended = followers()
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|held| held.topic == "arrivals.test.ended")
            .count();
        assert_eq!(ended, 0);
    }
}
