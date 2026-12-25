//! How the worker follows one outbox stream, and how it waits after a row that failed.
//!
//! The stream is strictly ordered, so a row that failed holds up every row behind it. The worker
//! gives all their leases back and leaves the stream alone until a deadline: half a second, twice
//! as long after each further stop, at most two minutes. A row that never passes is thus tried for
//! about a quarter of an hour before the outbox gives it up. New commits do not shorten the wait.
//!
//! The wait lives in memory. A process that starts again tries the row at once; the outbox counts
//! the attempts.

use std::sync::{Mutex, MutexGuard, PoisonError};

use medulla_types_contract::reasoning_pause_machine::{ReasoningPauseEvent, ReasoningPauseState};

/// The first wait after a stop.
const FIRST_WAIT_MS: u64 = 500;
/// The longest wait.
const LONGEST_WAIT_MS: u64 = 120_000;

#[derive(Clone, Copy)]
struct Standing {
    subscribed: bool,
    pause: ReasoningPauseState,
    until_ms: u64,
    length_ms: u64,
}

/// Where the worker stands on one stream.
pub struct Follower(Mutex<Standing>);

impl Default for Follower {
    fn default() -> Self {
        Self(Mutex::new(Standing {
            subscribed: false,
            pause: ReasoningPauseState::Following,
            until_ms: 0,
            length_ms: 0,
        }))
    }
}

impl Follower {
    fn standing(&self) -> MutexGuard<'_, Standing> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn is_subscribed(&self) -> bool {
        self.standing().subscribed
    }

    pub(super) fn subscribed(&self) {
        self.standing().subscribed = true;
    }

    /// Whether the worker still leaves the stream alone. A deadline that has passed ends the wait.
    pub(super) fn waits(&self, now_ms: u64) -> bool {
        let mut standing = self.standing();
        if standing.pause == ReasoningPauseState::Paused {
            let passed = now_ms >= standing.until_ms;
            standing.pause = moved(standing.pause, ReasoningPauseEvent::Elapse, passed);
        }
        standing.pause == ReasoningPauseState::Paused
    }

    /// How many rows to claim: one while it is open whether the failed row passes now, `limit`
    /// otherwise.
    pub(super) fn page(&self, limit: u32) -> u32 {
        if self.standing().pause == ReasoningPauseState::Retrying {
            limit.min(1)
        } else {
            limit
        }
    }

    /// The worker stopped at a row. `progressed` says that rows before it were settled, so this is
    /// the first stop at this row. Rows that were not `released` stay leased for `lease_ms`.
    pub(super) fn stop(&self, now_ms: u64, progressed: bool, released: bool, lease_ms: u64) {
        let mut standing = self.standing();
        let again = !progressed && standing.pause != ReasoningPauseState::Following;
        let length_ms = if again {
            standing.length_ms.saturating_mul(2).min(LONGEST_WAIT_MS)
        } else {
            FIRST_WAIT_MS
        };
        let wait_ms = if released {
            length_ms
        } else {
            length_ms.max(lease_ms.saturating_add(1))
        };
        standing.pause = moved(standing.pause, ReasoningPauseEvent::Stop, false);
        standing.until_ms = now_ms.saturating_add(wait_ms);
        standing.length_ms = length_ms;
    }

    /// Every claimed row is settled.
    pub(super) fn reach_end(&self) {
        let mut standing = self.standing();
        standing.pause = moved(standing.pause, ReasoningPauseEvent::ReachEnd, false);
    }
}

/// The state after `event`. A refused one leaves the state and is reported: a wait must not stop
/// the worker.
fn moved(
    from: ReasoningPauseState,
    event: ReasoningPauseEvent,
    deadline_passed: bool,
) -> ReasoningPauseState {
    from.apply(event, deadline_passed)
        .unwrap_or_else(|refused| {
            tracing::error!(%refused, "the pause of an agent library stream was not moved");
            from
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEASE_MS: u64 = 60_000;

    // spec: MEDULLA-DURABLE-KERNEL-R004.7
    #[test]
    fn a_row_that_keeps_failing_waits_longer_up_to_a_bound() {
        let follower = Follower::default();
        assert!(!follower.waits(0));
        assert_eq!(follower.page(64), 64);
        let (mut now, mut waits) = (0, Vec::new());
        for _ in 0..10 {
            follower.stop(now, false, true, LEASE_MS);
            let from = now;
            while follower.waits(now) {
                now += 500;
            }
            waits.push(now - from);
            assert_eq!(follower.page(64), 1, "the failed row is tried alone");
        }
        let expected = [
            500, 1_000, 2_000, 4_000, 8_000, 16_000, 32_000, 64_000, 120_000, 120_000,
        ];
        assert_eq!(waits, expected);

        follower.stop(now, true, true, LEASE_MS);
        assert!(follower.waits(now + 499));
        assert!(!follower.waits(now + 500), "another row starts over");
        follower.reach_end();
        assert_eq!(follower.page(64), 64);
        follower.stop(now, false, false, LEASE_MS);
        assert!(follower.waits(now + LEASE_MS), "held leases end first");
        assert!(!follower.waits(now + LEASE_MS + 1));
    }
}
