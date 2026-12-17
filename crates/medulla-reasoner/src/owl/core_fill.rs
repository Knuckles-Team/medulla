//! The one-time fill of the shipped core, started with the engine (MEDULLA-FEDERATED-QUERY-R010.2).
//!
//! The first reasoning call of a process pays for everything the shipped core costs once: parsing
//! its documents, saturating it, and the tableau's decision cache. Left to the first request that
//! is tens of seconds in a debug build, and a client's RPC budget is spent inside the compute.
//! The engine therefore fills the core in the background at startup. The fill is a typed state,
//! [`CoreFillState`]; a call that arrives while it is filling waits for that one fill, up to
//! [`FILL_WAIT_LIMIT`], instead of starting a second one, and the wait is counted where the
//! engine reports its readiness.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The longest a call waits for a fill in progress. A fill that is slower than this does not
/// hold the call back: it computes its own answer, which is correct, only slower.
pub const FILL_WAIT_LIMIT: Duration = Duration::from_secs(45);

/// Where the one-time fill of the core is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreFillState {
    /// No fill has been requested: the first call pays for the core.
    Idle,
    /// A fill is running since this unix-millisecond instant.
    Filling { since_unix_ms: u64 },
    /// The fill completed in `took_ms`.
    Ready { took_ms: u64 },
    /// The fill ended with this refusal; calls compute their own core.
    Failed { reason: String },
}

/// What the readiness report says of the fill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreFillStatus {
    pub state: CoreFillState,
    /// Calls waiting for the fill right now.
    pub waiting: u64,
    /// Calls that waited for a fill, since the process started.
    pub waited_calls: u64,
    /// Milliseconds those calls waited in total.
    pub waited_ms: u64,
    /// Calls that gave up waiting at [`FILL_WAIT_LIMIT`].
    pub gave_up: u64,
}

/// The fill of one reasoner. It holds facts that only ever become true, and the state is
/// computed from them when it is read: claimed, then an outcome. Nothing assigns a state, so
/// there is no transition to get wrong: idle is "not claimed", filling is "claimed, no outcome
/// yet", ready and failed are the two outcomes.
pub(super) struct CoreFill {
    claimed: AtomicBool,
    since_unix_ms: OnceLock<u64>,
    outcome: OnceLock<Result<u64, String>>,
    /// Guards the sleep of a waiting call, so a wake-up is never lost.
    gate: Mutex<()>,
    done: Condvar,
    waiting: AtomicU64,
    waited_calls: AtomicU64,
    waited_ms: AtomicU64,
    gave_up: AtomicU64,
}

impl Default for CoreFill {
    fn default() -> Self {
        Self {
            claimed: AtomicBool::new(false),
            since_unix_ms: OnceLock::new(),
            outcome: OnceLock::new(),
            gate: Mutex::new(()),
            done: Condvar::new(),
            waiting: AtomicU64::new(0),
            waited_calls: AtomicU64::new(0),
            waited_ms: AtomicU64::new(0),
            gave_up: AtomicU64::new(0),
        }
    }
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

fn millis(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

impl CoreFill {
    fn filling(&self) -> bool {
        self.claimed.load(Ordering::Acquire) && self.outcome.get().is_none()
    }

    pub(super) fn status(&self) -> CoreFillStatus {
        let state = match self.outcome.get() {
            Some(Ok(took_ms)) => CoreFillState::Ready { took_ms: *took_ms },
            Some(Err(reason)) => CoreFillState::Failed {
                reason: reason.clone(),
            },
            None if self.claimed.load(Ordering::Acquire) => CoreFillState::Filling {
                since_unix_ms: self.since_unix_ms.get().copied().unwrap_or(0),
            },
            None => CoreFillState::Idle,
        };
        CoreFillStatus {
            state,
            waiting: self.waiting.load(Ordering::Relaxed),
            waited_calls: self.waited_calls.load(Ordering::Relaxed),
            waited_ms: self.waited_ms.load(Ordering::Relaxed),
            gave_up: self.gave_up.load(Ordering::Relaxed),
        }
    }

    /// Claim the fill: `true` for the one caller that first claims it.
    pub(super) fn begin(&self) -> bool {
        if self
            .claimed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        let _ = self.since_unix_ms.set(unix_ms());
        true
    }

    /// Record how the fill ended and wake every waiting call. The first outcome stands.
    pub(super) fn finish(&self, outcome: Result<u64, String>) {
        let _ = self.outcome.set(outcome);
        // Taking the gate orders this after a waiter's check, so its wake-up cannot be lost.
        drop(self.gate.lock().unwrap_or_else(PoisonError::into_inner));
        self.done.notify_all();
    }

    /// Wait for a fill in progress, at most `limit`; returns at once when none is running.
    pub(super) fn wait_for_fill(&self, limit: Duration) {
        let started = Instant::now();
        let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.filling() {
            return;
        }
        self.waiting.fetch_add(1, Ordering::Relaxed);
        while self.filling() {
            let Some(left) = limit
                .checked_sub(started.elapsed())
                .filter(|d| !d.is_zero())
            else {
                self.gave_up.fetch_add(1, Ordering::Relaxed);
                break;
            };
            gate = self
                .done
                .wait_timeout(gate, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        drop(gate);
        self.waiting.fetch_sub(1, Ordering::Relaxed);
        self.waited_calls.fetch_add(1, Ordering::Relaxed);
        self.waited_ms
            .fetch_add(millis(started.elapsed()), Ordering::Relaxed);
    }
}

/// Records a failed fill if the filling thread unwinds before it finishes.
pub(super) struct FillGuard<'a> {
    fill: &'a CoreFill,
    armed: bool,
}

impl<'a> FillGuard<'a> {
    pub(super) fn new(fill: &'a CoreFill) -> Self {
        Self { fill, armed: true }
    }

    pub(super) fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for FillGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.fill.finish(Err("the fill panicked".to_string()));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn filling() -> Arc<CoreFill> {
        let fill = Arc::new(CoreFill::default());
        assert!(fill.begin(), "the first caller claims the fill");
        fill
    }

    #[test]
    fn only_one_caller_claims_the_fill() {
        let fill = filling();
        assert!(!fill.begin(), "a second claim while filling is refused");
        fill.finish(Ok(7));
        assert!(!fill.begin(), "a claim after the fill is refused");
        assert_eq!(fill.status().state, CoreFillState::Ready { took_ms: 7 });
    }

    #[test]
    fn a_call_with_no_fill_running_does_not_wait() {
        let fill = CoreFill::default();
        let started = Instant::now();
        fill.wait_for_fill(Duration::from_secs(30));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(fill.status().waited_calls, 0);
    }

    #[test]
    fn a_call_waits_for_the_one_fill_and_the_wait_is_counted() {
        let fill = filling();
        let waiter = {
            let fill = Arc::clone(&fill);
            std::thread::spawn(move || fill.wait_for_fill(Duration::from_secs(60)))
        };
        while fill.status().waiting == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(fill.status().state, CoreFillState::Filling { .. }));
        fill.finish(Ok(1));
        waiter
            .join()
            .expect("the waiter returns once the fill ends");
        let status = fill.status();
        assert_eq!(
            (status.waiting, status.waited_calls, status.gave_up),
            (0, 1, 0)
        );
    }

    #[test]
    fn a_call_gives_up_at_the_limit_and_says_so() {
        let fill = filling();
        fill.wait_for_fill(Duration::from_millis(50));
        let status = fill.status();
        assert!(matches!(status.state, CoreFillState::Filling { .. }));
        assert_eq!((status.waited_calls, status.gave_up), (1, 1));
        assert!(status.waited_ms >= 50);
    }

    #[test]
    fn a_failed_fill_is_recorded_and_wakes_the_waiters() {
        let fill = filling();
        {
            let _guard = FillGuard::new(&fill);
        }
        assert!(matches!(fill.status().state, CoreFillState::Failed { .. }));
    }
}
