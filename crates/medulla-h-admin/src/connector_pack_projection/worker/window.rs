//! One sweep as a rolling window over an ordered stream (MEDULLA-TYPED-PACKS-R096.4).
//!
//! A sweep decides its rows side by side and settles them in the order of the stream. A row
//! that finishes frees its place at once, and the next row of the stream takes it, so one slow
//! pack holds back neither the packs beside it nor those that arrive while it runs.
//!
//! Three limits are fixed: how many rows are decided side by side, how many claimed rows wait
//! for their turn to be settled, and for how long a sweep goes on claiming. The last one keeps
//! every lease of the sweep younger than its expiry whenever the sweep claims, so it never
//! hands out a row again that it still holds.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::time::{Duration, Instant};

use tokio::task::{Id, JoinError, JoinSet};

/// The fixed limits of one sweep.
#[derive(Clone, Copy, Debug)]
pub(super) struct Limits {
    /// Rows decided at the same time.
    pub(super) side_by_side: usize,
    /// Rows claimed and not yet settled, those being decided included.
    pub(super) held: usize,
    /// How long after its start the sweep still claims.
    pub(super) claim_for: Duration,
}

/// One claimed row. Rows of the same `key` are decided one after another; a row without one
/// depends on no other.
pub(super) struct Row<L, R> {
    pub(super) lease: L,
    pub(super) key: Option<String>,
    pub(super) record: R,
}

/// The stream a sweep works on.
pub(super) trait Stream {
    type Lease;
    type Record;
    type Outcome;

    /// Lease up to `rows` further rows, in the order of the stream.
    async fn claim(&mut self, rows: usize) -> Result<Vec<Row<Self::Lease, Self::Record>>, String>;

    /// Until further rows may have arrived.
    async fn arrival(&mut self);

    /// Settle rows, in the order of the stream. A row whose task failed has no outcome.
    async fn settle(&mut self, rows: Vec<(Self::Lease, Option<Self::Outcome>)>);
}

enum Progress<R, O> {
    Waiting(R),
    Running,
    Decided(Option<O>),
}

struct Held<L, R, O> {
    lease: L,
    key: Option<String>,
    progress: Progress<R, O>,
}

/// The claimed rows that are not settled yet, in the order of the stream.
struct Window<L, R, O> {
    limits: Limits,
    /// The position in this sweep of the first held row.
    first: usize,
    held: VecDeque<Held<L, R, O>>,
}

impl<L, R, O> Window<L, R, O> {
    fn new(limits: Limits) -> Self {
        Self {
            limits,
            first: 0,
            held: VecDeque::new(),
        }
    }

    /// How many further rows may be claimed now.
    fn room(&self) -> usize {
        let undecided = |row: &&Held<L, R, O>| !matches!(row.progress, Progress::Decided(_));
        let busy = self.held.iter().filter(undecided).count();
        let free = self.limits.side_by_side.saturating_sub(busy);
        free.min(self.limits.held.saturating_sub(self.held.len()))
    }

    fn push(&mut self, row: Row<L, R>) {
        self.held.push_back(Held {
            lease: row.lease,
            key: row.key,
            progress: Progress::Waiting(row.record),
        });
    }

    /// The first row that can start: a place is free and no earlier row of its key is
    /// undecided. Answers its position in the sweep.
    fn start(&mut self) -> Option<(usize, R)> {
        let running = |row: &&Held<L, R, O>| matches!(row.progress, Progress::Running);
        if self.held.iter().filter(running).count() >= self.limits.side_by_side {
            return None;
        }
        let at = (0..self.held.len()).find(|&at| self.can_start(at))?;
        let started = std::mem::replace(&mut self.held[at].progress, Progress::Running);
        match started {
            Progress::Waiting(record) => Some((self.first + at, record)),
            _ => None,
        }
    }

    fn can_start(&self, at: usize) -> bool {
        let row = &self.held[at];
        let blocked = |earlier: &Held<L, R, O>| {
            row.key.is_some()
                && earlier.key == row.key
                && !matches!(earlier.progress, Progress::Decided(_))
        };
        matches!(row.progress, Progress::Waiting(_)) && !self.held.range(..at).any(blocked)
    }

    fn decided(&mut self, position: usize, outcome: Option<O>) {
        if let Some(row) = self.held.get_mut(position - self.first) {
            row.progress = Progress::Decided(outcome);
        }
    }

    /// Take the decided rows at the head of the stream, up to the first undecided one.
    fn take_decided(&mut self) -> Vec<(L, Option<O>)> {
        let decided = |row: &Held<L, R, O>| matches!(row.progress, Progress::Decided(_));
        let count = self.held.iter().take_while(|row| decided(row)).count();
        self.first += count;
        self.held
            .drain(..count)
            .map(|row| match row.progress {
                Progress::Decided(outcome) => (row.lease, outcome),
                _ => (row.lease, None),
            })
            .collect()
    }
}

/// Run one sweep over `stream`, deciding each row with `decide`. Returns how many rows it
/// claimed. A claim that fails ends the claiming; what was claimed before is still decided and
/// settled, and then the failure is returned.
pub(super) async fn sweep<S, D, F>(
    stream: &mut S,
    limits: Limits,
    decide: D,
) -> Result<usize, String>
where
    S: Stream,
    S::Outcome: Send + 'static,
    D: Fn(S::Record) -> F,
    F: Future<Output = S::Outcome> + Send + 'static,
{
    let started = Instant::now();
    let mut window = Window::new(limits);
    let mut tasks = JoinSet::new();
    let mut running: HashMap<Id, usize> = HashMap::new();
    let mut claimed = 0;
    let mut failure = None;
    loop {
        let decided = window.take_decided();
        if !decided.is_empty() {
            stream.settle(decided).await;
        }
        let claiming = failure.is_none() && started.elapsed() < limits.claim_for;
        if claiming && window.room() > 0 {
            match stream.claim(window.room()).await {
                Ok(rows) => {
                    claimed += rows.len();
                    rows.into_iter().for_each(|row| window.push(row));
                }
                Err(error) => failure = Some(error),
            }
        }
        while let Some((position, record)) = window.start() {
            let task = tasks.spawn(medulla_server_api::request_scope::task(decide(record)));
            running.insert(task.id(), position);
        }
        if tasks.is_empty() {
            return failure.map_or(Ok(claimed), Err);
        }
        let wakes = failure.is_none() && claiming && window.room() > 0;
        tokio::select! {
            Some(joined) = tasks.join_next_with_id() => {
                let (id, outcome) = outcome_of(joined);
                if let Some(position) = running.remove(&id) {
                    window.decided(position, outcome);
                }
            }
            () = stream.arrival(), if wakes => {}
        }
    }
}

/// A task that panicked has no outcome; its row is settled as a failed one.
fn outcome_of<O>(joined: Result<(Id, O), JoinError>) -> (Id, Option<O>) {
    match joined {
        Ok((id, outcome)) => (id, Some(outcome)),
        Err(error) => {
            tracing::warn!(
                code = "CONNECTOR_PACK_PROJECTION_TASK_FAILED",
                %error,
                "connector pack projection task failed"
            );
            (error.id(), None)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;

    const LIMITS: Limits = Limits {
        side_by_side: 2,
        held: 5,
        claim_for: Duration::from_secs(60),
    };

    type Log = Arc<Mutex<Vec<String>>>;

    /// Blocks its thread for longer than [`SHORT`].
    const BLOCKING: u64 = u64::MAX;
    const SHORT: Duration = Duration::from_millis(200);

    /// A stream of `(connector, turns)` rows: a row is decided after that many turns of the
    /// single-threaded scheduler; `0` panics.
    struct Script {
        rows: VecDeque<(&'static str, u64)>,
        next: usize,
        settled: Vec<(usize, Option<bool>)>,
        most_held: usize,
        claims_fail_after: usize,
        log: Log,
    }

    impl Script {
        fn new(rows: &[(&'static str, u64)]) -> Self {
            Self {
                rows: rows.iter().copied().collect(),
                next: 0,
                settled: Vec::new(),
                most_held: 0,
                claims_fail_after: usize::MAX,
                log: Log::default(),
            }
        }

        async fn run(&mut self, limits: Limits) -> (Result<usize, String>, usize) {
            let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
            let log = Arc::clone(&self.log);
            let peak = Arc::clone(&most);
            let result = sweep(
                self,
                limits,
                move |(connector, turns): (&'static str, u64)| {
                    let (now, most, log) = (Arc::clone(&now), Arc::clone(&peak), Arc::clone(&log));
                    async move {
                        most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                        log.lock().unwrap().push(format!("start {connector}"));
                        if turns == BLOCKING {
                            std::thread::sleep(SHORT + SHORT / 4);
                        } else {
                            for _ in 0..turns {
                                tokio::task::yield_now().await;
                            }
                        }
                        log.lock().unwrap().push(format!("end {connector}"));
                        now.fetch_sub(1, Ordering::SeqCst);
                        assert!(turns > 0, "a planted panic");
                        true
                    }
                },
            )
            .await;
            (result, most.load(Ordering::SeqCst))
        }

        fn at(&self, entry: &str) -> usize {
            let log = self.log.lock().unwrap();
            log.iter().position(|line| line == entry).unwrap()
        }
    }

    impl Stream for Script {
        type Lease = usize;
        type Record = (&'static str, u64);
        type Outcome = bool;

        async fn claim(
            &mut self,
            rows: usize,
        ) -> Result<Vec<Row<usize, (&'static str, u64)>>, String> {
            if self.next >= self.claims_fail_after {
                return Err("the store is closed".to_string());
            }
            let mut out = Vec::new();
            while let Some(record) = (out.len() < rows).then(|| self.rows.pop_front()).flatten() {
                out.push(Row {
                    lease: self.next,
                    key: Some(record.0.to_string()),
                    record,
                });
                self.next += 1;
            }
            self.most_held = self.most_held.max(self.next - self.settled.len());
            Ok(out)
        }

        async fn arrival(&mut self) {
            std::future::pending().await
        }

        async fn settle(&mut self, rows: Vec<(usize, Option<bool>)>) {
            self.settled.extend(rows);
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R096.4
    #[tokio::test]
    async fn a_slow_pack_holds_back_no_later_one_and_the_stream_settles_in_order() {
        let mut script = Script::new(&[("slow", 900), ("a", 10), ("b", 10), ("c", 10)]);
        let (claimed, most) = script.run(LIMITS).await;
        assert_eq!(claimed, Ok(4));
        assert_eq!(most, LIMITS.side_by_side);
        assert!(script.at("end c") < script.at("end slow"));
        let order: Vec<usize> = script.settled.iter().map(|(lease, _)| *lease).collect();
        assert_eq!(order, [0, 1, 2, 3]);
    }

    // spec: MEDULLA-TYPED-PACKS-R096.4
    #[tokio::test]
    async fn claimed_rows_never_exceed_the_two_limits() {
        let mut rows = vec![("slow", 5_000)];
        rows.extend((0..30).map(|_| ("quick", 1)));
        for (at, row) in rows.iter_mut().enumerate().skip(1) {
            row.0 = ["a", "b", "c", "d", "e", "f", "g"][at % 7];
        }
        let mut script = Script::new(&rows);
        let (claimed, most) = script.run(LIMITS).await;
        assert_eq!(claimed, Ok(31));
        assert_eq!((most, script.most_held), (LIMITS.side_by_side, LIMITS.held));
        assert_eq!(script.settled.len(), 31);
    }

    // spec: MEDULLA-TYPED-PACKS-R096.4
    #[tokio::test]
    async fn rows_of_one_connector_run_one_after_another() {
        let mut script = Script::new(&[("same", 50), ("same", 10), ("other", 10)]);
        let (claimed, _) = script.run(LIMITS).await;
        assert_eq!(claimed, Ok(3));
        let log = script.log.lock().unwrap().clone();
        let same: Vec<&String> = log.iter().filter(|line| line.ends_with("same")).collect();
        assert_eq!(same, ["start same", "end same", "start same", "end same"]);
    }

    // spec: MEDULLA-TYPED-PACKS-R096.4
    #[tokio::test]
    async fn a_panicked_task_leaves_its_row_without_an_outcome_and_the_rest_settles() {
        let mut script = Script::new(&[("broken", 0), ("a", 10)]);
        let (claimed, _) = script.run(LIMITS).await;
        assert_eq!(claimed, Ok(2));
        assert_eq!(script.settled, [(0, None), (1, Some(true))]);
    }

    // spec: MEDULLA-TYPED-PACKS-R096.4
    #[tokio::test]
    async fn a_failed_claim_still_settles_what_was_claimed_before() {
        let mut script = Script::new(&[("a", 10), ("b", 10), ("c", 10)]);
        script.claims_fail_after = 2;
        let (claimed, _) = script.run(LIMITS).await;
        assert_eq!(claimed, Err("the store is closed".to_string()));
        let settled: BTreeSet<usize> = script.settled.iter().map(|(lease, _)| *lease).collect();
        assert_eq!(settled, BTreeSet::from([0, 1]));
    }

    // spec: MEDULLA-TYPED-PACKS-R096.4
    #[tokio::test]
    async fn a_sweep_past_its_claiming_time_claims_nothing_more() {
        let mut script = Script::new(&[("a", BLOCKING), ("b", 1), ("c", 1), ("d", 1)]);
        let limits = Limits {
            claim_for: SHORT,
            ..LIMITS
        };
        let (claimed, _) = script.run(limits).await;
        assert_eq!(claimed, Ok(2));
        assert_eq!(script.rows.len(), 2);
    }
}
