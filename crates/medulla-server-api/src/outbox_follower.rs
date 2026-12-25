//! Where a worker stands on the outbox streams it follows (MEDULLA-DURABLE-KERNEL-R004.8).
//!
//! A quiet stream costs no look at the store: the worker asks it again when a write to its scope
//! was committed, when a lease that holds a row ends, and once in [`Waits::quiet_ms`] in any case.
//! After a stop the worker leaves the stream alone, twice as long after each further stop. The
//! whole standing lives in memory, so a new process asks every stream at once.

use std::collections::HashMap;

use medulla_types_contract::outbox_follower_machine::{OutboxFollowerEvent, OutboxFollowerState};

/// The waits of one worker.
#[derive(Clone, Copy, Debug)]
pub struct Waits {
    /// The first wait after a stop.
    pub first_ms: u64,
    /// The longest wait after a stop.
    pub longest_ms: u64,
    /// The longest time a quiet stream is not asked. A write or a lease that nobody announced is
    /// found after it.
    pub quiet_ms: u64,
}

impl Default for Waits {
    /// Sixteen attempts at one row, as many as the outbox grants, take about a quarter of an hour.
    fn default() -> Self {
        Self {
            first_ms: 500,
            longest_ms: 120_000,
            quiet_ms: 30_000,
        }
    }
}

/// Where the worker stands on one stream.
#[derive(Clone, Copy, Debug)]
pub struct Follower {
    waits: Waits,
    state: OutboxFollowerState,
    until_ms: u64,
    length_ms: u64,
    writes: Option<u64>,
}

impl Follower {
    pub fn new(waits: Waits) -> Self {
        Self {
            waits,
            state: OutboxFollowerState::Asking,
            until_ms: 0,
            length_ms: 0,
            writes: None,
        }
    }

    /// Whether the worker asks the stream now. `writes` counts the committed writes to its scope,
    /// read before the store is; `None` when nobody counts them.
    pub fn asks(&mut self, writes: Option<u64>, now_ms: u64) -> bool {
        if self.state == OutboxFollowerState::Quiet && writes != self.writes {
            self.fire(OutboxFollowerEvent::Write, false);
        }
        if matches!(
            self.state,
            OutboxFollowerState::Quiet | OutboxFollowerState::Paused
        ) {
            self.fire(OutboxFollowerEvent::Elapse, now_ms >= self.until_ms);
        }
        matches!(
            self.state,
            OutboxFollowerState::Asking | OutboxFollowerState::Retrying
        )
    }

    /// How many rows to claim: one while it is open whether the row of the last stop passes now,
    /// `limit` otherwise.
    pub fn page(&self, limit: u32) -> u32 {
        if self.state == OutboxFollowerState::Retrying {
            limit.min(1)
        } else {
            limit
        }
    }

    /// The claim proved that the stream has nothing to do before `idle_until_ms`, unless a write
    /// is committed. `writes` is the count [`Self::asks`] was given. Without a count the worker
    /// goes on asking.
    pub fn find_nothing(&mut self, writes: Option<u64>, idle_until_ms: u64, now_ms: u64) {
        if writes.is_none() {
            return self.reach_end();
        }
        self.fire(OutboxFollowerEvent::FindNothing, false);
        self.length_ms = 0;
        self.writes = writes;
        self.until_ms = idle_until_ms.min(now_ms.saturating_add(self.waits.quiet_ms));
    }

    /// The worker stopped at a row. `progressed` says that rows before it were settled, so this is
    /// the first stop at this row. The wait lasts `at_least_ms` or longer.
    pub fn stop(&mut self, now_ms: u64, progressed: bool, at_least_ms: u64) {
        let again = !progressed && self.length_ms > 0;
        self.length_ms = if again {
            self.length_ms.saturating_mul(2).min(self.waits.longest_ms)
        } else {
            self.waits.first_ms
        };
        self.fire(OutboxFollowerEvent::Stop, false);
        self.until_ms = now_ms.saturating_add(self.length_ms.max(at_least_ms));
    }

    /// Every claimed row is settled.
    pub fn reach_end(&mut self) {
        self.fire(OutboxFollowerEvent::ReachEnd, false);
        self.length_ms = 0;
    }

    /// Move the machine. A refused event leaves the state and is reported: a wait must not stop
    /// the worker.
    fn fire(&mut self, event: OutboxFollowerEvent, deadline_passed: bool) {
        match self.state.apply(event, deadline_passed) {
            Ok(state) => self.state = state,
            Err(refused) => {
                tracing::error!(%refused, "the standing of an outbox follower was not moved");
            }
        }
    }
}

/// The standing of one worker on every stream it follows, by the name of the stream.
#[derive(Debug)]
pub struct Followers {
    waits: Waits,
    streams: HashMap<String, Follower>,
}

impl Followers {
    pub fn new(waits: Waits) -> Self {
        Self {
            waits,
            streams: HashMap::new(),
        }
    }

    /// The standing on `stream`; a stream not seen before is asked.
    pub fn of(&mut self, stream: &str) -> &mut Follower {
        self.streams
            .entry(stream.to_string())
            .or_insert_with(|| Follower::new(self.waits))
    }

    /// Forget the standing on `stream`, so that it is asked at once.
    pub fn forget(&mut self, stream: &str) {
        self.streams.remove(stream);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R004.8
    #[test]
    fn a_quiet_stream_is_asked_after_a_write_a_lease_end_or_the_longest_silence() {
        let mut followers = Followers::new(Waits::default());
        let stream = followers.of("graph");
        assert!(stream.asks(Some(0), 0), "a new stream is asked");
        stream.find_nothing(Some(0), u64::MAX, 0);
        assert!(!stream.asks(Some(0), 29_999));
        assert!(stream.asks(Some(1), 29_999), "a write was committed");
        stream.find_nothing(Some(1), u64::MAX, 30_000);
        assert!(!stream.asks(Some(1), 59_999));
        assert!(stream.asks(Some(1), 60_000), "the longest silence is over");
        stream.find_nothing(Some(1), 61_000, 60_000);
        assert!(!stream.asks(Some(1), 60_999));
        assert!(stream.asks(Some(1), 61_000), "a lease has ended");

        // A write that lands between the count and the claim is asked for at once.
        stream.find_nothing(Some(1), u64::MAX, 61_000);
        assert!(stream.asks(Some(2), 61_000));
        // Nobody counts the writes: the worker goes on asking.
        stream.find_nothing(None, u64::MAX, 61_000);
        assert!(stream.asks(None, 61_000));
        stream.find_nothing(Some(3), u64::MAX, 61_000);
        assert!(!followers.of("graph").asks(Some(3), 61_000));
        followers.forget("graph");
        assert!(followers.of("graph").asks(Some(3), 61_000));
    }

    // spec: MEDULLA-DURABLE-KERNEL-R004.7
    #[test]
    fn a_row_that_keeps_failing_waits_longer_up_to_a_bound() {
        let mut follower = Follower::new(Waits::default());
        assert!(follower.asks(Some(0), 0));
        assert_eq!(follower.page(64), 64);
        let (mut now, mut waits) = (0, Vec::new());
        for _ in 0..10 {
            follower.stop(now, false, 0);
            let from = now;
            // A write does not shorten the wait.
            while !follower.asks(Some(now), now) {
                now += 500;
            }
            waits.push(now - from);
            assert_eq!(follower.page(64), 1, "the failed row is tried alone");
        }
        let expected = [
            500, 1_000, 2_000, 4_000, 8_000, 16_000, 32_000, 64_000, 120_000, 120_000,
        ];
        assert_eq!(waits, expected);

        follower.stop(now, true, 0);
        assert!(!follower.asks(None, now + 499));
        assert!(follower.asks(None, now + 500), "another row starts over");
        follower.reach_end();
        assert_eq!(follower.page(64), 64);
        follower.stop(now, false, 60_001);
        assert!(!follower.asks(None, now + 60_000), "held leases end first");
        assert!(follower.asks(None, now + 60_001));
    }
}
