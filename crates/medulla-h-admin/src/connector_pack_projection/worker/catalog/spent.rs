//! Where the seconds of the shared commits go (MEDULLA-TYPED-PACKS-R106.35).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use medulla_kernel::commit_clock::{CommitClock, Stage};

/// The stages in the order they are reported.
const STAGES: [Stage; 11] = [
    Stage::Evaluate,
    Stage::Ready,
    Stage::Lane,
    Stage::Queue,
    Stage::Write,
    Stage::Sync,
    Stage::Prepare,
    Stage::Publish,
    Stage::Hold,
    Stage::Indexes,
    Stage::Text,
];

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// The sums over the commits since the last report.
pub(super) struct Spent {
    stages: [AtomicU64; STAGES.len()],
    commits: AtomicU64,
    connectors: AtomicU64,
    envelopes: AtomicU64,
    whole: AtomicU64,
    /// The time the changes waited for a turn, each for itself.
    turn: AtomicU64,
}

pub(super) static SPENT: Spent = Spent {
    stages: [const { AtomicU64::new(0) }; STAGES.len()],
    commits: AtomicU64::new(0),
    connectors: AtomicU64::new(0),
    envelopes: AtomicU64::new(0),
    whole: AtomicU64::new(0),
    turn: AtomicU64::new(0),
};

/// What one commit carried.
pub(super) struct Carried {
    pub connectors: usize,
    pub envelopes: usize,
    pub triples: usize,
    pub refused: bool,
}

impl Spent {
    /// A change waited for its turn since `began`.
    pub(super) fn waited(&self, began: Instant) {
        self.turn
            .fetch_add(millis(began.elapsed()), Ordering::Relaxed);
    }

    /// Take a commit that began at `began` into the sums, with one line for itself. What no stage
    /// names is the judgement under the lane, reported as `judge_ms`.
    pub(super) fn commit(&self, clock: &CommitClock, began: Instant, carried: &Carried) {
        let whole = millis(began.elapsed());
        let [evaluate, ready, lane, queue, write, sync, prepare, publish, hold, indexes, text] =
            STAGES.map(|stage| millis(clock.of(stage)));
        for (sum, took) in self.stages.iter().zip([
            evaluate, ready, lane, queue, write, sync, prepare, publish, hold, indexes, text,
        ]) {
            sum.fetch_add(took, Ordering::Relaxed);
        }
        let count = |number: usize| u64::try_from(number).unwrap_or(u64::MAX);
        self.commits.fetch_add(1, Ordering::Relaxed);
        self.connectors
            .fetch_add(count(carried.connectors), Ordering::Relaxed);
        self.envelopes
            .fetch_add(count(carried.envelopes), Ordering::Relaxed);
        self.whole.fetch_add(whole, Ordering::Relaxed);
        let named = evaluate + ready + lane + queue + write + publish;
        tracing::info!(
            connectors = carried.connectors,
            envelopes = carried.envelopes,
            triples = carried.triples,
            refused = carried.refused,
            whole_ms = whole,
            evaluate_ms = evaluate,
            ready_ms = ready,
            lane_ms = lane,
            judge_ms = whole.saturating_sub(named),
            queue_ms = queue,
            write_ms = write,
            sync_ms = sync,
            prepare_ms = prepare,
            publish_ms = publish,
            hold_ms = hold,
            indexes_ms = indexes,
            text_ms = text,
            "connector catalogs: one shared commit"
        );
    }

    /// Report the sums since the last report, when there was a commit.
    pub(super) fn report(&self) {
        let take = |sum: &AtomicU64| sum.swap(0, Ordering::Relaxed);
        let commits = take(&self.commits);
        if commits == 0 {
            return;
        }
        let [evaluate, ready, lane, queue, write, sync, prepare, publish, hold, indexes, text] =
            self.stages.each_ref().map(take);
        let whole = take(&self.whole);
        let named = evaluate + ready + lane + queue + write + publish;
        tracing::info!(
            commits,
            connectors = take(&self.connectors),
            envelopes = take(&self.envelopes),
            turn_ms = take(&self.turn),
            whole_ms = whole,
            evaluate_ms = evaluate,
            ready_ms = ready,
            lane_ms = lane,
            judge_ms = whole.saturating_sub(named),
            queue_ms = queue,
            write_ms = write,
            sync_ms = sync,
            prepare_ms = prepare,
            publish_ms = publish,
            hold_ms = hold,
            indexes_ms = indexes,
            text_ms = text,
            "connector catalogs: the shared commits since the last report"
        );
    }
}
