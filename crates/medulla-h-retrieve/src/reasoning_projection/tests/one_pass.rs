//! The events a sweep holds of one graph enter its image in one pass
//! (MEDULLA-INCREMENTAL-VIEWS-R018.7).

use std::sync::atomic::{AtomicU64, Ordering};

use medulla_server_api::api::persistence::PersistenceBackend;

use super::*;

const START_MS: u64 = 1_000_000;

struct Held {
    root: PathBuf,
    root_str: String,
    graph: String,
    core: Arc<medulla_graph_core::graph::GraphCore>,
    backend: Arc<medulla_persistence::redb_backend::RedbBackend>,
}

impl Held {
    /// A graph with `rows` commits nobody has projected.
    async fn with_commits(name: &str, rows: u64) -> Self {
        let (root, root_str, backend) = shard_backend(name);
        let graph = format!("{name}-{}", std::process::id());
        for row in 0..rows {
            let batch = projection_budget_batch(&graph, row);
            let committed = backend.commit_mutation_batch(&graph, &batch, None, row + 1);
            committed.await.unwrap();
        }
        let core = Arc::new(medulla_graph_core::graph::GraphCore::new());
        core.add_node("derived".to_string(), derived_properties());
        Self {
            root,
            root_str,
            graph,
            core,
            backend,
        }
    }

    fn context(&self, clock: fn() -> u64) -> ProjectionContext {
        ProjectionContext {
            persistence: self.backend.clone(),
            persist_dir: Some(self.root_str.clone()),
            graphs: vec![held(&self.graph, &self.core)],
            clock,
        }
    }

    fn owner(&self) -> ImageOwner {
        let persistence: Arc<dyn PersistenceBackend> = self.backend.clone();
        ImageOwner::of(Some(&persistence), Some(&self.root_str), &self.graph).unwrap()
    }

    /// Claim every waiting event and bring the graph to the version of the last.
    async fn claim(&self) -> Vec<LeasedEvent> {
        let persistence: Arc<dyn PersistenceBackend> = self.backend.clone();
        assert!(ensure_subscription(&persistence, &self.graph).await);
        let mut budget =
            OutboxClaimBudget::new(CLAIM_SWEEP_LIMIT, CLAIM_LEASE_MS, START_MS).unwrap();
        let claimed = persistence.claim_mutation_outbox(&self.graph, CONSUMER, &mut budget);
        let mut events = Vec::new();
        for lease in claimed.await.unwrap().claims {
            let context = self.context(|| START_MS);
            assert!(
                super::super::publication::has_ended(
                    &context,
                    &self.graph,
                    &self.graph,
                    &self.core,
                    &lease
                )
                .await
            );
            let resolved = resolve_projection_wakeup(&persistence, &self.graph, &lease).await;
            let (wakeup, changed_rows) = resolved.unwrap();
            events.push(LeasedEvent {
                lease,
                wakeup,
                changed_rows,
            });
        }
        events
    }

    async fn cursor(&self) -> Option<u64> {
        let read = self
            .backend
            .read_mutation_projection_cursor(&self.graph, CONSUMER);
        read.await.unwrap()?.committed_version.graph_target()
    }

    fn position(&self) -> Option<u64> {
        let index = load_index(&self.owner()).unwrap().unwrap();
        index.position.map(|position| position.source_graph_version)
    }

    fn end(self) {
        self.backend.shutdown();
        let _ = std::fs::remove_dir_all(self.root);
    }
}

/// The image of one pass is the one of a pass for each event, byte for byte.
// spec: MEDULLA-INCREMENTAL-VIEWS-R018.7
#[tokio::test(flavor = "current_thread")]
async fn one_pass_leaves_the_image_of_a_pass_for_each_event() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let held = Held::with_commits("one-pass", 4).await;
    let owner = held.owner();
    assert!(initialize_index(owner.clone(), held.core.clone()).await);
    let events = held.claim().await;
    assert_eq!(events.len(), 4);
    let path = snapshot_path(Some(&held.root_str), &held.graph).unwrap();
    let before = std::fs::read(&path).unwrap();

    let applied = apply_events(&owner, &held.core, &events, None).unwrap();
    assert_eq!((applied.events, applied.refused), (4, None));
    let together = std::fs::read(&path).unwrap();
    std::fs::write(&path, &before).unwrap();
    for event in events.chunks(1) {
        apply_events(&owner, &held.core, event, None).unwrap();
    }
    assert_eq!(std::fs::read(&path).unwrap(), together);
    assert_ne!(before, together);
    held.end();
}

/// An event that is refused leaves the image with the ones before it, and none of its own.
// spec: MEDULLA-INCREMENTAL-VIEWS-R018.7
#[tokio::test(flavor = "current_thread")]
async fn a_refused_event_ends_the_pass_after_the_ones_before_it() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let held = Held::with_commits("one-pass-refused", 4).await;
    let owner = held.owner();
    assert!(initialize_index(owner.clone(), held.core.clone()).await);
    let mut events = held.claim().await;
    events.swap(1, 2);
    let applied = apply_events(&owner, &held.core, &events, None).unwrap();
    assert_eq!(applied.events, 2);
    assert!(applied.refused.unwrap().starts_with(STALE_POSITION));
    assert_eq!(held.position(), Some(3));
    let first_refused = apply_events(&owner, &held.core, &events[..1], None).unwrap();
    assert_eq!(first_refused.events, 0);
    assert!(first_refused.refused.is_some());
    held.end();
}

/// The process ends after the image is published, before the first event is acknowledged or
/// between two of them. The next one gets every event that was not, and reaches the last.
// spec: MEDULLA-INCREMENTAL-VIEWS-R018.7
#[tokio::test(flavor = "current_thread")]
async fn a_process_that_ends_between_the_image_and_its_acknowledgements_loses_no_event() {
    static NOW_MS: AtomicU64 = AtomicU64::new(START_MS);
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    for acknowledged in 0..4u64 {
        NOW_MS.store(START_MS, Ordering::SeqCst);
        let held = Held::with_commits(&format!("one-pass-ended-{acknowledged}"), 4).await;
        let owner = held.owner();
        assert!(initialize_index(owner.clone(), held.core.clone()).await);
        let events = held.claim().await;
        apply_events(&owner, &held.core, &events, None).unwrap();
        let context = held.context(|| NOW_MS.load(Ordering::SeqCst));
        let leases: Vec<_> = events.into_iter().map(|event| event.lease).collect();
        let first = &leases[..acknowledged as usize];
        let done = acknowledge(&context, &owner, &held.core, first).await;
        assert_eq!(done, first.len());
        assert_eq!(
            held.cursor().await,
            (acknowledged > 0).then_some(acknowledged)
        );

        // Here the process ends. The next one waits for the leases, then follows.
        for _ in 0..4 {
            NOW_MS.fetch_add(2 * CLAIM_LEASE_MS + 2, Ordering::SeqCst);
            process_graphs(&context).await;
        }
        assert_eq!(held.cursor().await, Some(4), "{acknowledged} acknowledged");
        assert_eq!(held.position(), Some(4), "{acknowledged} acknowledged");
        held.end();
    }
}
