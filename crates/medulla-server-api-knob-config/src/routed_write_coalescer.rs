//! Per-graph batching worker for the five coalescable `GATEWAY_ROUTED`
//! structural writes (`AddNode`/`RemoveNode`/`AddEdge`/`RemoveEdge`/
//! `CompareAndSetNodeFields`) —
//! CONCEPT:MEDULLA-KG.sharding.per-graph-write-coalescer, L18 rewrite.
//!
//! ## Why this exists (and why it replaces the old design)
//!
//! The original coalescer (`medulla_kernel::write_coalescer`) batched only the RAM
//! (topology) publish of a structural write. That was safe as long as the
//! CALLER held `mutation_batch::lock_graph` across BOTH its own durable commit
//! AND the coalesced RAM publish — which is exactly what
//! `mutation::commit_mutation_inner` did, and which made the coalescer's own
//! queue never hold more than one op at a time (the bug this rewrite fixes:
//! `stats().batches() == stats().ops()` always).
//!
//! The tempting fix — release the caller's lock around just the RAM-publish
//! enqueue+await, and have the coalescer's worker separately re-acquire
//! `lock_graph` around the RAM flush — is UNSAFE. It opens a window, between
//! "the caller's durable commit finished" and "the worker re-acquired the
//! lock to publish it to RAM", in which another `lock_graph` holder (most
//! severely `medulla_h_txn::txn::commit_transaction`, which validates
//! `txn.validate(&core)`, durably commits, AND RAM-publishes atomically under
//! ONE lock hold) can run its entire sequence while `core` is still stale —
//! producing a RAM apply order that diverges from the durable commit order.
//! See `mutation::commit_coalescable_mutation`'s doc for the full account.
//!
//! ## What this module does instead
//!
//! [`RoutedWriteCoalescerRegistry`] queues a [`RoutedCommitJob`] per coalescable
//! op — a boxed `'static` future that runs `mutation::commit_mutation_body`'s
//! FULL prepare→durable-commit→RAM-publish sequence for that ONE op — onto a
//! per-graph [`RoutedGraphWriter`]. Admission assigns a monotonic ticket while
//! linearizing the bounded `try_send`; [`run_worker`] drains up to `max_batch`
//! queued jobs (with the same greedy-drain + short linger shape as
//! `write_coalescer::run_worker`), acquires `mutation_batch::lock_graph` for the
//! WHOLE flushed batch, and runs each job's sequence to completion, in ticket
//! order, one at a time, before releasing the lock once. A full/closed queue
//! rejects the new request with explicit `BUSY`; it never executes that request
//! inline, because an inline overflow path could overtake an already accepted
//! ticket. Durable commits are NOT merged across ops (each job's own
//! `commit_mutation_batch` call keeps its own principal/tenant/idempotency-key/
//! audit/CDC — merging those across different callers would misattribute
//! provenance and is deliberately never done here); the batching win is
//! `lock_graph` ACQUISITIONS (⌈N / max_batch⌉ instead of N), not durable writes.
//!
//! Because jobs run sequentially inside the SAME lock hold, and each job's own
//! `commit_mutation_body` call reads/writes `core` synchronously before the
//! next job starts, a later job's CDC pre-image capture and
//! `prepublish_success` checks always see an earlier job's already-applied RAM
//! state — closing the same-batch CDC-staleness gap alongside the
//! cross-caller OCC race.
//!
//! Each [`RoutedCommitJob`] carries its OWN captured `Arc<GraphCore>`, so —
//! unlike the old `write_coalescer::WriteCoalescerRegistry` — this registry
//! does not need a `remove`-on-delete correctness fix for a stale core: a
//! writer never touches `core` itself, only whatever each already-enqueued job
//! captured. `remove` is still provided for resource hygiene (so a
//! long-deleted graph's queue/worker task doesn't linger forever), not
//! correctness.

use std::future::Future;
use std::sync::Arc;

use std::sync::OnceLock;
use std::time::Instant;
use tokio::sync::{mpsc, oneshot, Mutex, OwnedMutexGuard};
use tracing::Instrument;

use medulla_kernel::commit_clock::{note, Stage};
use medulla_kernel::write_coalescer::{
    receive_batch, record_flush, BatchStats, CoalescerConfig, CoalescerRegistryState,
    CoalescerState,
};
use medulla_protocol_types_result_contract::support_04::Response;

/// Keep a panic-isolating child future from outliving the graph worker if the
/// worker is canceled (for example during shutdown). Dropping a bare Tokio
/// `JoinHandle` detaches its task; detaching a commit sequence could let it
/// mutate RAM after the worker released `lock_graph`.
struct AbortOnDrop<T> {
    handle: Option<tokio::task::JoinHandle<T>>,
}

impl<T> AbortOnDrop<T> {
    pub fn new(handle: tokio::task::JoinHandle<T>) -> Self {
        Self {
            handle: Some(handle),
        }
    }
}

impl<T> Future for AbortOnDrop<T> {
    type Output = Result<T, tokio::task::JoinError>;

    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        let this = self.get_mut();
        let handle = this
            .handle
            .as_mut()
            .expect("abort-on-drop join handle polled after completion");
        let polled = std::pin::Pin::new(handle).poll(cx);
        if polled.is_ready() {
            this.handle.take();
        }
        polled
    }
}

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
    }
}

/// One queued unit of work: a boxed `'static` future that, when polled, runs
/// the WHOLE `mutation::commit_mutation_body` sequence for one coalescable op
/// (detached from the original request's borrowed `MutationCtx` — see
/// `mutation::commit_via_coalescer`), plus the oneshot the original caller is
/// awaiting for its `Response`.
pub struct RoutedCommitJob {
    run: std::pin::Pin<Box<dyn std::future::Future<Output = Response> + Send>>,
    reply: oneshot::Sender<Response>,
    request_id: u64,
}

impl RoutedCommitJob {
    pub fn new(
        run: std::pin::Pin<Box<dyn std::future::Future<Output = Response> + Send>>,
        reply: oneshot::Sender<Response>,
    ) -> Self {
        Self {
            run,
            reply,
            request_id: 0,
        }
    }

    /// Bind the request id used if the worker catches a panic in this job. The
    /// default constructor remains useful for source-level/unit tests that only
    /// care about ordering.
    pub fn with_request_id(mut self, request_id: u64) -> Self {
        self.request_id = request_id;
        self
    }

    /// Conservative queue footprint for aggregate telemetry.  The future's
    /// captured payload is intentionally opaque to this layer; counting the
    /// job envelope still gives a bounded lower-bound signal without walking
    /// arbitrary request data or allocating per-job metadata.
    fn approx_bytes(&self) -> u64 {
        std::mem::size_of::<Self>() as u64
    }
}

/// Per-graph queue + single worker task for coalescable routed-write jobs.
/// Cloneable via `Arc`; held in [`RoutedWriteCoalescerRegistry`].
pub struct RoutedGraphWriter {
    tx: mpsc::Sender<(u64, RoutedCommitJob)>,
    state: CoalescerState,
}

impl RoutedGraphWriter {
    /// Spawn the drain worker for `graph_name` (one Tokio task that owns the
    /// receiver and is the sole taker of `lock_graph(graph_name)` on behalf of
    /// every job it flushes).
    pub fn spawn(graph_name: String, config: CoalescerConfig) -> Arc<Self> {
        let state = CoalescerState::new(config, "routed write coalescer admission mutex poisoned");
        let (tx, rx) = mpsc::channel::<(u64, RoutedCommitJob)>(config.queue_capacity);
        let worker_config = state.config();
        let worker_stats = state.worker_stats();
        tokio::spawn(run_worker(graph_name, rx, worker_config, worker_stats));
        Arc::new(Self { tx, state })
    }

    /// Coalescing counters for this graph (batches vs ops). Mainly for tests /
    /// in-process diagnostics; the Prometheus counters are the operator surface.
    pub fn stats(&self) -> &Arc<BatchStats> {
        self.state.stats()
    }

    /// Try to enqueue `job` onto this graph's worker, WITHOUT blocking.
    ///
    /// * `Ok(())` — accepted; the worker will run its sequence (as part of a
    ///   batch) and reply on its own oneshot.
    /// * `Err(job)` — the bounded queue is full (backpressure) OR the worker is
    ///   gone. The caller must drop the job and return explicit `BUSY`; it must
    ///   not execute the job inline. Accepted tickets are the sole ordering
    ///   authority for this graph, so rejected work can never overtake them.
    pub fn try_enqueue(&self, job: RoutedCommitJob) -> Result<(), RoutedCommitJob> {
        let queued_bytes = job.approx_bytes();
        let tx = &self.tx;
        self.state.try_enqueue(job, queued_bytes, |ticket, job| {
            tx.try_send((ticket, job)).map_err(|error| match error {
                mpsc::error::TrySendError::Full((_, job))
                | mpsc::error::TrySendError::Closed((_, job)) => job,
            })
        })
    }

    /// The active batch size, for diagnostics/tests.
    pub fn max_batch(&self) -> usize {
        self.state.max_batch()
    }
}

/// The drain worker: receive jobs, batch them, run each batch's sequences
/// back-to-back inside ONE `mutation_batch::lock_graph` acquisition.
async fn run_worker(
    graph_name: String,
    mut rx: mpsc::Receiver<(u64, RoutedCommitJob)>,
    config: CoalescerConfig,
    stats: Arc<BatchStats>,
) {
    let mut batch: Vec<RoutedCommitJob> = Vec::with_capacity(config.max_batch);
    let mut next_ticket = 0u64;
    while receive_batch(
        &mut rx,
        &mut batch,
        config,
        &mut next_ticket,
        "routed write coalescer",
        RoutedCommitJob::approx_bytes,
    )
    .await
    {
        flush_batch(&graph_name, std::mem::take(&mut batch), &stats).await;
        batch = Vec::with_capacity(config.max_batch);
    }
}

/// Run a whole batch's job sequences under ONE `lock_graph` acquisition,
/// strictly sequentially and in FIFO (enqueue) order — no job's
/// `commit_mutation_body` call starts until the previous one has fully
/// completed (durable commit AND RAM publish AND CDC emit), so:
///   * a later job's CDC pre-image / `prepublish_success` check in this SAME
///     batch always sees an earlier job's already-applied RAM state;
///   * per-graph write order is preserved (single worker, FIFO channel, no
///     concurrent execution within a batch);
///   * no other `lock_graph` holder (Transaction Commit, ApplyChangeEnvelope,
///     a non-coalescable gateway write, WorkItem commit, …) can interleave
///     ANY of its own durable-commit-then-RAM-publish sequence with this
///     batch's, because the lock is held continuously for the whole batch.
async fn flush_batch(graph_name: &str, batch: Vec<RoutedCommitJob>, stats: &BatchStats) {
    // A caller that cancels before the worker starts has not crossed the durable
    // admission boundary. Drop that job without polling it; later tickets still
    // drain in order. Cancellation after this check is deliberately not
    // interruptible: once the job starts, commit-before-ack requires completing
    // the durable+RAM sequence even if its response receiver disappears.
    let batch: Vec<RoutedCommitJob> = batch
        .into_iter()
        .filter(|job| !job.reply.is_closed())
        .collect();
    if batch.is_empty() {
        return;
    }
    let n = batch.len();
    // `tracing::Span` (unentered) is `Send`; `EnteredSpan` is NOT, so it cannot be
    // held across the `.await`s below (this function spans lock_graph AND every
    // job's own await chain, unlike the sync `write_coalescer::apply_batch` this
    // mirrors). `Instrument` attaches the span to every poll of this async fn's
    // own body without holding a non-Send guard live across an await point.
    async move {
        let _mutation_guard = crate::routed_write_coalescer::lock_graph(graph_name).await;
        for job in batch {
            let RoutedCommitJob {
                run,
                reply,
                request_id,
            } = job;
            // Isolate a malformed/test job panic at this worker boundary. A
            // panic must produce an error response (and release this batch's
            // lock), not kill the sole graph drain and strand later tickets.
            let response = match AbortOnDrop::new(tokio::spawn(run)).await {
                Ok(response) => response,
                Err(error) => {
                    tracing::error!(?error, "routed write coalescer job panicked");
                    Response::err(
                        request_id,
                        "INTERNAL: routed write worker crashed before acknowledging the write",
                    )
                }
            };
            let _ = reply.send(response);
        }
        // One lock ACQUISITION covered `n` ops' durable-commit-then-RAM-publish
        // sequences — this is the contention win (`stats().batches() <
        // stats().ops()` under concurrent load), even though each op still issued
        // its own separate durable commit.
        record_flush(stats, n);
    }
    .instrument(tracing::debug_span!(
        "routed_write_coalescer.flush_batch",
        graph = graph_name,
        batch = n
    ))
    .await;
}

/// Lazily-created per-graph writers, keyed by graph name. Mirrors
/// `write_coalescer::WriteCoalescerRegistry`'s shape but does not need a
/// `core` handle at all: each queued job already carries its own captured
/// `Arc<GraphCore>` (see module docs), so there is no "stale writer applies to
/// a deleted graph's orphaned core" hazard to guard against here.
pub struct RoutedWriteCoalescerRegistry {
    state: CoalescerRegistryState<RoutedGraphWriter>,
}

impl RoutedWriteCoalescerRegistry {
    /// Build an always-on, hardware-sized bounded coalescer registry.
    pub fn new() -> Self {
        Self::with_config(CoalescerConfig::auto())
    }

    /// Explicit constructor (tests): coalescing on, with the given config.
    pub fn with_config(config: CoalescerConfig) -> Self {
        Self {
            state: CoalescerRegistryState::with_config(config),
        }
    }

    /// Get (or lazily create) the writer for `graph_name`, spawning its worker
    /// on first use.
    pub fn writer_for(&self, graph_name: &str) -> Arc<RoutedGraphWriter> {
        self.state.writer_for(graph_name, RoutedGraphWriter::spawn)
    }

    /// Drop the cached writer for `graph_name` (resource hygiene on graph
    /// delete — mirrors `write_coalescer::WriteCoalescerRegistry::remove`,
    /// called alongside it from `DeleteGraph` handling). Not required for
    /// correctness here (see module docs), only to avoid leaking a queue +
    /// worker task per historically-deleted graph name. No-op if no writer
    /// exists yet.
    pub fn remove(&self, graph_name: &str) {
        self.state.writers.remove(graph_name);
    }
}

impl Default for RoutedWriteCoalescerRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// One deterministic async serialization lane for each logical graph. Transaction
/// Commit and the ordinary mutation gateway both acquire it, so OCC validation
/// cannot race a gateway write while its durable-before-RAM batch is in flight. A
/// fixed number of deterministic stripes bounds memory across create/delete churn; a hash
/// collision only serializes two unrelated graphs and cannot weaken correctness.
///
/// The lock is a named site (`lock_graph:<graph>`) of the observability lock registry, so
/// `Introspect locks` shows its holder, its waiters and the longest wait
/// (MEDULLA-OBSERVE-R006.4). A hold past `observe.lock_hold_warn_ms` logs at WARN.
#[track_caller]
pub fn lock_graph(graph: &str) -> impl std::future::Future<Output = GraphLockGuard> + '_ {
    let site = std::panic::Location::caller();
    async move {
        if KEPT.try_with(|kept| *kept == lock_stripe(graph)) == Ok(true) {
            let own = Arc::new(Mutex::new(())).lock_owned();
            let name = format!("lock_graph:{graph}:kept");
            return medulla_observe::locks()
                .site(name)
                .acquire_at(own, site)
                .await;
        }
        let began = Instant::now();
        let lane = medulla_observe::locks()
            .site(format!("lock_graph:{graph}"))
            .acquire_at(striped_lock(&GRAPH_LANES, graph), site)
            .await;
        note(Stage::Lane, began.elapsed());
        lane
    }
}

/// The lanes a staged commit has closed, by stripe, each with the time at which the commit expects
/// to end.
static CLOSED: std::sync::Mutex<std::collections::BTreeMap<usize, Vec<Instant>>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Says that a staged commit holds the lane of `graph`, until it is dropped. A request that writes
/// a graph of this lane is refused meanwhile (MEDULLA-FEDERATED-QUERY-R747.10).
pub struct ClosedLane {
    stripe: usize,
    until: Instant,
}

/// Close the lane of `graph` to requests, for about `expected`.
pub fn close_lane(graph: &str, expected: std::time::Duration) -> ClosedLane {
    use medulla_kernel::lock_recovery::LockRecovery as _;
    let closed = ClosedLane {
        stripe: lock_stripe(graph),
        until: Instant::now() + expected,
    };
    let mut lanes = CLOSED.lock_recovering("the lanes that staged commits hold");
    lanes.entry(closed.stripe).or_default().push(closed.until);
    closed
}

impl Drop for ClosedLane {
    fn drop(&mut self) {
        use medulla_kernel::lock_recovery::LockRecovery as _;
        let mut lanes = CLOSED.lock_recovering("the lanes that staged commits hold");
        let Some(held) = lanes.get_mut(&self.stripe) else {
            return;
        };
        if let Some(own) = held.iter().position(|until| *until == self.until) {
            held.swap_remove(own);
        }
        if held.is_empty() {
            lanes.remove(&self.stripe);
        }
    }
}

/// When a write of `graph` may come again; `None` when no staged commit holds its lane.
pub fn lane_opens_in(graph: &str) -> Option<std::time::Duration> {
    use medulla_kernel::lock_recovery::LockRecovery as _;
    let lanes = CLOSED.lock_recovering("the lanes that staged commits hold");
    let last = lanes.get(&lock_stripe(graph))?.iter().max()?;
    let left = last.saturating_duration_since(Instant::now());
    Some(left.max(std::time::Duration::from_secs(1)))
}

/// The lanes [`lock_graph`] takes, one for each stripe.
static GRAPH_LANES: OnceLock<Vec<Arc<Mutex<()>>>> = OnceLock::new();

/// Refuse a commit into `graph` whose caller brings the lane of another graph: a write under that
/// lane would not wait for the other writes of `graph` (MEDULLA-DURABLE-KERNEL-R956).
pub fn refuse_another_lane(lane: &GraphLockGuard, graph: &str) -> Result<(), String> {
    let held = OwnedMutexGuard::mutex(lane);
    let same = GRAPH_LANES
        .get()
        .is_some_and(|lanes| Arc::ptr_eq(held, &lanes[lock_stripe(graph)]));
    if same {
        Ok(())
    } else {
        Err(format!(
            "INTERNAL: the write lane that is held is not the lane of graph '{graph}'"
        ))
    }
}

tokio::task_local! {
    /// The stripe whose lane this task keeps for the whole of its work.
    static KEPT: usize;
}

/// Run `work` while this task keeps the lane of `graph`: each [`lock_graph`] of the graph that
/// `work` itself makes passes at once, and every other task waits until `work` ends. It is for a
/// write that lost its race against other writers, which must not lose it again
/// (MEDULLA-TYPED-PACKS-R106.19).
///
/// The caller holds no lane. `work` takes the lane in one place at a time and waits for no other
/// task that takes it.
pub async fn with_graph_lane<F: Future>(graph: &str, work: F) -> F::Output {
    let _lane = lock_graph(graph).await;
    KEPT.scope(lock_stripe(graph), work).await
}

/// What an evaluated write waits for before it takes the lane of its graph. A refusal ends the
/// write with nothing committed.
pub type BeforeTheLane = std::pin::Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

tokio::task_local! {
    static BEFORE_THE_LANE: std::sync::Mutex<Option<BeforeTheLane>>;
}

/// Run `work`, whose envelopes are evaluated before the lane of their graph is taken, so that the
/// other writers of the graph wait for the commit only. It is for a writer that comes again when
/// it lost the race against another one: every other write is evaluated under the lane
/// (MEDULLA-TYPED-PACKS-R106.19).
pub async fn before_the_lane<F: Future>(work: F) -> F::Output {
    BEFORE_THE_LANE
        .scope(std::sync::Mutex::new(None), work)
        .await
}

/// As [`before_the_lane`], and what `work` writes waits for `ready` once it is evaluated. Nothing
/// of it is committed before that, and it is judged under the lane by what holds then
/// (MEDULLA-TYPED-PACKS-R106.33).
pub async fn before_the_lane_until<F: Future>(ready: BeforeTheLane, work: F) -> F::Output {
    BEFORE_THE_LANE
        .scope(std::sync::Mutex::new(Some(ready)), work)
        .await
}

/// Whether this task runs inside [`before_the_lane`].
pub fn is_before_the_lane() -> bool {
    BEFORE_THE_LANE.try_with(|_| ()).is_ok()
}

/// Wait for what the writer of this task named in [`before_the_lane_until`], once. Called between
/// the evaluation and the lane.
pub async fn ready_for_the_lane() -> Result<(), String> {
    use medulla_kernel::lock_recovery::LockRecovery as _;
    let ready = BEFORE_THE_LANE.try_with(|ready| {
        let mut ready = ready.lock_recovering("what a write waits for before its lane");
        ready.take()
    });
    match ready {
        Ok(Some(ready)) => {
            let began = Instant::now();
            let answer = ready.await;
            note(Stage::Ready, began.elapsed());
            answer
        }
        _ => Ok(()),
    }
}
/// The lanes of every graph in `graphs`, held together. They are taken in the order of their
/// stripes, and two graphs of one stripe take it once, so two holders never wait for each other.
/// The caller holds no other lane.
pub async fn lock_graphs<'a>(graphs: impl IntoIterator<Item = &'a str>) -> Vec<GraphLockGuard> {
    let stripes: std::collections::BTreeMap<usize, &str> = graphs
        .into_iter()
        .map(|graph| (lock_stripe(graph), graph))
        .collect();
    let mut held = Vec::with_capacity(stripes.len());
    for graph in stripes.into_values() {
        held.push(lock_graph(graph).await);
    }
    held
}

/// One lane for each native write counter of a tenant (MEDULLA-DURABLE-KERNEL-R925). A blob
/// or KV write reads the version of its counter and commits later; the writer holds this lane
/// across both, so two writes of one tenant do not refuse each other with `WRITE_CONFLICT`.
///
/// Its stripes are apart from those of [`lock_graph`], so a holder of a graph lane can take it.
/// It is the inner lock of the two: its holder takes no further lock of either table.
pub async fn lock_native_writes(domain: &str, tenant: &str) -> OwnedMutexGuard<()> {
    static LOCKS: OnceLock<Vec<Arc<Mutex<()>>>> = OnceLock::new();
    striped_lock(&LOCKS, &format!("{domain}\u{1f}{tenant}")).await
}
/// The guard of [`lock_graph`]: it dereferences to the stripe's mutex guard and clears the
/// lock site's holder when dropped.
pub type GraphLockGuard = medulla_observe::registry::locks::Held<OwnedMutexGuard<()>>;

pub const LOCK_STRIPES: usize = 1024;

/// The deterministic stripe a lane key maps to (FNV-1a).
pub fn lock_stripe(key: &str) -> usize {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (hash as usize) % LOCK_STRIPES
}

pub async fn striped_lock(
    table: &'static OnceLock<Vec<Arc<Mutex<()>>>>,
    key: &str,
) -> OwnedMutexGuard<()> {
    let locks = table.get_or_init(|| {
        (0..LOCK_STRIPES)
            .map(|_| Arc::new(Mutex::new(())))
            .collect()
    });
    Arc::clone(&locks[lock_stripe(key)]).lock_owned().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    // spec: MEDULLA-TYPED-PACKS-R106.19
    #[tokio::test]
    async fn a_kept_lane_passes_its_own_work_and_no_other() {
        const GRAPH: &str = "kept-lane";
        with_graph_lane(GRAPH, async {
            drop(lock_graph(GRAPH).await);
            drop(lock_graph(GRAPH).await);
            let other = tokio::spawn(async { drop(lock_graph(GRAPH).await) });
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert!(!other.is_finished());
            other.abort();
        })
        .await;
        drop(lock_graph(GRAPH).await);
    }

    fn job(
        id: u64,
        seen: &Arc<std::sync::Mutex<Vec<u64>>>,
    ) -> (RoutedCommitJob, oneshot::Receiver<Response>) {
        let (reply, response) = oneshot::channel();
        let seen = seen.clone();
        let run: std::pin::Pin<Box<dyn std::future::Future<Output = Response> + Send>> =
            Box::pin(async move {
                seen.lock().expect("test order mutex poisoned").push(id);
                Response::err(id, "test-complete")
            });
        (
            RoutedCommitJob::new(run, reply).with_request_id(id),
            response,
        )
    }

    // spec: MEDULLA-DURABLE-KERNEL-R956
    #[tokio::test]
    async fn a_lane_serves_its_own_graph_only() {
        let lane = lock_graph("lane-of-one").await;
        assert_eq!(refuse_another_lane(&lane, "lane-of-one"), Ok(()));
        assert_ne!(lock_stripe("lane-of-one"), lock_stripe("lane-of-two"));
        let refused = refuse_another_lane(&lane, "lane-of-two").unwrap_err();
        assert!(refused.contains("'lane-of-two'"), "{refused}");
    }

    /// A full bounded queue rejects the new ticket. The rejected future is never
    /// run inline, so it cannot overtake the two tickets already admitted ahead of
    /// it; their execution order remains the declared FIFO order.
    #[tokio::test(flavor = "current_thread")]
    async fn saturated_queue_rejects_without_scheduled_overtaking() {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let writer = RoutedGraphWriter::spawn(
            "ne-169-saturated-order".into(),
            CoalescerConfig {
                max_batch: 1,
                queue_capacity: 2,
                max_linger: Duration::ZERO,
            },
        );

        let (first, first_rx) = job(1, &seen);
        let (second, second_rx) = job(2, &seen);
        let (third, third_rx) = job(3, &seen);
        assert!(writer.try_enqueue(first).is_ok());
        assert!(writer.try_enqueue(second).is_ok());
        let rejected = writer.try_enqueue(third);
        assert!(
            rejected.is_err(),
            "third ticket must receive BUSY/backpressure"
        );
        drop(rejected);
        assert!(
            third_rx.await.is_err(),
            "rejected job must never be acknowledged"
        );

        assert_eq!(first_rx.await.unwrap().id, 1);
        assert_eq!(second_rx.await.unwrap().id, 2);
        assert_eq!(
            *seen.lock().expect("test order mutex poisoned"),
            vec![1, 2],
            "only accepted tickets run, in admission order"
        );
    }

    /// A caller may cancel a queued request before the worker starts it. That ticket
    /// is dropped without polling its future, while a later accepted ticket still
    /// drains. This is the cancellation boundary before durable admission.
    #[tokio::test(flavor = "current_thread")]
    async fn canceled_queued_job_does_not_run_and_later_ticket_drains() {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let writer = RoutedGraphWriter::spawn(
            "ne-169-cancel-boundary".into(),
            CoalescerConfig {
                max_batch: 3,
                queue_capacity: 3,
                max_linger: Duration::ZERO,
            },
        );
        let (first, first_rx) = job(1, &seen);
        let (canceled, canceled_rx) = job(2, &seen);
        let (barrier, barrier_rx) = job(3, &seen);
        assert!(writer.try_enqueue(first).is_ok());
        assert!(writer.try_enqueue(canceled).is_ok());
        assert!(writer.try_enqueue(barrier).is_ok());
        drop(canceled_rx);

        assert_eq!(first_rx.await.unwrap().id, 1);
        assert_eq!(barrier_rx.await.unwrap().id, 3);
        assert_eq!(
            *seen.lock().expect("test order mutex poisoned"),
            vec![1, 3],
            "a canceled pre-start ticket must not mutate RAM or durable state"
        );
    }

    /// A panic in one accepted job is converted into an error response and does not
    /// kill the sole graph worker. The next ticket remains executable, which is the
    /// worker-crash boundary required for forward progress.
    #[tokio::test]
    async fn panicked_job_releases_worker_for_later_ticket() {
        let writer = RoutedGraphWriter::spawn(
            "ne-169-crash-boundary".into(),
            CoalescerConfig {
                max_batch: 1,
                queue_capacity: 2,
                max_linger: Duration::ZERO,
            },
        );
        let (panic_reply, panic_rx) = oneshot::channel();
        let panic_run: std::pin::Pin<Box<dyn std::future::Future<Output = Response> + Send>> =
            Box::pin(async { panic!("adversarial routed job panic") });
        assert!(writer
            .try_enqueue(RoutedCommitJob::new(panic_run, panic_reply).with_request_id(11))
            .is_ok());
        let (next, next_rx) = job(12, &Arc::new(std::sync::Mutex::new(Vec::new())));
        assert!(writer.try_enqueue(next).is_ok());

        let panic_response = panic_rx
            .await
            .expect("panic must be converted to a response");
        assert_eq!(panic_response.id, 11);
        assert!(panic_response
            .error_detail
            .as_deref()
            .is_some_and(|error| error.contains("crashed")));
        assert_eq!(next_rx.await.unwrap().id, 12);
    }

    /// Once an accepted job starts, cancellation of its response receiver cannot
    /// interrupt the durable-before-ack sequence. Reopening a fresh graph writer
    /// then sees the same durable marker and can continue the ordered stream.
    #[tokio::test]
    async fn accepted_job_commits_before_ack_and_reopened_writer_continues() {
        let graph = "ne-169-restart-boundary";
        let durable = Arc::new(std::sync::Mutex::new(Vec::<u64>::new()));
        let started = Arc::new(tokio::sync::Notify::new());
        let finished = Arc::new(tokio::sync::Notify::new());
        let writer = RoutedGraphWriter::spawn(
            graph.into(),
            CoalescerConfig {
                max_batch: 1,
                queue_capacity: 2,
                max_linger: Duration::ZERO,
            },
        );
        let (reply, response) = oneshot::channel();
        let durable_for_job = durable.clone();
        let started_for_job = started.clone();
        let finished_for_job = finished.clone();
        let run: std::pin::Pin<Box<dyn std::future::Future<Output = Response> + Send>> =
            Box::pin(async move {
                durable_for_job
                    .lock()
                    .expect("test durable mutex poisoned")
                    .push(1);
                started_for_job.notify_one();
                tokio::task::yield_now().await;
                finished_for_job.notify_one();
                Response::err(21, "test-complete")
            });
        assert!(writer
            .try_enqueue(RoutedCommitJob::new(run, reply).with_request_id(21))
            .is_ok());
        started.notified().await;
        drop(response);
        finished.notified().await;
        assert_eq!(
            *durable.lock().expect("test durable mutex poisoned"),
            vec![1],
            "accepted work commits even when its response receiver is canceled"
        );
        drop(writer);

        let reopened = RoutedGraphWriter::spawn(
            graph.into(),
            CoalescerConfig {
                max_batch: 1,
                queue_capacity: 1,
                max_linger: Duration::ZERO,
            },
        );
        let durable_for_reopen = durable.clone();
        let (reply, response) = oneshot::channel();
        let run: std::pin::Pin<Box<dyn std::future::Future<Output = Response> + Send>> =
            Box::pin(async move {
                durable_for_reopen
                    .lock()
                    .expect("test durable mutex poisoned")
                    .push(2);
                Response::err(22, "test-complete")
            });
        assert!(reopened
            .try_enqueue(RoutedCommitJob::new(run, reply).with_request_id(22))
            .is_ok());
        assert_eq!(response.await.unwrap().id, 22);
        assert_eq!(
            *durable.lock().expect("test durable mutex poisoned"),
            vec![1, 2],
            "a reopened worker must continue from the durable commit stream"
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R747.10
    #[test]
    fn a_closed_lane_opens_with_its_last_import() {
        let graph = "closed-by-imports";
        assert!(lane_opens_in(graph).is_none());
        let first = close_lane(graph, std::time::Duration::from_secs(90));
        let second = close_lane(graph, std::time::Duration::ZERO);
        assert!(lane_opens_in(graph).unwrap() > std::time::Duration::from_secs(60));
        drop(first);
        assert_eq!(
            lane_opens_in(graph),
            Some(std::time::Duration::from_secs(1))
        );
        drop(second);
        assert!(lane_opens_in(graph).is_none());
    }
}
