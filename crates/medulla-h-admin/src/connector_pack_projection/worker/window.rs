//! One sweep as a rolling window over an ordered stream (MEDULLA-TYPED-PACKS-R096.4).
//!
//! A sweep decides its rows side by side and settles them in the order of the stream. A row
//! that finishes frees its place at once, and the next row of the stream takes it, so one slow
//! pack holds back neither the packs beside it nor those that arrive while it runs. A row that
//! waits for an earlier one of its own key takes no place, so many rows of one connector leave
//! the places to the others.
//!
//! A row that waits for something it cannot speed up, such as the commit it shares with others,
//! says so at its [`Seat`]. It rests, and the next row takes its place (MEDULLA-TYPED-PACKS-R106.32).
//!
//! Two limits are fixed: how many rows are worked on side by side, and how many claimed rows wait
//! for their turn to be settled, those at rest included.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex};

use medulla_kernel::lock_recovery::LockRecovery as _;
use tokio::sync::Notify;
use tokio::task::{Id, JoinError, JoinSet};

/// The fixed limits of one sweep.
#[derive(Clone, Copy, Debug)]
pub(super) struct Limits {
    /// Rows worked on at the same time.
    pub(super) side_by_side: usize,
    /// Rows claimed and not yet settled, those being decided included.
    pub(super) held: usize,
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

    /// How many rows are worked on and how many rest, each time that changes.
    fn occupied(&mut self, working: usize, resting: usize);
}

/// The place of a row that is being decided. Dropping it says nothing: a row ends with its task.
pub(crate) struct Seat {
    position: usize,
    board: Arc<Board>,
}

/// What the rows said since the sweep last looked. It holds one entry for a row, the last thing
/// that it said.
#[derive(Default)]
struct Board {
    said: Mutex<HashMap<usize, bool>>,
    news: Notify,
}

impl Board {
    fn say(&self, position: usize, rests: bool) {
        let mut said = self.said.lock_recovering("what the rows of a sweep said");
        said.insert(position, rests);
        drop(said);
        self.news.notify_one();
    }

    fn take(&self) -> HashMap<usize, bool> {
        std::mem::take(&mut *self.said.lock_recovering("what the rows of a sweep said"))
    }
}

impl Seat {
    /// The row waits for others from now on, and its place is free.
    pub(super) fn rest(&self) {
        self.board.say(self.position, true);
    }

    /// The row is worked on again. It does not wait for a place: it holds what it has read, and
    /// the others that start wait until enough places are free again.
    pub(super) fn resume(&self) {
        self.board.say(self.position, false);
    }

    /// A place outside of any sweep.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn alone() -> Self {
        Self {
            position: 0,
            board: Arc::default(),
        }
    }
}

enum Progress<R, O> {
    Waiting(R),
    Running,
    Resting,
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
        let mut keys = HashSet::new();
        let mut busy = 0;
        for row in &self.held {
            if matches!(row.progress, Progress::Decided(_)) {
                continue;
            }
            // A row behind another one of its key takes no place, and neither does one at rest.
            let first = match &row.key {
                Some(key) => keys.insert(key.as_str()),
                None => true,
            };
            busy += usize::from(first && !matches!(row.progress, Progress::Resting));
        }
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
        if self.occupied().0 >= self.limits.side_by_side {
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

    /// How many rows are worked on and how many rest.
    fn occupied(&self) -> (usize, usize) {
        let mut count = (0, 0);
        for row in &self.held {
            match row.progress {
                Progress::Running => count.0 += 1,
                Progress::Resting => count.1 += 1,
                Progress::Waiting(_) | Progress::Decided(_) => {}
            }
        }
        count
    }

    /// What a row said at its seat. One that is decided already has no place to give.
    fn told(&mut self, position: usize, rests: bool) {
        let row = position.checked_sub(self.first);
        let Some(row) = row.and_then(|at| self.held.get_mut(at)) else {
            return;
        };
        match (&row.progress, rests) {
            (Progress::Running, true) => row.progress = Progress::Resting,
            (Progress::Resting, false) => row.progress = Progress::Running,
            _ => {}
        }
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
    D: Fn(S::Record, Seat) -> F,
    F: Future<Output = S::Outcome> + Send + 'static,
{
    let mut window = Window::new(limits);
    let mut tasks = JoinSet::new();
    let mut running: HashMap<Id, usize> = HashMap::new();
    let mut claimed = 0;
    let mut failure = None;
    let mut occupied = (0, 0);
    let board = Arc::new(Board::default());
    loop {
        for (position, rests) in board.take() {
            window.told(position, rests);
        }
        let decided = window.take_decided();
        if !decided.is_empty() {
            stream.settle(decided).await;
        }
        // Rows behind another one of their connector take no place, so a full claim can leave room.
        let mut more = true;
        while more && failure.is_none() && window.room() > 0 {
            let room = window.room();
            match stream.claim(room).await {
                Ok(rows) => {
                    more = rows.len() == room;
                    claimed += rows.len();
                    rows.into_iter().for_each(|row| window.push(row));
                }
                Err(error) => failure = Some(error),
            }
        }
        while let Some((position, record)) = window.start() {
            let seat = Seat {
                position,
                board: Arc::clone(&board),
            };
            let work = medulla_server_api::request_scope::task(decide(record, seat));
            running.insert(tasks.spawn(work).id(), position);
        }
        let now = window.occupied();
        if now != occupied {
            occupied = now;
            stream.occupied(now.0, now.1);
        }
        if tasks.is_empty() {
            return failure.map_or(Ok(claimed), Err);
        }
        let wakes = failure.is_none() && window.room() > 0;
        tokio::select! {
            Some(joined) = tasks.join_next_with_id() => {
                let (id, outcome) = outcome_of(joined);
                if let Some(position) = running.remove(&id) {
                    window.decided(position, outcome);
                }
            }
            () = board.news.notified() => {}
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

    use super::*;

    const LIMITS: Limits = Limits {
        side_by_side: 2,
        held: 5,
    };

    type Log = Arc<Mutex<Vec<String>>>;

    /// A stream of `(connector, turns)` rows: a row is decided after that many turns of the
    /// single-threaded scheduler; `0` panics.
    struct Script {
        rows: VecDeque<(&'static str, u64)>,
        next: usize,
        settled: Vec<(usize, Option<bool>)>,
        most_held: usize,
        most_working: usize,
        most_resting: usize,
        /// Connectors whose rows rest for all their turns.
        rests: &'static [&'static str],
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
                most_working: 0,
                most_resting: 0,
                rests: &[],
                claims_fail_after: usize::MAX,
                log: Log::default(),
            }
        }

        async fn run(&mut self, limits: Limits) -> (Result<usize, String>, usize) {
            let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
            let log = Arc::clone(&self.log);
            let peak = Arc::clone(&most);
            let rests = self.rests;
            let result = sweep(
                self,
                limits,
                move |(connector, turns): (&'static str, u64), seat| {
                    let (now, most, log) = (Arc::clone(&now), Arc::clone(&peak), Arc::clone(&log));
                    async move {
                        most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                        log.lock().unwrap().push(format!("start {connector}"));
                        if rests.contains(&connector) {
                            seat.rest();
                        }
                        for _ in 0..turns {
                            tokio::task::yield_now().await;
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

        fn occupied(&mut self, working: usize, resting: usize) {
            self.most_working = self.most_working.max(working);
            self.most_resting = self.most_resting.max(resting);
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
    async fn the_waiting_rows_of_one_connector_leave_the_places_to_the_others() {
        let rows = [("slow", 900), ("slow", 1), ("slow", 1), ("a", 1)];
        let mut script = Script::new(&rows);
        let (claimed, most) = script.run(LIMITS).await;
        assert_eq!((claimed, most), (Ok(4), LIMITS.side_by_side));
        assert!(script.at("end a") < script.at("end slow"));
    }

    /// Rows that wait for a shared commit give their places to the rows behind them, which start
    /// and end before the waiting ones do.
    // spec: MEDULLA-TYPED-PACKS-R106.32
    #[tokio::test]
    async fn a_row_at_rest_gives_its_place_to_the_next_one() {
        let rows = [("a", 900), ("b", 900), ("c", 900), ("d", 10)];
        let mut script = Script::new(&rows);
        script.rests = &["a", "b", "c"];
        let (claimed, _) = script.run(LIMITS).await;
        assert_eq!(claimed, Ok(4));
        assert!(script.at("end d") < script.at("end a"));
        assert_eq!(script.most_resting, 3);
        assert!(script.most_working <= LIMITS.side_by_side);
        let order: Vec<usize> = script.settled.iter().map(|(lease, _)| *lease).collect();
        assert_eq!(order, [0, 1, 2, 3]);
    }

    /// Rest does not lift the bound of the claimed rows, and a row behind a resting one of its own
    /// connector still waits for it.
    // spec: MEDULLA-TYPED-PACKS-R106.32
    #[tokio::test]
    async fn rows_at_rest_count_as_claimed_and_keep_their_connector() {
        let mut rows = vec![("same", 50), ("same", 1)];
        rows.extend([
            ("a", 40),
            ("b", 40),
            ("c", 40),
            ("d", 40),
            ("e", 1),
            ("f", 1),
        ]);
        let mut script = Script::new(&rows);
        script.rests = &["same", "a", "b", "c", "d"];
        let (claimed, _) = script.run(LIMITS).await;
        assert_eq!(claimed, Ok(8));
        assert_eq!(script.most_held, LIMITS.held);
        let log = script.log.lock().unwrap().clone();
        let same: Vec<&String> = log.iter().filter(|line| line.ends_with("same")).collect();
        assert_eq!(same, ["start same", "end same", "start same", "end same"]);
    }

    /// What a row says after it was settled changes nothing, and one that is worked on again has
    /// its place back.
    // spec: MEDULLA-TYPED-PACKS-R106.32
    #[test]
    fn a_late_word_of_a_row_changes_nothing() {
        let mut window: Window<usize, (), bool> = Window::new(LIMITS);
        for lease in 0..2 {
            window.push(Row {
                lease,
                key: None,
                record: (),
            });
            window.start();
        }
        assert_eq!((window.occupied(), window.room()), ((2, 0), 0));
        window.told(0, true);
        assert_eq!((window.occupied(), window.room()), ((1, 1), 1));
        window.told(0, false);
        assert_eq!((window.occupied(), window.room()), ((2, 0), 0));
        window.decided(0, Some(true));
        window.told(0, true);
        assert_eq!(window.take_decided().len(), 1);
        window.told(0, true);
        assert_eq!(window.occupied(), (1, 0));
    }
}
