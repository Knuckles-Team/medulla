use std::sync::atomic::{AtomicU64, Ordering};

use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_server_api::api::persistence::PersistenceBackend;

use super::super::tests::{projection_budget_batch, shard_backend};
use super::super::CONSUMER;
use super::*;

const GRAPHS: usize = 40;

struct Served {
    state: Arc<RwLock<ServerState>>,
    backend: Arc<medulla_persistence::redb_backend::RedbBackend>,
    arrivals: Arc<OutboxArrivals>,
    root: std::path::PathBuf,
    woken: Arc<AtomicU64>,
    /// What the worker sleeps on.
    wake: Arc<Notify>,
}

fn name(index: usize) -> String {
    format!("followed-{index}")
}

impl Served {
    /// A server with `GRAPHS` resident graphs of one commit each, before the worker starts.
    async fn new() -> Self {
        let (root, root_str, backend) = shard_backend("open the followed store");
        let mut state =
            ServerState::new_for_test("follow-secret", ServerState::test_isolation("follow"));
        state.persistence = Some(backend.clone());
        state.persist_dir = Some(root_str);
        let woken = Arc::new(AtomicU64::new(0));
        let wakes = Arc::clone(&woken);
        let wake = Arc::new(Notify::new());
        let bell = Arc::clone(&wake);
        let served = Self {
            state: Arc::new(RwLock::new(state)),
            backend,
            arrivals: OutboxArrivals::follow(TOPIC, move || {
                wakes.fetch_add(1, Ordering::SeqCst);
                bell.notify_one();
            }),
            root,
            woken,
            wake,
        };
        for index in 0..GRAPHS {
            served.enter(index).await;
            served.commit(index, 0).await;
        }
        served
    }

    async fn enter(&self, index: usize) {
        let mut state = self.state.write().await;
        let created = state
            .registry
            .create_graph(&name(index), GraphType::Agent, None);
        created.expect("create a graph");
    }

    async fn commit(&self, index: usize, row: u64) {
        let graph = name(index);
        let batch = projection_budget_batch(&graph, row);
        let committed = self
            .backend
            .commit_mutation_batch(&graph, &batch, None, row + 1);
        committed.await.expect("commit a wake-up");
    }

    async fn projected(&self, index: usize) -> Option<u64> {
        let graph = name(index);
        let read = self
            .backend
            .read_mutation_projection_cursor(&graph, CONSUMER);
        read.await.unwrap()?.committed_version.graph_target()
    }

    async fn turn(&self, agenda: &mut Agenda, clock: fn() -> u64) -> Duration {
        turn(&self.state, &self.arrivals, agenda, clock).await
    }

    /// Turns until nothing is due.
    async fn settle(&self, agenda: &mut Agenda, clock: fn() -> u64) {
        for _ in 0..100 {
            if self.turn(agenda, clock).await > Duration::ZERO {
                return;
            }
        }
        panic!("the worker finds no end");
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        self.backend.shutdown();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Every graph is looked at from the start, and none again while nothing happens. A commit leads
/// to a look at its own graph only.
// spec: MEDULLA-DURABLE-KERNEL-R086.19
#[tokio::test(flavor = "current_thread")]
async fn a_worker_looks_at_no_graph_in_which_nothing_happened() {
    static NOW_MS: AtomicU64 = AtomicU64::new(1_000_000);
    let clock = || NOW_MS.load(Ordering::SeqCst);
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let served = Served::new().await;
    let mut agenda = Agenda::default();
    served.settle(&mut agenda, clock).await;
    for index in 0..GRAPHS {
        assert_eq!(served.projected(index).await, Some(1), "{}", name(index));
    }
    // The second look after a lease term is the last one without a commit.
    NOW_MS.fetch_add(CLAIM_LEASE_MS + 1, Ordering::SeqCst);
    served.settle(&mut agenda, clock).await;

    let (looks, woken) = (agenda.looks, served.woken.load(Ordering::SeqCst));
    for _ in 0..500 {
        NOW_MS.fetch_add(CHECK_MS, Ordering::SeqCst);
        let wait = served.turn(&mut agenda, clock).await;
        assert_eq!(wait, Duration::from_millis(CHECK_MS));
    }
    assert_eq!(agenda.looks, looks, "an idle worker looks at no graph");
    assert_eq!(served.woken.load(Ordering::SeqCst), woken);

    served.commit(7, 1).await;
    assert_eq!(served.woken.load(Ordering::SeqCst), woken + 1);
    served.settle(&mut agenda, clock).await;
    assert_eq!(served.projected(7).await, Some(2));
    // One look projects the event, one finds that it was the last.
    assert_eq!(agenda.looks, looks + 2);
}

/// The announcement of a commit is lost. The two numbers differ, and the worker finds the graph.
// spec: MEDULLA-DURABLE-KERNEL-R086.19
#[tokio::test(flavor = "current_thread")]
async fn a_lost_announcement_leaves_no_graph_behind() {
    static NOW_MS: AtomicU64 = AtomicU64::new(1_000_000);
    let clock = || NOW_MS.load(Ordering::SeqCst);
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let served = Served::new().await;
    let mut agenda = Agenda::default();
    served.settle(&mut agenda, clock).await;

    medulla_transaction::test_access::lose_one_arrival();
    let woken = served.woken.load(Ordering::SeqCst);
    served.commit(3, 1).await;
    assert_eq!(served.woken.load(Ordering::SeqCst), woken);
    served.settle(&mut agenda, clock).await;
    assert_eq!(served.projected(3).await, Some(1), "nobody was told");
    for _ in 0..3 {
        served.settle(&mut agenda, clock).await;
    }
    assert_eq!(served.projected(3).await, Some(2));

    let looks = agenda.looks;
    for _ in 0..20 {
        served.turn(&mut agenda, clock).await;
    }
    assert_eq!(agenda.looks, looks, "it is found once");
}

/// A graph that is opened later is looked at then, also when no commit names it: its wake-ups may
/// be from before the start.
// spec: MEDULLA-DURABLE-KERNEL-R086.19
#[tokio::test(flavor = "current_thread")]
async fn a_graph_that_becomes_resident_is_looked_at() {
    static NOW_MS: AtomicU64 = AtomicU64::new(1_000_000);
    let clock = || NOW_MS.load(Ordering::SeqCst);
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let served = Served::new().await;
    let mut agenda = Agenda::default();
    served.commit(GRAPHS, 0).await;
    served.settle(&mut agenda, clock).await;
    assert_eq!(served.projected(GRAPHS).await, None, "not resident");
    served.enter(GRAPHS).await;
    served.settle(&mut agenda, clock).await;
    assert_eq!(served.projected(GRAPHS).await, Some(1));
}

/// A commit that comes after the last look and before the worker sleeps ends that sleep at once.
// spec: MEDULLA-DURABLE-KERNEL-R086.19
#[tokio::test(flavor = "current_thread")]
async fn a_commit_before_the_worker_sleeps_wakes_it() {
    static NOW_MS: AtomicU64 = AtomicU64::new(1_000_000);
    let clock = || NOW_MS.load(Ordering::SeqCst);
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let served = Served::new().await;
    let mut agenda = Agenda::default();
    served.settle(&mut agenda, clock).await;
    // The wake-ups of the commits before the start.
    sleep(&served.wake, Duration::from_millis(1)).await;

    for row in 1..5 {
        let wait = served.turn(&mut agenda, clock).await;
        assert!(wait > Duration::ZERO, "nothing is open");
        served.commit(9, row).await;
        let asleep = sleep(&served.wake, Duration::from_secs(3_600));
        let limit = Duration::from_secs(10);
        let ended = tokio::time::timeout(limit, asleep).await;
        ended.expect("the worker sleeps over a commit");
        served.settle(&mut agenda, clock).await;
        assert_eq!(served.projected(9).await, Some(row + 1));
    }
}

/// Work that was open when the process ended is done after the start, without another commit.
// spec: MEDULLA-DURABLE-KERNEL-R086.19
#[tokio::test(flavor = "current_thread")]
async fn a_restarted_worker_does_the_open_work() {
    static NOW_MS: AtomicU64 = AtomicU64::new(1_000_000);
    let clock = || NOW_MS.load(Ordering::SeqCst);
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let mut served = Served::new().await;
    served.settle(&mut Agenda::default(), clock).await;
    served.commit(11, 1).await;

    // What the ended process was told is gone with it.
    served.arrivals = OutboxArrivals::follow(TOPIC, || {});
    assert!(served.arrivals.take().is_empty());
    served.settle(&mut Agenda::default(), clock).await;
    assert_eq!(served.projected(11).await, Some(2));
}
