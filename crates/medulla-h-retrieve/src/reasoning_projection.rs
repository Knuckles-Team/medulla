//! Durable, incremental epistemic/causal/materialization projection worker.
//!
//! The authoritative MutationBatch outbox is the scheduling input; its digest-only
//! lease resolves the canonical operation/state record from the same authority.
//! Each lease is applied idempotently, the compact projection is atomically
//! snapshotted, and only then is it acknowledged.
//!
//! The acknowledgement IS the cursor advance. The mutation kernel marks the
//! delivery row delivered and writes the `(scope, consumer)` watermark in one
//! transaction, so this worker never acknowledges and then separately advances or
//! re-reads a watermark: a crash between those two steps is not representable,
//! and the advanced cursor comes back from the acknowledgement itself.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use medulla_epistemic::IncrementalReasoningIndex;
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use medulla_server_api::state::ServerState;

pub use image::ImageOwner;
use image::{Image, ImageRef};

// The outbox-tailing half of this module. The durable outbox -- its leases, its
// claim budget and its projection cursors -- is a mutation-kernel ledger only the
// redb authority holds, so the `PersistenceBackend` methods that carry it are
// gated on `redb` and so is every item here that calls them. The reader half
// (`read_index`, `materialization_status`, `stale_materializations`,
// `recompute_materialization`) serves from the on-disk projection and is not.

#[cfg(feature = "redb")]
use medulla_core::registry::GraphHandle;
#[cfg(any(feature = "redb", test))]
use medulla_epistemic::ProjectionPosition;
#[cfg(feature = "redb")]
use medulla_epistemic::{CommittedSource, IncrementalDelta, ReasoningProjectionWakeup};
#[cfg(feature = "redb")]
use medulla_mutation_types::mutation_scope::CommittedVersion;
#[cfg(feature = "redb")]
use medulla_mutation_types::mutation_scope::MutationOutboxLease;
#[cfg(feature = "redb")]
use medulla_mutation_types::mutation_scope::MutationProjectionCursor;
#[cfg(feature = "redb")]
use medulla_protocol_types::mutation_batch::MutationBatchStatus;
#[cfg(feature = "redb")]
use medulla_transaction::OutboxClaimBudget;
#[cfg(feature = "redb")]
use std::collections::{HashMap, HashSet};
#[cfg(feature = "redb")]
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The one durable name this worker has on every graph's ledger.
///
/// The retired shard ledger carried two: a `projection` for its
/// `(projection, tenant, graph)` cursor key and a `consumer` for its
/// `(batch, ordinal, consumer)` lease key. Under one scope key both are
/// `(scope, consumer)`, and the lease the kernel hands back carries this exact
/// string, so an acknowledgement could not name a different one even if the
/// second constant had survived.
#[cfg(feature = "redb")]
pub const CONSUMER: &str = "reasoning-projection-v1";

/// The topic this worker is durably subscribed to.
///
/// Every batch `mutation_batch::compile` builds carries exactly one
/// `engine.projection.rebuild` outbox intent, so this subscription is the whole
/// committed stream rather than a slice of it -- and it is where the filtering
/// the retired path did after claiming now happens, one index scan earlier.
#[cfg(feature = "redb")]
const TOPIC: &str = medulla_protocol_types::mutation_batch::PROJECTION_TOPIC;

/// Rows one sweep may claim across every graph it visits.
///
/// A quarter of it -- the budget's consecutive-claim cap -- is 64, which is
/// exactly the per-graph limit the retired shard claim took.
#[cfg(feature = "redb")]
const CLAIM_SWEEP_LIMIT: u32 = 256;

/// How long a claimed row stays leased to this worker.
#[cfg(feature = "redb")]
const CLAIM_LEASE_MS: u64 = 30_000;

/// The refusal of an event the image is already ahead of.
#[cfg(feature = "redb")]
const STALE_POSITION: &str = "STALE_PROJECTION_POSITION";

/// The refusal of an acknowledgement while an earlier row is unresolved.
#[cfg(feature = "redb")]
const ORDER_GAP: &str = "OUTBOX_ORDER_GAP";

const MAX_PROJECTION_SNAPSHOT_BYTES: u64 = 256 * 1024 * 1024;
const MAX_PROJECTION_SNAPSHOT_ITEMS: usize = 4_000_000;
const MAX_PROJECTION_SNAPSHOT_DEPTH: usize = 64;
const PROJECTION_SNAPSHOT_SIZE_LIMIT_ERROR: &str =
    "reasoning projection snapshot exceeds its size limit";

/// Constant-memory output guard for durable projection serialization. The inner
/// writer never receives a byte slice that would move the image past `max_bytes`.
struct BoundedSnapshotWriter<'a, W: Write + ?Sized> {
    inner: &'a mut W,
    written: u64,
    max_bytes: u64,
    limit_exceeded: bool,
}

impl<'a, W: Write + ?Sized> BoundedSnapshotWriter<'a, W> {
    pub fn new(inner: &'a mut W, max_bytes: u64) -> Self {
        Self {
            inner,
            written: 0,
            max_bytes,
            limit_exceeded: false,
        }
    }

    fn admit(&mut self, len: usize) -> std::io::Result<u64> {
        let len = u64::try_from(len).map_err(|_| {
            self.limit_exceeded = true;
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                PROJECTION_SNAPSHOT_SIZE_LIMIT_ERROR,
            )
        })?;
        if len > self.max_bytes.saturating_sub(self.written) {
            self.limit_exceeded = true;
            return Err(std::io::Error::other(PROJECTION_SNAPSHOT_SIZE_LIMIT_ERROR));
        }
        Ok(len)
    }
}

impl<W: Write + ?Sized> Write for BoundedSnapshotWriter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let admitted = self.admit(buf.len())?;
        let written = self.inner.write(buf)?;
        if written > buf.len() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "snapshot writer reported an invalid byte count",
            ));
        }
        let written = u64::try_from(written).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "snapshot writer byte count overflowed",
            )
        })?;
        debug_assert!(written <= admitted);
        self.written += written;
        Ok(written as usize)
    }

    fn write_all(&mut self, buf: &[u8]) -> std::io::Result<()> {
        let admitted = self.admit(buf.len())?;
        self.inner.write_all(buf)?;
        self.written += admitted;
        Ok(())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Serializes local projection image replacement. Consensus/outbox ordering is the
/// authority; this lock only prevents two same-process readers from racing the
/// atomic file replacement and is never itself consulted as reasoning state.
fn projection_write_lock() -> &'static Arc<tokio::sync::Mutex<()>> {
    static LOCK: OnceLock<Arc<tokio::sync::Mutex<()>>> = OnceLock::new();
    LOCK.get_or_init(|| Arc::new(tokio::sync::Mutex::new(())))
}

/// Run one complete projection filesystem transaction off the Tokio executor.
///
/// The closure owns every path, snapshot, and graph handle. After task admission,
/// cancellation of the awaiting request cannot drop
/// the process-local serialization guard or a temporary snapshot halfway through
/// publication: the blocking job runs its cleanup to completion before releasing
/// the guard.
async fn run_projection_job<T, F>(job: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    // Async admission keeps contenders off the bounded blocking pool. The
    // owned guard is then transferred into the accepted job, so cancellation
    // of this waiter cannot release it before the filesystem transaction ends.
    let guard = projection_write_lock().clone().lock_owned().await;
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        job()
    })
    .await
    .map_err(|_| "reasoning projection persistence task failed".to_string())?
}

/// Start the singleton projection loop after graph recovery.
///
/// A build without the redb authority has no durable outbox to tail at all --
/// the leases and the projection cursors are mutation-kernel ledger rows -- so
/// there is no loop to start. The projection reader below still serves whatever
/// is on disk.
pub fn spawn(state: Arc<RwLock<ServerState>>) {
    #[cfg(feature = "redb")]
    medulla_observe::spawn::spawn(
        medulla_observe::registry::tasks::TaskSpec {
            name: "reasoning-projection".to_string(),
            owner: "h-retrieve".to_string(),
            kind: medulla_observe::registry::tasks::TaskKind::Projection,
        },
        projection_loop(state),
    );
    #[cfg(not(feature = "redb"))]
    drop(state);
}

#[cfg(feature = "redb")]
struct ProjectionContext {
    persistence: Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>,
    persist_dir: Option<String>,
    graphs: Vec<GraphHandle>,
    /// The worker's wall clock, injected so a sweep's lease arithmetic is
    /// testable exactly. Production passes `current_time_ms`.
    clock: fn() -> u64,
}

#[cfg(feature = "redb")]
async fn projection_loop(state: Arc<RwLock<ServerState>>) {
    let mut turns = 0_u64;
    loop {
        // One progress call per turn: the loop turns at least once a second.
        turns += 1;
        medulla_observe::spawn::progress(
            medulla_observe::registry::tasks::ProgressCursor::Counter(turns),
            turns,
        );
        let Some(context) = projection_context(&state).await else {
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        };
        let progressed = process_graphs(&context).await;
        // The context holds every graph in memory, and a graph that is held never leaves it
        // (MEDULLA-DURABLE-KERNEL-R086.2).
        drop(context);
        if !progressed {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}

#[cfg(feature = "redb")]
async fn projection_context(state: &Arc<RwLock<ServerState>>) -> Option<ProjectionContext> {
    let state = state.read().await;
    let persistence = state.persistence.clone();
    let persist_dir = state.persist_dir.clone();
    let graphs = state
        .registry
        .all_entries()
        .into_iter()
        .filter_map(|entry| state.registry.handle(&entry.name))
        .collect();
    let persistence = persistence?;
    Some(ProjectionContext {
        persistence,
        persist_dir,
        graphs,
        clock: current_time_ms,
    })
}

/// One sweep over every registered graph, under ONE claim budget.
///
/// The budget is the sweep's value, not the call's. A claim is bound to exactly
/// one serving scope by construction, so DESIGN.md's per-tenant weighted round
/// robin and its consecutive-claim cap only mean anything across the scopes a
/// sweep visits; rebuilding the budget per graph would cap nothing and the whole
/// fairness rule would be inert. It is rebuilt per SWEEP rather than kept alive
/// across sweeps because it carries the `now_ms` every lease deadline is measured
/// from, and a stale one would hand out leases that are already expired.
#[cfg(feature = "redb")]
async fn process_graphs(context: &ProjectionContext) -> bool {
    let Ok(mut budget) =
        OutboxClaimBudget::new(CLAIM_SWEEP_LIMIT, CLAIM_LEASE_MS, (context.clock)())
    else {
        return false;
    };
    let mut progressed = false;
    for held in &context.graphs {
        // Reuse one budget for the whole sweep. All graph-shard scopes share
        // the reserved ledger tenant, so the budget never observes cross-tenant
        // contention here; its remaining count still bounds total work across
        // every graph without a per-graph reset that could exceed the sweep.
        if process_graph(context, held, &mut budget).await {
            progressed = true;
        }
    }
    progressed
}

/// Graphs whose durable outbox subscription this process has established.
///
/// The subscription itself is the durable fact; this only keeps the worker from
/// opening a write transaction per graph on every poll to re-assert something it
/// already proved. It is deliberately process-local, so an empty memo after a
/// restart costs one idempotent re-subscribe and can never mean a missing
/// subscription.
#[cfg(feature = "redb")]
fn subscribed_graphs() -> &'static RwLock<HashSet<String>> {
    static SUBSCRIBED: OnceLock<RwLock<HashSet<String>>> = OnceLock::new();
    SUBSCRIBED.get_or_init(|| RwLock::new(HashSet::new()))
}

/// Establish this worker's durable subscription on one graph, once.
///
/// A subscription is a real precondition of a claim, not a formality: the kernel
/// refuses to claim for a consumer that has none, and the subscription is what
/// bounds the ordered stream the watermark names. It is asserted here, at the
/// worker's startup on a graph, rather than recovered from a failed claim --
/// a claim that quietly subscribed itself could widen a live projection's stream
/// without anyone having decided to.
#[cfg(feature = "redb")]
async fn ensure_subscription(
    persistence: &Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>,
    graph_fname: &str,
) -> bool {
    if subscribed_graphs().read().await.contains(graph_fname) {
        return true;
    }
    if persistence
        .subscribe_mutation_outbox(graph_fname, CONSUMER, TOPIC)
        .await
        .is_err()
    {
        return false;
    }
    subscribed_graphs()
        .write()
        .await
        .insert(graph_fname.to_string());
    true
}

#[cfg(feature = "redb")]
async fn process_graph(
    context: &ProjectionContext,
    held: &GraphHandle,
    budget: &mut OutboxClaimBudget,
) -> bool {
    let (graph, core) = (held.name.as_str(), &held.core);
    let graph_fname = medulla_kernel::persist::sanitize(graph);
    if pause::waits(&graph_fname, (context.clock)()) {
        return false;
    }
    let owner = match ImageOwner::of(
        Some(&context.persistence),
        context.persist_dir.as_deref(),
        graph,
    ) {
        Ok(owner) => owner,
        Err(error) => {
            tracing::warn!(%error, "reasoning projection could not read the graph catalog");
            return false;
        }
    };
    // The graph was deleted since the sweep began, and another one may have its name: what this
    // core holds is not derived for that one (MEDULLA-INCREMENTAL-VIEWS-R018.4).
    if !held.is_stored_as(owner.incarnation.as_deref()) {
        return false;
    }
    if !initialize_index(owner.clone(), core.clone()).await {
        return false;
    }
    if !ensure_subscription(&context.persistence, &graph_fname).await {
        return false;
    }
    // A deferred outcome is the queue's own backpressure: a full in-flight set,
    // a spent allowance or an incomplete index backfill claims nothing and
    // leaves every durable intention pending. An empty non-deferred outcome is
    // an idle queue. Neither is projection progress.
    // The budget's limit and fairness run are the sweep's, but each scope's
    // leases run their full term from the moment THIS scope is claimed: the
    // graphs before it may have taken most of a lease term already.
    budget.restamp((context.clock)());
    let outcome = match context
        .persistence
        .claim_mutation_outbox(&graph_fname, CONSUMER, budget)
        .await
    {
        Ok(outcome) => outcome,
        Err(error) => {
            // A graph purge retires the durable consumer and cursor together,
            // but this process-local memo and the derived snapshot live outside
            // that transaction.  The exact missing-subscription refusal is the
            // durable proof that a cached name no longer names the incarnation
            // we subscribed to.  Drop both aliases and defer: the next sweep
            // rebuilds from the current GraphCore before re-subscribing.  Other
            // claim errors must never discard a valid projection image.
            if error == "outbox consumer has no durable subscription"
                && retire_image(context.persist_dir.clone(), graph_fname.clone()).await
            {
                subscribed_graphs().write().await.remove(&graph_fname);
            }
            return false;
        }
    };
    if outcome.is_deferred() || !recovery::rebuild_after_skipped(&owner, core, &outcome).await {
        return false;
    }
    let leased = outcome.claims.len();
    let done = process_leases(context, graph, &owner, core.clone(), outcome.claims).await;
    if done < leased {
        pause::after_stop(&graph_fname, (context.clock)());
    } else {
        pause::clear(&graph_fname);
    }
    done > 0
}

/// Remove the image of a deleted graph with the deletion. Without it the image is read by nobody,
/// since the next graph of the name is another incarnation; it only keeps room on the disk.
pub async fn forget_graph(persist_dir: Option<&str>, graph: &str) {
    let persist_dir = persist_dir.map(str::to_owned);
    let graph_fname = medulla_kernel::persist::sanitize(graph);
    let removed = run_projection_job(move || {
        remove_projection_snapshot(persist_dir.as_deref(), &graph_fname)
    });
    if let Err(error) = removed.await {
        tracing::warn!(%error, "the reasoning projection of a deleted graph stays on the disk");
    }
}

/// Remove the name-keyed derived image after the durable ledger proves that
/// this process's cached subscription belongs to a retired graph incarnation.
///
/// The projection is rebuildable from the current authoritative `GraphCore`.
/// Failure leaves the memo in place so the next sweep repeats the exact
/// missing-subscription recovery instead of subscribing while a retired image
/// could still shadow the recreated graph.
#[cfg(feature = "redb")]
async fn retire_image(persist_dir: Option<String>, graph_fname: String) -> bool {
    run_projection_job(move || remove_projection_snapshot(persist_dir.as_deref(), &graph_fname))
        .await
        .is_ok()
}

/// What tells one image file from another: a published image is a new file.
#[cfg(feature = "redb")]
type ImageStamp = (SystemTime, u64, u64);

#[cfg(feature = "redb")]
fn image_stamp(path: &Path) -> Option<ImageStamp> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    #[cfg(unix)]
    let file = std::os::unix::fs::MetadataExt::ino(&metadata);
    #[cfg(not(unix))]
    let file = 0;
    Some((metadata.modified().ok()?, metadata.len(), file))
}

/// The images this process has read and found valid for the incarnation beside the stamp. A sweep reads an image again only when the
/// file is another one, so a graph without new events costs a sweep no decoding.
#[cfg(feature = "redb")]
fn checked_images() -> std::sync::MutexGuard<'static, HashMap<PathBuf, (ImageStamp, Option<String>)>>
{
    static CHECKED: OnceLock<std::sync::Mutex<HashMap<PathBuf, (ImageStamp, Option<String>)>>> =
        OnceLock::new();
    CHECKED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(feature = "redb")]
async fn initialize_index(
    owner: ImageOwner,
    core: Arc<medulla_graph_core::graph::GraphCore>,
) -> bool {
    match run_projection_job(move || {
        let path = snapshot_path(owner.persist_dir.as_deref(), &owner.graph_fname);
        let stamp = path
            .as_deref()
            .and_then(image_stamp)
            .map(|stamp| (stamp, owner.incarnation.clone()));
        if let (Some(path), Some(stamp)) = (&path, &stamp) {
            if checked_images().get(path) == Some(stamp) {
                return Ok(true);
            }
        }
        // An image ahead of its graph was made for another state of it, such as the one before a
        // restore: it counts as none (MEDULLA-INCREMENTAL-VIEWS-R018.5).
        let of_this_state = |index: &IncrementalReasoningIndex| {
            let version = index
                .position
                .as_ref()
                .map_or(0, |at| at.source_graph_version);
            version <= core.version()
        };
        match load_index(&owner).map(|index| index.filter(of_this_state)) {
            Ok(Some(_)) => {
                // The stamp was taken before the read: an image replaced since is read again.
                if let (Some(path), Some(stamp)) = (path, stamp) {
                    checked_images().insert(path, stamp);
                }
                Ok(true)
            }
            Ok(None) => {
                let index = IncrementalReasoningIndex::from_graph_view(&core.analysis_snapshot())?;
                persist_index(&owner, &index)?;
                Ok(true)
            }
            // A present-but-invalid authority is never replaced from RAM.
            // Operator repair is required; silently bootstrapping would turn
            // corruption into an apparently valid empty answer.
            Err(error) => Err(error),
        }
    })
    .await
    {
        Ok(initialized) => initialized,
        Err(error) => {
            tracing::warn!(%error, "reasoning projection initialization failed");
            false
        }
    }
}

/// Apply the leased events of one graph as one step: the image is read once, takes every event in
/// the order of the stream, and is published once. Then each event is acknowledged in that order
/// (MEDULLA-INCREMENTAL-VIEWS-R018.7). Answers how many were acknowledged.
#[cfg(feature = "redb")]
async fn process_leases(
    context: &ProjectionContext,
    graph: &str,
    owner: &ImageOwner,
    core: Arc<medulla_graph_core::graph::GraphCore>,
    leases: Vec<MutationOutboxLease>,
) -> usize {
    let (persistence, graph_fname) = (&context.persistence, owner.graph_fname.as_str());
    let Ok(watermark) = persistence
        .read_mutation_projection_cursor(graph_fname, CONSUMER)
        .await
    else {
        return 0;
    };
    // Projection wake-ups contain only domain-separated identities and closed
    // categorical tags. Bind them to the authoritative operation digest before
    // allowing the side index to advance.
    let (mut events, mut invalid) = (Vec::new(), None);
    for lease in leases {
        if !publication::has_ended(context, graph, graph_fname, &core, &lease).await {
            break;
        }
        match resolve_projection_wakeup(persistence, graph_fname, &lease).await {
            Ok((wakeup, changed_rows)) => events.push(LeasedEvent {
                lease,
                wakeup,
                changed_rows,
            }),
            Err(()) => {
                invalid = Some(lease);
                break;
            }
        }
    }
    let mut done = 0;
    if !events.is_empty() {
        let leased = events.len();
        let Some(applied) = apply_and_publish(owner, &core, events, watermark).await else {
            return 0;
        };
        done = acknowledge(context, owner, &core, &applied).await;
        if done < leased {
            return done;
        }
    }
    if let Some(lease) = invalid {
        recovery::reject_invalid(context, owner, core, &lease).await;
    }
    done
}

/// One leased event with what its commit says about it.
#[cfg(feature = "redb")]
struct LeasedEvent {
    lease: MutationOutboxLease,
    wakeup: ReasoningProjectionWakeup,
    changed_rows: Option<Vec<String>>,
}

/// Publish the image that holds `events`, and answer the leases it took. `None` when it took
/// none of them.
#[cfg(feature = "redb")]
async fn apply_and_publish(
    owner: &ImageOwner,
    core: &Arc<medulla_graph_core::graph::GraphCore>,
    events: Vec<LeasedEvent>,
    watermark: Option<MutationProjectionCursor>,
) -> Option<Vec<MutationOutboxLease>> {
    let (image, source) = (owner.clone(), core.clone());
    let published = run_projection_job(move || {
        let applied = apply_events(&image, &source, &events, watermark.as_ref())?;
        let leases = events.into_iter().take(applied.events);
        Ok((leases.map(|event| event.lease).collect::<Vec<_>>(), applied))
    })
    .await;
    let (leases, refused) = match published {
        Ok((leases, applied)) => {
            let metrics = medulla_kernel::metrics::process();
            metrics.epistemic_materializations_staled(applied.newly_stale as u64);
            metrics.set_epistemic_materializations_stale(applied.stale as i64);
            (leases, applied.refused)
        }
        Err(error) => (Vec::new(), Some(error)),
    };
    if let Some(error) = refused {
        tracing::warn!(%error, "reasoning projection lease persistence failed");
        if leases.is_empty() && error.starts_with(STALE_POSITION) {
            // The image holds rows after this one and can never take it. The graph can.
            recovery::rebuild(owner, core.clone()).await;
        }
    }
    (!leases.is_empty()).then_some(leases)
}

/// Acknowledge what the published image holds, in the order of the stream, until one is refused.
///
/// The acknowledgement IS the cursor advance: the kernel marks the delivery
/// row delivered and writes the `(scope, consumer)` watermark in ONE admitted
/// transaction. A crash between the two is not representable, so there is no
/// second call to make and no watermark left to re-read.
#[cfg(feature = "redb")]
async fn acknowledge(
    context: &ProjectionContext,
    owner: &ImageOwner,
    core: &Arc<medulla_graph_core::graph::GraphCore>,
    leases: &[MutationOutboxLease],
) -> usize {
    for (done, lease) in leases.iter().enumerate() {
        // Do not acknowledge later leased rows after an ordering gap
        // (`OUTBOX_ORDER_GAP`) or a lost lease (`STALE_OUTBOX_LEASE`). The lease
        // is deliberately NOT released: `outbox_release` would re-offer the row on
        // the next poll and turn a persistent failure into a hot retry loop. The
        // worker leaves the graph alone until the leases have ended (`pause`).
        let acknowledged = context
            .persistence
            .ack_mutation_outbox(&owner.graph_fname, lease, (context.clock)())
            .await;
        if let Err(error) = acknowledged {
            tracing::warn!(%error, "reasoning projection acknowledgement refused");
            if error.contains(ORDER_GAP) {
                // The image took a row before its predecessors, which come back later.
                recovery::rebuild(owner, core.clone()).await;
            }
            return done;
        }
    }
    leases.len()
}

#[cfg(feature = "redb")]
async fn resolve_projection_wakeup(
    persistence: &Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>,
    graph_fname: &str,
    lease: &MutationOutboxLease,
) -> Result<(ReasoningProjectionWakeup, Option<Vec<String>>), ()> {
    // The durable subscription bounds every claim to exactly one topic, so a
    // foreign topic here is a corrupt ledger rather than a row to skip. The
    // retired path had to filter after claiming and advanced its cursor over
    // whatever it skipped, which is why it needed a "no wake-up" apply at all.
    if lease.record.intent.topic != TOPIC {
        return Err(());
    }
    let record = persistence
        .read_mutation_batch(graph_fname, &lease.record.batch_id)
        .await
        .map_err(|_| ())?
        .filter(|record| record.status == MutationBatchStatus::Committed)
        .ok_or(())?;
    let wakeup: ReasoningProjectionWakeup = medulla_types::msgpack::decode_bounded(
        &lease.record.intent.payload,
        medulla_types::msgpack::MsgpackLimits::new(64 * 1024 * 1024, 1_000_000, 64),
    )
    .map_err(|_| ())?;
    validate_projection_wakeup(&wakeup, &record.batch)?;
    let changed_rows = committed_row_ids(&record);
    let wakeup = committed_events(wakeup, &record.batch.operations)?;
    Ok((wakeup, changed_rows))
}

/// The rows the result of a committed WorkItem operation names. `None` when it names none of
/// them, which a wake-up that needs them answers by invalidating everything.
#[cfg(feature = "redb")]
fn committed_row_ids(
    record: &medulla_protocol_types::mutation_batch::MutationBatchRecord,
) -> Option<Vec<String>> {
    use medulla_protocol_types::protocol::Method;
    use medulla_protocol_types_result_contract::result_contract::coordination::changed_work_item_ids;
    let [operation] = record.batch.operations.as_slice() else {
        return None;
    };
    let result = medulla_types::msgpack::decode_bounded(
        record.result_msgpack.as_deref()?,
        medulla_types::msgpack::MsgpackLimits::new(64 * 1024 * 1024, 1_000_000, 64),
    )
    .ok()?;
    let changes_rows = !matches!(operation.method, Method::UpdateResourceHost { .. });
    changed_work_item_ids(&result, changes_rows).ok()
}

/// A bounded notice past the inline cap names its batch instead of carrying
/// one event per operation: derive the events from the committed operations
/// the digest check above just bound it to (the notice's per-kind counts must
/// match). An inline notice is used as is.
#[cfg(feature = "redb")]
fn committed_events(
    wakeup: ReasoningProjectionWakeup,
    operations: &[medulla_protocol_types::mutation_batch::MutationOperation],
) -> Result<ReasoningProjectionWakeup, ()> {
    if wakeup.event_source == medulla_epistemic::WakeupEventSource::Inline {
        return Ok(wakeup);
    }
    let methods: Vec<_> = operations
        .iter()
        .map(|operation| operation.method.clone())
        .collect();
    wakeup.with_committed_events(&methods).map_err(|_| ())
}

#[cfg(feature = "redb")]
fn validate_projection_wakeup(
    wakeup: &ReasoningProjectionWakeup,
    batch: &medulla_protocol_types::mutation_batch::MutationBatch,
) -> Result<(), ()> {
    if wakeup.validate().is_err() || wakeup.operation_count as usize != batch.operations.len() {
        return Err(());
    }
    // The producer's one encoding: any other form of the same operations never matches.
    let operations =
        medulla_kernel::projection_wakeup::canonical_operations_bytes(&batch.operations)
            .map_err(|_| ())?;
    if hex::encode(Sha256::digest(operations)) != wakeup.operations_sha256 {
        return Err(());
    }
    Ok(())
}

/// What a published image took of a group of events.
#[cfg(feature = "redb")]
#[derive(Debug, Default)]
struct Applied {
    /// How many events it holds: the first ones of the group.
    events: usize,
    newly_stale: usize,
    stale: usize,
    /// Why the event after them was refused.
    refused: Option<String>,
}

/// Take `events` into the image of `owner` in order and publish it once. An event that is refused
/// ends the group; the image is published with the ones before it.
#[cfg(feature = "redb")]
fn apply_events(
    owner: &ImageOwner,
    core: &medulla_graph_core::graph::GraphCore,
    events: &[LeasedEvent],
    watermark: Option<&MutationProjectionCursor>,
) -> Result<Applied, String> {
    if events.is_empty() {
        return Ok(Applied::default());
    }
    let mut index = load_index(owner)?.ok_or_else(|| NOT_PROJECTED.to_string())?;
    require_snapshot_not_behind_watermark(&index, watermark)?;
    let mut newly_stale = 0;
    for (place, event) in events.iter().enumerate() {
        match apply_lease(&mut index, core, event) {
            Ok(delta) => newly_stale += delta.newly_stale.len(),
            // The refused event may have changed a part of the index, so it is read again.
            Err(error) => {
                let mut before = apply_events(owner, core, &events[..place], watermark)?;
                before.refused = Some(error);
                return Ok(before);
            }
        }
    }
    persist_index(owner, &index)?;
    Ok(Applied {
        events: events.len(),
        newly_stale,
        stale: index.stale_materialization_refs().len(),
        refused: None,
    })
}

/// Refuse to advance a snapshot the durable watermark has already passed.
///
/// The healthy order is snapshot-then-acknowledge, so an applied projection is
/// equal to or one event AHEAD of the ledger watermark, and re-applying an exact
/// position is idempotent. The converse -- an applied projection BEHIND the
/// watermark -- says the ledger already recorded events this image does not
/// contain, which no crash window between the two can produce and a restored
/// stale snapshot can. It is the direction that silently loses reasoning state,
/// so it fails closed for operator repair rather than being replayed over.
///
/// An index with no position at all is exempt: that is `initialize_index`'s
/// deliberate full rebuild from the live graph after the image went missing, not
/// a stale image, and it is complete as of a version no watermark can predate.
#[cfg(feature = "redb")]
fn require_snapshot_not_behind_watermark(
    index: &IncrementalReasoningIndex,
    watermark: Option<&MutationProjectionCursor>,
) -> Result<(), String> {
    let (Some(watermark), Some(position)) = (watermark, index.position.as_ref()) else {
        return Ok(());
    };
    let CommittedVersion::Graph { target, .. } = watermark.committed_version else {
        return Err("reasoning projection watermark is not graph-authoritative".to_string());
    };
    if position.source_graph_version < target {
        return Err(
            "reasoning projection snapshot is behind its durable projection cursor".to_string(),
        );
    }
    Ok(())
}

#[cfg(feature = "redb")]
fn apply_lease(
    index: &mut IncrementalReasoningIndex,
    core: &medulla_graph_core::graph::GraphCore,
    event: &LeasedEvent,
) -> Result<IncrementalDelta, String> {
    let lease = &event.lease;
    // Fails closed on any non-`Graph` committed version (`Native` or `None`),
    // matching the original `version_scope != Graph` guard exactly while also
    // extracting the committed image version it authorizes below.
    let CommittedVersion::Graph { target, .. } = lease.record.committed_version else {
        return Err("reasoning projection requires a graph-authoritative event".to_string());
    };
    let position = ProjectionPosition {
        batch_id: lease.record.batch_id.clone(),
        ordinal: lease.record.ordinal,
        // The projection describes the source graph AFTER this commit.
        // Its first valid position is target 1, not the bootstrap source 0.
        source_graph_version: target,
    };
    let changed_rows = event.changed_rows.as_ref().map(|ids| {
        ids.iter()
            .map(|id| (id.clone(), core.get_node_properties(id)))
            .collect()
    });
    let copy = || core.analysis_snapshot();
    let source = CommittedSource::new(&copy).with_changed_rows(changed_rows);
    index.apply_wakeup(position, &event.wakeup, &source)
}

fn snapshot_path(persist_dir: Option<&str>, graph_fname: &str) -> Option<PathBuf> {
    let root = persist_dir.filter(|value| !value.is_empty())?;
    let digest = hex::encode(Sha256::digest(graph_fname.as_bytes()));
    Some(
        Path::new(root)
            .join(medulla_direct_state::durable_directory::REASONING_IMAGES_DIR)
            .join(format!(
                "v{}",
                medulla_epistemic::REASONING_PROJECTION_VERSION
            ))
            .join(format!("{digest}.msgpack")),
    )
}

/// The index of the graph `owner` names. The image of another incarnation counts as none.
fn load_index(owner: &ImageOwner) -> Result<Option<IncrementalReasoningIndex>, String> {
    let image = load_image_with_limits(
        owner.persist_dir.as_deref(),
        &owner.graph_fname,
        medulla_types::msgpack::MsgpackLimits::new(
            MAX_PROJECTION_SNAPSHOT_BYTES as usize,
            MAX_PROJECTION_SNAPSHOT_ITEMS,
            MAX_PROJECTION_SNAPSHOT_DEPTH,
        ),
    )?;
    Ok(image
        .filter(|image| image.graph_incarnation == owner.incarnation)
        .map(|image| image.index))
}

fn remove_projection_snapshot(persist_dir: Option<&str>, graph_fname: &str) -> Result<(), String> {
    let Some(path) = snapshot_path(persist_dir, graph_fname) else {
        return Ok(());
    };
    let Some(file) = open_snapshot_file(persist_dir, &path)? else {
        return Ok(());
    };
    drop(file);
    std::fs::remove_file(&path)
        .map_err(|_| "reasoning projection snapshot could not be retired".to_string())?;
    let parent = path
        .parent()
        .ok_or_else(|| "reasoning projection snapshot path is invalid".to_string())?;
    medulla_direct_state::durable_directory::sync_directory(parent).map_err(|_| {
        "reasoning projection snapshot directory could not be persisted".to_string()
    })?;
    Ok(())
}

fn load_image_with_limits(
    persist_dir: Option<&str>,
    graph_fname: &str,
    limits: medulla_types::msgpack::MsgpackLimits,
) -> Result<Option<Image>, String> {
    let Some(path) = snapshot_path(persist_dir, graph_fname) else {
        return Ok(None);
    };
    let Some(mut file) = open_snapshot_file(persist_dir, &path)? else {
        return Ok(None);
    };
    decode_snapshot_file(&mut file, limits).map(Some)
}

fn open_snapshot_file(
    persist_dir: Option<&str>,
    path: &Path,
) -> Result<Option<std::fs::File>, String> {
    let Some(root) = persist_dir.map(Path::new) else {
        return Ok(None);
    };
    let Some(parent) = path.parent() else {
        return Err("reasoning projection snapshot is unavailable".to_string());
    };
    for directory in [root, parent] {
        match std::fs::symlink_metadata(directory) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                return Err("reasoning projection snapshot is unavailable".to_string());
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("reasoning projection snapshot is unavailable".to_string()),
        }
    }
    open_regular_snapshot(path)
}

fn open_regular_snapshot(path: &Path) -> Result<Option<std::fs::File>, String> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("reasoning projection snapshot is unavailable".to_string()),
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("reasoning projection snapshot is unavailable".to_string());
    }
    match std::fs::File::open(path) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("reasoning projection snapshot is unavailable".to_string()),
    }
}

fn decode_snapshot_file(
    file: &mut std::fs::File,
    limits: medulla_types::msgpack::MsgpackLimits,
) -> Result<Image, String> {
    if file
        .metadata()
        .map_err(|_| "reasoning projection snapshot is unavailable".to_string())?
        .len()
        > limits.max_bytes as u64
    {
        return Err("reasoning projection snapshot exceeds its size limit".to_string());
    }
    let mut bytes = Vec::new();
    std::io::Read::by_ref(&mut *file)
        .take((limits.max_bytes as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| "reasoning projection snapshot is unavailable".to_string())?;
    if bytes.len() > limits.max_bytes {
        return Err("reasoning projection snapshot exceeds its size limit".to_string());
    }
    let image: Image = medulla_types::msgpack::decode_bounded(&bytes, limits)
        .map_err(|_| "reasoning projection snapshot is invalid".to_string())?;
    image.index.validate()?;
    Ok(image)
}

/// The worker that follows the commits has not projected this graph yet.
pub const NOT_PROJECTED: &str =
    "ENGINE_UNAVAILABLE: the reasoning projection of this graph is not initialized yet; retry";

/// Read the durable reasoning authority for one graph. Missing and corrupt images
/// are distinct hard errors; served queries never manufacture an empty projection.
pub async fn read_index(owner: ImageOwner) -> Result<IncrementalReasoningIndex, String> {
    run_projection_job(move || load_index(&owner)?.ok_or_else(|| NOT_PROJECTED.to_string())).await
}

pub async fn materialization_status(
    owner: ImageOwner,
    node_id: &str,
) -> Result<
    (
        Option<medulla_types::materialization_status_machine::MaterializationStatus>,
        u64,
    ),
    String,
> {
    let index = read_index(owner).await?;
    let source_graph_version = index
        .position
        .as_ref()
        .map_or(0, |position| position.source_graph_version);
    Ok((index.status_of(node_id), source_graph_version))
}

pub async fn stale_materializations(owner: ImageOwner) -> Result<(Vec<String>, u64), String> {
    let index = read_index(owner).await?;
    let source_graph_version = index
        .position
        .as_ref()
        .map_or(0, |position| position.source_graph_version);
    Ok((index.stale_materialization_refs(), source_graph_version))
}

/// Fenced recompute/writeback against the exact durable projection watermark.
/// Provenance comes only from the authoritative graph post-image, never request
/// fields. The updated projection is fsync'd before its result is returned.
pub async fn recompute_materialization(
    owner: ImageOwner,
    view: medulla_graph_core::graph::GraphView,
    authoritative_graph_version: u64,
    node_id: &str,
    expected_source_graph_version: u64,
) -> Result<(medulla_epistemic::ProjectedMaterialization, u64), String> {
    if authoritative_graph_version != expected_source_graph_version {
        return Err("STALE_RECOMPUTE_FENCE: authoritative graph version changed".to_string());
    }
    let node_id = node_id.to_string();
    let (materialization, fence_epoch, stale_count) = run_projection_job(move || {
        let mut index = load_index(&owner)?.ok_or_else(|| NOT_PROJECTED.to_string())?;
        let fence_epoch = index.claim_recompute(&node_id, expected_source_graph_version)?;
        let provenance = resolve_materialization_provenance(&view, &node_id);
        let materialization = index.complete_recompute(
            &node_id,
            expected_source_graph_version,
            fence_epoch,
            provenance,
        )?;
        persist_index(&owner, &index)?;
        Ok((
            materialization,
            fence_epoch,
            index.stale_materialization_refs().len(),
        ))
    })
    .await?;
    medulla_kernel::metrics::process().set_epistemic_materializations_stale(stale_count as i64);
    Ok((materialization, fence_epoch))
}

fn resolve_materialization_provenance(
    view: &medulla_graph_core::graph::GraphView,
    node_id: &str,
) -> Option<(std::collections::BTreeSet<String>, Option<String>)> {
    let properties = view.node_properties.get(node_id)?;
    // Yield EVERY parallel entry per outgoing pair (mirrors
    // `medulla_epistemic::incremental::register_from_graph_view`): `resolve_provenance`
    // itself filters by each entry's `relationship`, so narrowing to
    // `versions.last()` here would silently drop a `DERIVED_FROM`/`GENERATED_BY`
    // edge shadowed by a later, different-relationship edge to the same target
    // (see the read/write model note on `GraphCore::edge_properties`).
    let mut outgoing = Vec::new();
    for ((source, target), versions) in &view.edge_properties {
        if source != node_id {
            continue;
        }
        for edge_properties in versions {
            outgoing.push((target.clone(), edge_properties.as_slice()));
        }
    }
    Some(medulla_epistemic::resolve_provenance(
        Some(properties.as_slice()),
        outgoing,
    ))
}

fn encode_index_bounded<W: Write + ?Sized>(
    writer: &mut W,
    image: &ImageRef<'_>,
    max_bytes: u64,
) -> Result<u64, String> {
    let mut writer = BoundedSnapshotWriter::new(writer, max_bytes);
    let encoded = rmp_serde::encode::write_named(&mut writer, image);
    if writer.limit_exceeded {
        return Err(PROJECTION_SNAPSHOT_SIZE_LIMIT_ERROR.to_string());
    }
    encoded.map_err(|_| "reasoning projection snapshot could not be encoded".to_string())?;
    writer
        .flush()
        .map_err(|_| "reasoning projection snapshot could not be persisted".to_string())?;
    Ok(writer.written)
}

fn persist_index(owner: &ImageOwner, index: &IncrementalReasoningIndex) -> Result<(), String> {
    persist_snapshot(owner, index, MAX_PROJECTION_SNAPSHOT_BYTES)
}

fn persist_snapshot(
    owner: &ImageOwner,
    index: &IncrementalReasoningIndex,
    max_bytes: u64,
) -> Result<(), String> {
    index.validate()?;
    let persist_dir = owner.persist_dir.as_deref();
    let Some(path) = snapshot_path(persist_dir, &owner.graph_fname) else {
        return Err(
            "reasoning projection requires a configured durable persistence directory".to_string(),
        );
    };
    let root = Path::new(persist_dir.ok_or_else(|| {
        "reasoning projection requires a configured durable persistence directory".to_string()
    })?);
    let parent = path
        .parent()
        .ok_or_else(|| "reasoning projection snapshot path is invalid".to_string())?;
    prepare_snapshot_directory(root, parent)?;
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err("reasoning projection snapshot is unavailable".to_string());
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err("reasoning projection snapshot is unavailable".to_string()),
    }
    let temporary = path.with_extension("msgpack.tmp");
    let file = create_temporary_snapshot(&temporary)?;
    let image = ImageRef {
        graph_incarnation: owner.incarnation.as_deref(),
        index,
    };
    write_and_publish_snapshot(file, &temporary, &path, parent, &image, max_bytes)
}

fn prepare_snapshot_directory(root: &Path, parent: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(root) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err("reasoning projection snapshot directory is unavailable".to_string());
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(root).map_err(|_| {
                "reasoning projection snapshot directory is unavailable".to_string()
            })?;
        }
        Err(_) => {
            return Err("reasoning projection snapshot directory is unavailable".to_string());
        }
    }
    std::fs::create_dir_all(parent)
        .map_err(|_| "reasoning projection snapshot directory is unavailable".to_string())?;
    // The versioned directory sits under `reasoning-projections`; both are checked, so an
    // image of an older version is never read and neither level can be a link.
    let projections = parent.parent().unwrap_or(parent);
    for directory in [root, projections, parent] {
        let metadata = std::fs::symlink_metadata(directory)
            .map_err(|_| "reasoning projection snapshot directory is unavailable".to_string())?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err("reasoning projection snapshot directory is unavailable".to_string());
        }
    }
    Ok(())
}

fn create_temporary_snapshot(temporary: &Path) -> Result<std::fs::File, String> {
    match std::fs::symlink_metadata(temporary) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err("reasoning projection temporary snapshot is unavailable".to_string());
        }
        Ok(_) => std::fs::remove_file(temporary)
            .map_err(|_| "reasoning projection temporary snapshot is unavailable".to_string())?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => {
            return Err("reasoning projection temporary snapshot is unavailable".to_string());
        }
    }
    std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(temporary)
        .map_err(|_| "reasoning projection temporary snapshot is unavailable".to_string())
}

fn write_and_publish_snapshot(
    mut file: std::fs::File,
    temporary: &Path,
    path: &Path,
    parent: &Path,
    image: &ImageRef<'_>,
    max_bytes: u64,
) -> Result<(), String> {
    // The encoder writes every value on its own.
    let mut buffered = std::io::BufWriter::new(&mut file);
    let encoded = encode_index_bounded(&mut buffered, image, max_bytes);
    drop(buffered);
    if let Err(error) = encoded {
        drop(file);
        cleanup_temporary_snapshot(temporary)?;
        return Err(error);
    }
    if file.sync_all().is_err() {
        drop(file);
        cleanup_temporary_snapshot(temporary)?;
        return Err("reasoning projection snapshot could not be persisted".to_string());
    }
    // Close the writable handle before replacement, which Windows requires.
    drop(file);
    if replace_snapshot(temporary, path).is_err() {
        cleanup_temporary_snapshot(temporary)?;
        return Err("reasoning projection snapshot could not be published".to_string());
    }
    medulla_direct_state::durable_directory::sync_directory(parent).map_err(|_| {
        "reasoning projection snapshot directory could not be persisted".to_string()
    })?;
    Ok(())
}

/// Rollback cleanup used only after a failed temporary-image transaction.
/// Never follows or removes a symlink an external actor may have swapped in.
fn cleanup_temporary_snapshot(temporary: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(temporary) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {
            std::fs::remove_file(temporary).map_err(|_| {
                "reasoning projection temporary snapshot could not be cleaned".to_string()
            })
        }
        Ok(_) => Err("reasoning projection temporary snapshot could not be cleaned".to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("reasoning projection temporary snapshot could not be cleaned".to_string()),
    }
}

#[cfg(not(windows))]
fn replace_snapshot(temporary: &Path, path: &Path) -> std::io::Result<()> {
    std::fs::rename(temporary, path)
}

// Win32 atomic-replace FFI. This is the C-FFI exception the repo's
// `#![deny(unsafe_code)]` (src/lib.rs) permits only via a scoped `#[allow]` plus a
// soundness note, exactly as `server/dds.rs` and `medulla-compute/src/ast/parser.rs` do;
// it is gated to `#[cfg(windows)]`, not a blanket crate-level allow.
//
// Soundness: both calls take pointers into `Vec<u16>` buffers (`target`,
// `replacement`) that are live for the whole call and NUL-terminated by `wide()`,
// which also rejects interior NULs so the OS cannot read past the terminator. The
// remaining arguments are null, which both APIs document as valid (no backup file,
// no reserved data). Neither call retains a pointer after returning, and both
// report failure through the return value, read via `last_os_error()` before any
// further FFI call can overwrite it. No Rust aliasing invariant is involved.
//
// The `unsafe` is unavoidable rather than a convenience: `std::fs::rename` maps to
// `MoveFileExW` WITHOUT `MOVEFILE_WRITE_THROUGH`, so it cannot provide the durable
// same-volume swap this snapshot publication depends on.
#[cfg(windows)]
#[allow(unsafe_code)]
fn replace_snapshot(temporary: &Path, path: &Path) -> std::io::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    #[link(name = "Kernel32")]
    extern "system" {
        fn ReplaceFileW(
            replaced_file_name: *const u16,
            replacement_file_name: *const u16,
            backup_file_name: *const u16,
            replace_flags: u32,
            exclude: *mut c_void,
            reserved: *mut c_void,
        ) -> i32;
        fn MoveFileExW(
            existing_file_name: *const u16,
            new_file_name: *const u16,
            flags: u32,
        ) -> i32;
    }

    const REPLACEFILE_WRITE_THROUGH: u32 = 0x0000_0001;
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x0000_0001;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x0000_0008;

    fn wide(path: &Path) -> std::io::Result<Vec<u16>> {
        let mut value = path.as_os_str().encode_wide().collect::<Vec<_>>();
        if value.contains(&0) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "snapshot path contains NUL",
            ));
        }
        value.push(0);
        Ok(value)
    }

    let target = wide(path)?;
    let replacement = wide(temporary)?;
    if path.exists() {
        // ReplaceFileW swaps same-volume files without a delete-then-rename gap.
        // Failure leaves the original target intact, which is the rollback contract.
        let replaced = unsafe {
            ReplaceFileW(
                target.as_ptr(),
                replacement.as_ptr(),
                ptr::null(),
                REPLACEFILE_WRITE_THROUGH,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if replaced != 0 {
            return Ok(());
        }
        return Err(std::io::Error::last_os_error());
    }

    // Initial publication has no target to replace. MOVEFILE_WRITE_THROUGH makes
    // the same-directory rename durable; REPLACE_EXISTING closes the existence race
    // without creating a delete gap.
    let moved = unsafe {
        MoveFileExW(
            replacement.as_ptr(),
            target.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if moved == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(feature = "redb")]
fn current_time_ms() -> u64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_millis() as u64,
        Err(_) => 0,
    }
}

mod image;
#[cfg(feature = "redb")]
mod pause;
#[cfg(feature = "redb")]
mod publication;
#[cfg(feature = "redb")]
mod recovery;

#[cfg(test)]
mod tests {
    #[cfg(feature = "redb")]
    mod one_pass;
    #[cfg(feature = "redb")]
    mod publication;
    #[cfg(feature = "redb")]
    mod sweep_clock;
    #[cfg(feature = "redb")]
    mod whose_image;

    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Condvar, Mutex as StdMutex};

    use medulla_protocol_types::protocol::Method;
    use medulla_types::materialization_status_machine::MaterializationStatus;

    #[cfg(feature = "redb")]
    use medulla_server_api::api::persistence::PersistenceBackend;

    use super::*;

    /// `core` as the graph the registry holds under `name`, before its first commit.
    #[cfg(feature = "redb")]
    fn held(name: &str, core: &Arc<medulla_graph_core::graph::GraphCore>) -> GraphHandle {
        let mut registry = medulla_core::registry::GraphRegistry::new();
        let kind = medulla_protocol_types_result_contract::support_04::GraphType::Agent;
        registry.create_graph(name, kind, None).unwrap();
        let mut held = registry.handle(name).unwrap();
        held.core = core.clone();
        held
    }

    /// The image of a graph the catalog does not know, and any image as it lies on the disk.
    fn owner(root: Option<&str>, graph: &str) -> ImageOwner {
        ImageOwner::of(None, root, graph).unwrap()
    }

    fn persist_index(
        root: Option<&str>,
        graph: &str,
        index: &IncrementalReasoningIndex,
    ) -> Result<(), String> {
        super::persist_index(&owner(root, graph), index)
    }

    async fn read_index(
        root: Option<&str>,
        graph: &str,
    ) -> Result<IncrementalReasoningIndex, String> {
        let fname = medulla_kernel::persist::sanitize(graph);
        let limits = medulla_types::msgpack::MsgpackLimits::new(1 << 20, 1 << 16, 64);
        load_image_with_limits(root, &fname, limits)?
            .map(|image| image.index)
            .ok_or_else(|| NOT_PROJECTED.to_string())
    }

    fn test_root() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "medulla-reasoning-projection-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    /// A fresh test root and a one-shard durable backend opened on it.
    #[cfg(feature = "redb")]
    fn shard_backend(
        label: &str,
    ) -> (
        PathBuf,
        String,
        Arc<medulla_persistence::redb_backend::RedbBackend>,
    ) {
        let root = test_root();
        let root_str = root.to_string_lossy().to_string();
        let backend = Arc::new(
            medulla_persistence::redb_backend::RedbBackend::open_with_shards(
                root_str.clone(),
                256,
                1,
            )
            .expect(label),
        );
        (root, root_str, backend)
    }

    fn derived_properties() -> Vec<u8> {
        rmp_serde::to_vec_named(&serde_json::json!({
            "invalidation_deps": ["base"],
            "generating_activity": "model",
        }))
        .unwrap()
    }

    fn stale_index() -> IncrementalReasoningIndex {
        let mut index = IncrementalReasoningIndex::default();
        index
            .apply_batch(
                ProjectionPosition {
                    batch_id: "create".to_string(),
                    ordinal: 0,
                    source_graph_version: 1,
                },
                &[Method::AddNode {
                    node_id: "derived".to_string(),
                    properties_msgpack: derived_properties(),
                }],
            )
            .unwrap();
        index
            .apply_batch(
                ProjectionPosition {
                    batch_id: "invalidate".to_string(),
                    ordinal: 0,
                    source_graph_version: 2,
                },
                &[Method::CompareAndSetNodeFields {
                    node_id: "base".to_string(),
                    conditions_msgpack: rmp_serde::to_vec_named(&serde_json::json!({})).unwrap(),
                    updates_msgpack: rmp_serde::to_vec_named(&serde_json::json!({})).unwrap(),
                }],
            )
            .unwrap();
        index
    }

    #[tokio::test(flavor = "current_thread")]
    async fn cancelled_waiter_cannot_release_an_inflight_persistence_job() {
        let release = Arc::new((StdMutex::new(false), Condvar::new()));
        let release_job = release.clone();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let first = tokio::spawn(run_projection_job(move || {
            started_tx
                .send(())
                .map_err(|_| "test start receiver is unavailable".to_string())?;
            let (lock, ready) = &*release_job;
            let mut released = lock
                .lock()
                .map_err(|_| "test release lock is unavailable".to_string())?;
            while !*released {
                released = ready
                    .wait(released)
                    .map_err(|_| "test release lock is unavailable".to_string())?;
            }
            Ok(())
        }));
        started_rx.await.unwrap();

        first.abort();
        assert!(projection_write_lock().try_lock().is_err());

        let (acquired_tx, acquired_rx) = tokio::sync::oneshot::channel();
        let second = tokio::spawn(run_projection_job(move || {
            acquired_tx
                .send(())
                .map_err(|_| "test acquisition receiver is unavailable".to_string())?;
            Ok(())
        }));

        let (lock, ready) = &*release;
        *lock.lock().unwrap() = true;
        ready.notify_one();
        acquired_rx.await.unwrap();
        second.await.unwrap().unwrap();
    }

    #[tokio::test(flavor = "current_thread")]
    async fn durable_reader_fails_closed_for_missing_and_corrupt_projection() {
        let root = test_root();
        let root_str = root.to_string_lossy();
        assert!(read_index(Some(&root_str), "graph")
            .await
            .unwrap_err()
            .contains("not initialized"));

        let path = snapshot_path(Some(&root_str), "graph").unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"not-a-projection").unwrap();
        assert!(read_index(Some(&root_str), "graph")
            .await
            .unwrap_err()
            .contains("invalid"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn durable_snapshot_replaces_an_existing_image() {
        let root = test_root();
        let root_str = root.to_string_lossy();
        let initial = stale_index();
        persist_index(Some(&root_str), "graph", &initial).unwrap();

        let mut replacement = stale_index();
        replacement
            .apply_batch(
                ProjectionPosition {
                    batch_id: "replacement".to_string(),
                    ordinal: 0,
                    source_graph_version: 3,
                },
                &[],
            )
            .unwrap();
        persist_index(Some(&root_str), "graph", &replacement).unwrap();

        let restored = read_index(Some(&root_str), "graph").await.unwrap();
        assert_eq!(restored, replacement);
        assert_eq!(
            restored
                .position
                .as_ref()
                .map(|position| position.source_graph_version),
            Some(3)
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// MEDULLA-FEDERATED-QUERY-R004: a sweep reads an image once and again only when it is
    /// another file; a damaged or missing one is then refused or built as on the first sweep.
    #[cfg(feature = "redb")]
    #[tokio::test(flavor = "current_thread")]
    async fn a_sweep_reads_an_unchanged_image_once() {
        let root = test_root();
        let root_str = root.to_string_lossy().to_string();
        // The graph stands at the version the image was made for.
        let empty = medulla_graph_core::graph::GraphCore::new().snapshot();
        let core = medulla_graph_core::graph::GraphCore::from_snapshot(empty, 2).unwrap();
        let core = Arc::new(core);
        let sweep = || initialize_index(owner(Some(&root_str), "graph"), core.clone());
        persist_index(Some(&root_str), "graph", &stale_index()).unwrap();
        assert!(sweep().await);

        // The same file by every mark of a file, with content no read would accept.
        let path = snapshot_path(Some(&root_str), "graph").unwrap();
        let metadata = std::fs::metadata(&path).unwrap();
        let damage = |bytes: Vec<u8>| {
            use std::io::Write as _;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(&path)
                .unwrap();
            file.write_all(&bytes).unwrap();
            file.set_modified(metadata.modified().unwrap()).unwrap();
        };
        let length = usize::try_from(metadata.len()).unwrap();
        damage(vec![0xc1; length]);
        assert!(sweep().await, "an unchanged file is not read again");

        damage(vec![0xc1; length + 1]);
        assert!(!sweep().await, "a changed file is read and refused");

        std::fs::remove_file(&path).unwrap();
        assert!(sweep().await, "a missing image is built from the graph");
        assert!(load_index(&owner(Some(&root_str), "graph"))
            .unwrap()
            .is_some());
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn interrupted_temporary_image_is_recovered_on_restart() {
        let root = test_root();
        let root_str = root.to_string_lossy().to_string();
        let initial = stale_index();
        persist_index(Some(&root_str), "graph", &initial).unwrap();
        let temporary = snapshot_path(Some(&root_str), "graph")
            .unwrap()
            .with_extension("msgpack.tmp");
        std::fs::write(&temporary, b"interrupted-publication").unwrap();

        let mut replacement = stale_index();
        replacement
            .apply_batch(
                ProjectionPosition {
                    batch_id: "restart".to_string(),
                    ordinal: 0,
                    source_graph_version: 3,
                },
                &[],
            )
            .unwrap();
        let persist_root = root_str.clone();
        let expected = replacement.clone();
        run_projection_job(move || persist_index(Some(&persist_root), "graph", &replacement))
            .await
            .unwrap();

        assert_eq!(
            read_index(Some(&root_str), "graph").await.unwrap(),
            expected
        );
        assert!(!temporary.exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn snapshot_and_temporary_symlinks_fail_closed_without_touching_targets() {
        use std::os::unix::fs::symlink;

        let root = test_root();
        let root_str = root.to_string_lossy().to_string();
        let outside = root.with_extension("outside");
        std::fs::write(&outside, b"outside-sentinel").unwrap();
        let path = snapshot_path(Some(&root_str), "graph").unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        symlink(&outside, &path).unwrap();

        let error = read_index(Some(&root_str), "graph").await.unwrap_err();
        assert_eq!(error, "reasoning projection snapshot is unavailable");
        assert!(!error.contains(&root_str));
        assert_eq!(std::fs::read(&outside).unwrap(), b"outside-sentinel");

        std::fs::remove_file(&path).unwrap();
        persist_index(Some(&root_str), "graph", &stale_index()).unwrap();
        let temporary = path.with_extension("msgpack.tmp");
        symlink(&outside, &temporary).unwrap();
        let core = medulla_graph_core::graph::GraphCore::new();
        core.add_node("derived".to_string(), derived_properties());
        let error = recompute_materialization(
            owner(Some(&root_str), "graph"),
            core.analysis_snapshot(),
            2,
            "derived",
            2,
        )
        .await
        .unwrap_err();
        assert_eq!(
            error,
            "reasoning projection temporary snapshot is unavailable"
        );
        assert!(!error.contains(&root_str));
        assert_eq!(std::fs::read(&outside).unwrap(), b"outside-sentinel");
        assert_eq!(
            read_index(Some(&root_str), "graph").await.unwrap(),
            stale_index()
        );

        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_file(outside);

        let linked_root = test_root();
        let linked_root_str = linked_root.to_string_lossy().to_string();
        let linked_outside = linked_root.with_extension("outside-directory");
        std::fs::create_dir_all(&linked_outside).unwrap();
        symlink(&linked_outside, &linked_root).unwrap();
        let error = run_projection_job(move || {
            persist_index(Some(&linked_root_str), "graph", &stale_index())
        })
        .await
        .unwrap_err();
        assert_eq!(
            error,
            "reasoning projection snapshot directory is unavailable"
        );
        assert!(!linked_outside.join("reasoning-projections").exists());
        std::fs::remove_file(linked_root).unwrap();
        let _ = std::fs::remove_dir_all(linked_outside);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn bounded_snapshot_encoding_never_crosses_cap_or_replaces_prior_image() {
        #[derive(Default)]
        struct CountingWriter {
            written: u64,
        }

        impl std::io::Write for CountingWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.written += buf.len() as u64;
                Ok(buf.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        const TEST_CAP: u64 = 32;
        let initial = stale_index();
        let mut sink = CountingWriter::default();
        let error = encode_index_bounded(
            &mut sink,
            &ImageRef {
                graph_incarnation: None,
                index: &initial,
            },
            TEST_CAP,
        )
        .unwrap_err();
        assert!(error.contains("size limit"));
        assert!(sink.written <= TEST_CAP);

        let root = test_root();
        let root_str = root.to_string_lossy();
        persist_index(Some(&root_str), "graph", &initial).unwrap();

        let mut replacement = stale_index();
        replacement
            .apply_batch(
                ProjectionPosition {
                    batch_id: "replacement".to_string(),
                    ordinal: 0,
                    source_graph_version: 3,
                },
                &[],
            )
            .unwrap();
        let persist_root = root_str.to_string();
        let error = run_projection_job(move || {
            persist_snapshot(&owner(Some(&persist_root), "graph"), &replacement, TEST_CAP)
        })
        .await
        .unwrap_err();
        assert!(error.contains("size limit"));
        assert_eq!(read_index(Some(&root_str), "graph").await.unwrap(), initial);
        assert!(!snapshot_path(Some(&root_str), "graph")
            .unwrap()
            .with_extension("msgpack.tmp")
            .exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn durable_reader_rejects_an_oversized_file_before_reading_it() {
        let root = test_root();
        let root_str = root.to_string_lossy();
        let path = snapshot_path(Some(&root_str), "graph").unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, [0_u8; 5]).unwrap();

        let error = load_image_with_limits(
            Some(&root_str),
            "graph",
            medulla_types::msgpack::MsgpackLimits::new(4, 4, 4),
        )
        .unwrap_err();
        assert!(error.contains("size limit"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn durable_reader_rejects_a_declared_allocation_bomb() {
        let root = test_root();
        let root_str = root.to_string_lossy();
        let path = snapshot_path(Some(&root_str), "graph").unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // MessagePack array32 claiming 2^32-1 items with no body. Structural
        // preflight rejects the declaration before serde can reserve a vector.
        std::fs::write(path, [0xdd, 0xff, 0xff, 0xff, 0xff]).unwrap();

        assert!(read_index(Some(&root_str), "graph")
            .await
            .unwrap_err()
            .contains("invalid"));
        let _ = std::fs::remove_dir_all(root);
    }

    /// The projection cursor is no longer a watermark this worker re-reads after
    /// acknowledging -- the acknowledgement returns it -- so the one thing the
    /// pre-read still decides is whether the on-disk image may be advanced at
    /// all. Shape only: which positions are behind, not any queue threshold.
    #[cfg(feature = "redb")]
    #[test]
    fn an_image_behind_its_durable_cursor_refuses_to_advance() {
        fn watermark(target: u64) -> MutationProjectionCursor {
            MutationProjectionCursor {
                schema_version: medulla_mutation_types::mutation_scope::MUTATION_BATCH_VERSION,
                projection: CONSUMER.to_string(),
                identity:
                    medulla_mutation_types::mutation_scope::MutationScopeIdentity::fixed_graph(
                        "graph-shard",
                        "graph",
                        "incarnation",
                    )
                    .unwrap(),
                batch_id: "acked".to_string(),
                outbox_ordinal: 0,
                committed_version: CommittedVersion::Graph {
                    source: target - 1,
                    target,
                },
                advanced_at_ms: 1,
            }
        }

        // `stale_index` last applied source version 2.
        let index = stale_index();
        assert!(require_snapshot_not_behind_watermark(&index, None).is_ok());
        assert!(require_snapshot_not_behind_watermark(&index, Some(&watermark(2))).is_ok());
        assert!(require_snapshot_not_behind_watermark(&index, Some(&watermark(1))).is_ok());
        let error = require_snapshot_not_behind_watermark(&index, Some(&watermark(3))).unwrap_err();
        assert!(error.contains("behind its durable projection cursor"));

        // A rebuilt-from-graph image carries no position: it is a deliberate
        // full rebuild, not a stale image, so no watermark can be ahead of it.
        let rebuilt = IncrementalReasoningIndex::default();
        assert!(rebuilt.position.is_none());
        assert!(require_snapshot_not_behind_watermark(&rebuilt, Some(&watermark(3))).is_ok());

        // A non-graph watermark is refused for the same reason `apply_lease`
        // refuses a non-graph event: there is no graph version to compare.
        let mut native = watermark(3);
        native.committed_version = CommittedVersion::Native {
            source: 3,
            target: 4,
        };
        assert!(require_snapshot_not_behind_watermark(&index, Some(&native))
            .unwrap_err()
            .contains("not graph-authoritative"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn recompute_is_version_fenced_and_durable() {
        let root = test_root();
        let root_str = root.to_string_lossy();
        persist_index(Some(&root_str), "graph", &stale_index()).unwrap();

        let core = medulla_graph_core::graph::GraphCore::new();
        core.add_node("derived".to_string(), derived_properties());
        let view = core.analysis_snapshot();

        let mismatch = recompute_materialization(
            owner(Some(&root_str), "graph"),
            view.clone(),
            3,
            "derived",
            2,
        )
        .await
        .unwrap_err();
        assert!(mismatch.contains("authoritative graph version changed"));

        let (materialization, fence_epoch) =
            recompute_materialization(owner(Some(&root_str), "graph"), view, 2, "derived", 2)
                .await
                .unwrap();
        assert_eq!(materialization.status, MaterializationStatus::Fresh);
        assert_eq!(fence_epoch, 1);
        assert_eq!(
            read_index(Some(&root_str), "graph")
                .await
                .unwrap()
                .status_of("derived"),
            Some(MaterializationStatus::Fresh)
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(feature = "redb")]
    struct DeferredProjectionBackend {
        claim_calls: AtomicU64,
        ack_calls: AtomicU64,
        deferred_reason: StdMutex<Option<medulla_transaction::OutboxDeferral>>,
    }

    #[cfg(feature = "redb")]
    impl DeferredProjectionBackend {
        pub fn new() -> Self {
            Self {
                claim_calls: AtomicU64::new(0),
                ack_calls: AtomicU64::new(0),
                deferred_reason: StdMutex::new(None),
            }
        }
    }

    #[cfg(feature = "redb")]
    #[async_trait::async_trait]
    impl medulla_server_api::api::persistence::PersistenceBackend for DeferredProjectionBackend {
        async fn load_all(
            &self,
            _state: &Arc<RwLock<medulla_server_api::state::ServerState>>,
        ) -> Result<usize, String> {
            Ok(0)
        }

        async fn record_durable(&self, _graph_fname: &str, _method: &Method) -> Result<(), String> {
            Ok(())
        }

        async fn subscribe_mutation_outbox(
            &self,
            _graph_fname: &str,
            _consumer: &str,
            _topic: &str,
        ) -> Result<(), String> {
            Ok(())
        }

        async fn claim_mutation_outbox(
            &self,
            _graph_fname: &str,
            _consumer: &str,
            _budget: &mut medulla_transaction::OutboxClaimBudget,
        ) -> Result<medulla_transaction::OutboxClaimOutcome, String> {
            self.claim_calls.fetch_add(1, Ordering::Relaxed);
            *self.deferred_reason.lock().unwrap() =
                Some(medulla_transaction::OutboxDeferral::BudgetSpent);
            Ok(medulla_transaction::OutboxClaimOutcome {
                claims: Vec::new(),
                deferred: Some(medulla_transaction::OutboxDeferral::BudgetSpent),
                more_available: true,
                dead_lettered: Vec::new(),
            })
        }

        async fn ack_mutation_outbox(
            &self,
            _graph_fname: &str,
            _lease: &medulla_mutation_types::mutation_scope::MutationOutboxLease,
            _now_ms: u64,
        ) -> Result<medulla_mutation_types::mutation_scope::MutationProjectionCursor, String>
        {
            self.ack_calls.fetch_add(1, Ordering::Relaxed);
            Err("deferred projection must not acknowledge a lease".to_string())
        }

        fn shutdown(&self) {}
    }

    #[cfg(feature = "redb")]
    #[tokio::test(flavor = "current_thread")]
    async fn process_graph_treats_budget_deferred_as_no_progress_without_ack() {
        let root = test_root();
        let root_str = root.to_string_lossy().to_string();
        let graph = format!("deferred-budget-{}", std::process::id());
        let backend = Arc::new(DeferredProjectionBackend::new());
        let persistence: Arc<dyn medulla_server_api::api::persistence::PersistenceBackend> =
            backend.clone();
        let core = Arc::new(medulla_graph_core::graph::GraphCore::new());
        let context = ProjectionContext {
            persistence,
            persist_dir: Some(root_str.clone()),
            graphs: vec![held(&graph, &core)],
            clock: current_time_ms,
        };
        let mut budget =
            medulla_transaction::OutboxClaimBudget::new(CLAIM_SWEEP_LIMIT, CLAIM_LEASE_MS, 1)
                .unwrap();

        assert!(!process_graph(&context, &held(&graph, &core), &mut budget).await);
        assert_eq!(backend.claim_calls.load(Ordering::Relaxed), 1);
        assert_eq!(backend.ack_calls.load(Ordering::Relaxed), 0);
        assert_eq!(
            *backend.deferred_reason.lock().unwrap(),
            Some(medulla_transaction::OutboxDeferral::BudgetSpent)
        );
        assert!(load_index(&owner(Some(&root_str), &graph))
            .unwrap()
            .is_some());
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(feature = "redb")]
    struct DeadLetteredProjectionBackend {
        claim_calls: AtomicU64,
    }

    #[cfg(feature = "redb")]
    impl DeadLetteredProjectionBackend {
        pub fn new() -> Self {
            Self {
                claim_calls: AtomicU64::new(0),
            }
        }
    }

    #[cfg(feature = "redb")]
    #[async_trait::async_trait]
    impl medulla_server_api::api::persistence::PersistenceBackend for DeadLetteredProjectionBackend {
        async fn load_all(
            &self,
            _state: &Arc<RwLock<medulla_server_api::state::ServerState>>,
        ) -> Result<usize, String> {
            Ok(0)
        }

        async fn record_durable(&self, _graph_fname: &str, _method: &Method) -> Result<(), String> {
            Ok(())
        }

        async fn subscribe_mutation_outbox(
            &self,
            _graph_fname: &str,
            _consumer: &str,
            _topic: &str,
        ) -> Result<(), String> {
            Ok(())
        }

        async fn claim_mutation_outbox(
            &self,
            _graph_fname: &str,
            _consumer: &str,
            _budget: &mut medulla_transaction::OutboxClaimBudget,
        ) -> Result<medulla_transaction::OutboxClaimOutcome, String> {
            self.claim_calls.fetch_add(1, Ordering::Relaxed);
            // This claim's lease retry bound was exhausted on a row ahead of
            // anything it returned: the kernel dead-lettered it, so the
            // projection's position silently skipped a mutation it never
            // applied.
            Ok(medulla_transaction::OutboxClaimOutcome {
                claims: Vec::new(),
                deferred: None,
                more_available: false,
                dead_lettered: vec![medulla_transaction::OutboxPosition {
                    sequence: 1,
                    created_at_ms: 1,
                    batch_id: "dead-lettered-batch".to_string(),
                    ordinal: 0,
                }],
            })
        }

        async fn ack_mutation_outbox(
            &self,
            _graph_fname: &str,
            _lease: &medulla_mutation_types::mutation_scope::MutationOutboxLease,
            _now_ms: u64,
        ) -> Result<medulla_mutation_types::mutation_scope::MutationProjectionCursor, String>
        {
            Err("a dead-lettered claim must not acknowledge a lease".to_string())
        }

        fn shutdown(&self) {}
    }

    /// spec: MEDULLA-FEDERATED-QUERY-R004
    ///
    /// A claim that dead-letters a row ahead of the leases it returned means
    /// the projection silently skipped applying that mutation. The projection
    /// must not keep serving reads from its now-wrong incremental position;
    /// it must rebuild fully from the live graph before anything reads it
    /// again -- discarding the stale image's position and its content, not
    /// patching around the gap.
    #[cfg(feature = "redb")]
    #[tokio::test(flavor = "current_thread")]
    async fn a_dead_lettered_claim_rebuilds_the_projection_before_further_reads() {
        let root = test_root();
        let root_str = root.to_string_lossy().to_string();
        let graph = format!("dead-lettered-{}", std::process::id());

        // A stale image already on disk: it carries a position (from an
        // earlier, now-invalid incremental run) and a "derived" node that the
        // current live graph does not have. If recovery only patched the
        // index instead of fully rebuilding it, this stale content would
        // survive the rebuild.
        persist_index(Some(&root_str), &graph, &stale_index()).unwrap();
        assert!(read_index(Some(&root_str), &graph)
            .await
            .unwrap()
            .position
            .is_some());

        let backend = Arc::new(DeadLetteredProjectionBackend::new());
        let persistence: Arc<dyn medulla_server_api::api::persistence::PersistenceBackend> =
            backend.clone();
        let core = Arc::new(medulla_graph_core::graph::GraphCore::new());
        let context = ProjectionContext {
            persistence,
            persist_dir: Some(root_str.clone()),
            graphs: vec![held(&graph, &core)],
            clock: current_time_ms,
        };
        let mut budget =
            medulla_transaction::OutboxClaimBudget::new(CLAIM_SWEEP_LIMIT, CLAIM_LEASE_MS, 1)
                .unwrap();

        // process_graph reports no progress for this sweep -- the claim
        // yielded no leases to apply -- but it must still have triggered the
        // rebuild before returning.
        assert!(!process_graph(&context, &held(&graph, &core), &mut budget).await);
        assert_eq!(backend.claim_calls.load(Ordering::Relaxed), 1);

        let rebuilt = read_index(Some(&root_str), &graph).await.unwrap();
        assert!(
            rebuilt.position.is_none(),
            "a full rebuild starts from no position, not the stale image's position"
        );
        assert_eq!(
            rebuilt.status_of("derived"),
            None,
            "the stale image's content must not survive into the rebuilt projection"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(feature = "redb")]
    fn projection_budget_batch(
        graph: &str,
        row: u64,
    ) -> medulla_protocol_types::mutation_batch::MutationBatch {
        projection_batch(graph, row, format!("projection-budget-{graph}-{row}"))
    }

    #[cfg(feature = "redb")]
    fn projection_batch(
        graph: &str,
        row: u64,
        batch_id: String,
    ) -> medulla_protocol_types::mutation_batch::MutationBatch {
        let method = Method::AddNode {
            node_id: format!("projection-budget-node-{row}"),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({})).unwrap(),
        };
        projection_batch_of(graph, row, batch_id, method)
    }

    #[cfg(feature = "redb")]
    fn projection_batch_of(
        graph: &str,
        row: u64,
        batch_id: String,
        written: Method,
    ) -> medulla_protocol_types::mutation_batch::MutationBatch {
        use std::collections::BTreeMap;

        use medulla_kernel::kernel::persistence::ENGINE_LEDGER_PRINCIPAL;
        use medulla_mutation_types::mutation_scope::DurabilityDomain;
        use medulla_mutation_types::mutation_scope::MutationOutboxIntent;
        use medulla_mutation_types::mutation_scope::MutationSurface;
        use medulla_mutation_types::mutation_scope::MUTATION_BATCH_VERSION;
        use medulla_protocol_types::mutation_batch::CompiledOperation;
        use medulla_protocol_types::mutation_batch::CompiledScope;
        use medulla_protocol_types::mutation_batch::MutationBatch;
        use medulla_protocol_types::mutation_batch::MutationEnvelope;
        use medulla_protocol_types::mutation_batch::MutationOperation;
        use medulla_protocol_types::mutation_batch::VersionExpectation;
        use medulla_protocol_types::mutation_batch::BATCH_COMPILED_METHODS;
        use medulla_types_contract::contract::{Digest256, MethodId, Nonce};

        // A CALLER identity. `shard::graph_scope_identity` builds the
        // POST-binding shard scope `(GRAPH_SHARD_TENANT, graph, incarnation)`,
        // and submitting that to `shard::bind_caller_batch` -- whose contract is
        // to bind a caller batch ONTO that scope -- is refused with
        // "'__shard__' is the graph shard's reserved scope tenant and cannot be
        // a caller tenant". Same fix as
        // `resource_reservation_tests::resource_batch` and
        // `work_item_capability`.
        let identity = medulla_mutation_types::mutation_scope::MutationScopeIdentity::graph(
            medulla_mutation_types::mutation_scope::ScopeTenantId::new("tenant-a")
                .expect("valid caller tenant"),
            medulla_mutation_types::mutation_scope::LogicalName::new(graph)
                .expect("valid graph name"),
            medulla_mutation_types::mutation_scope::IncarnationId::new(
                "incarnation:test:reasoning-projection",
            )
            .expect("valid incarnation"),
        );
        let actor = medulla_server_api::batch_compile::principal_fingerprint(
            "reasoning-projection-budget-test",
        )
        .expect("test actor fingerprint");
        let method = MethodId::new(BATCH_COMPILED_METHODS).expect("compiled batch method id");
        let operation = MutationOperation {
            ordinal: 0,
            surface: MutationSurface::Graph,
            domain: DurabilityDomain::GraphRows,
            method: written,
        };
        let payload = medulla_kernel::projection_wakeup::projection_payload_for_operations(
            std::slice::from_ref(&operation),
        )
        .expect("projection wake-up payload");
        let schema_digest = Digest256::from_bytes([1_u8; 32]);
        let scope_sha256 = identity.identity_digest().to_hex();
        let mut batch = MutationBatch {
            graph_owner_tenant: None,
            schema_version: MUTATION_BATCH_VERSION,
            batch_id: batch_id.clone(),
            envelope: MutationEnvelope::for_scope(
                CompiledScope {
                    identity: &identity,
                    actor: &actor,
                    serving_principal: ENGINE_LEDGER_PRINCIPAL,
                    request_id: row + 1,
                    idempotency_key: &batch_id,
                    nonce: Nonce::from_bytes([row as u8; 32]),
                    now_ms: row + 1,
                },
                CompiledOperation {
                    method: method.clone(),
                    method_schema_id: medulla_protocol_types::mutation_batch::method_schema_id(
                        &method,
                    )
                    .expect("compiled batch schema id"),
                    method_schema_digest: schema_digest,
                    canonical_payload_digest: Digest256::from_bytes([2_u8; 32]),
                    outbox_digest: Digest256::from_bytes([2_u8; 32]),
                },
            )
            .expect("test batch envelope"),
            identity,
            placement_epoch: 0,
            version_expectation: VersionExpectation::Graph(row),
            fencing_token: None,
            authoritative_state: None,
            operations: vec![operation].into(),
            outbox: vec![MutationOutboxIntent {
                topic: TOPIC.to_string(),
                key: batch_id.clone(),
                payload,
                headers: BTreeMap::from([
                    ("actor".to_string(), actor),
                    ("scope_sha256".to_string(), scope_sha256),
                ]),
            }]
            .into(),
            created_at_ms: row + 1,
        };
        batch
            .reseal_envelope(schema_digest)
            .expect("test batch envelope reseal");
        batch.validate().expect("test batch validates");
        batch
    }

    #[cfg(feature = "redb")]
    #[tokio::test(flavor = "current_thread")]
    async fn delete_recreate_rebuilds_subscription_and_projection_before_ack() {
        // Reads the ambient encryption env at its durable open, so the env must hold
        // still for this whole body. READ guard: it excludes only a key MUTATOR, never
        // another opener. See `medulla_kernel::crypto::acquire_test_env_read_lock`'s doc.
        let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;

        let (root, root_str, backend) = shard_backend("open projection recreate backend");
        let graph = format!("projection-recreate-{}", std::process::id());
        let graph_fname = medulla_kernel::persist::sanitize(&graph);
        subscribed_graphs().write().await.remove(&graph_fname);

        let persistence: Arc<dyn medulla_server_api::api::persistence::PersistenceBackend> =
            backend.clone();
        let retired_batch =
            projection_batch(&graph_fname, 0, format!("projection-retired-{graph_fname}"));
        persistence
            .commit_mutation_batch(&graph_fname, &retired_batch, None, 1)
            .await
            .expect("commit retired-incarnation projection event");
        let retired_core = Arc::new(medulla_graph_core::graph::GraphCore::new());
        retired_core.add_node("retired-derived".to_string(), derived_properties());
        let retired_context = ProjectionContext {
            persistence: persistence.clone(),
            persist_dir: Some(root_str.clone()),
            graphs: vec![held(&graph, &retired_core)],
            clock: current_time_ms,
        };
        let mut retired_budget =
            OutboxClaimBudget::new(CLAIM_SWEEP_LIMIT, CLAIM_LEASE_MS, current_time_ms()).unwrap();
        assert!(
            process_graph(
                &retired_context,
                &held(&graph, &retired_core),
                &mut retired_budget
            )
            .await
        );
        let first_image = read_index(Some(&root_str), &graph).await.unwrap();
        assert_eq!(
            first_image.position.as_ref().unwrap().source_graph_version,
            1
        );
        // Re-polling an acknowledged first commit cannot advance or replace
        // its durable projection image.
        assert!(
            !process_graph(
                &retired_context,
                &held(&graph, &retired_core),
                &mut retired_budget
            )
            .await
        );
        assert_eq!(
            read_index(Some(&root_str), &graph).await.unwrap(),
            first_image
        );
        assert!(subscribed_graphs().read().await.contains(&graph_fname));
        assert_eq!(
            persistence
                .read_mutation_projection_cursor(&graph_fname, CONSUMER)
                .await
                .unwrap()
                .unwrap()
                .batch_id,
            retired_batch.batch_id
        );

        persistence
            .purge_graph(&graph_fname)
            .await
            .expect("purge retired graph incarnation");
        assert!(persistence
            .read_mutation_projection_cursor(&graph_fname, CONSUMER)
            .await
            .unwrap()
            .is_none());

        let recreated_batch = projection_batch(
            &graph_fname,
            0,
            format!("projection-recreated-{graph_fname}"),
        );
        persistence
            .commit_mutation_batch(&graph_fname, &recreated_batch, None, 2)
            .await
            .expect("commit recreated-incarnation projection event");
        let recreated_core = Arc::new(medulla_graph_core::graph::GraphCore::new());
        recreated_core.add_node("fresh-derived".to_string(), derived_properties());
        let recreated_context = ProjectionContext {
            persistence: persistence.clone(),
            persist_dir: Some(root_str.clone()),
            graphs: vec![held(&graph, &recreated_core)],
            clock: current_time_ms,
        };

        // The first poll sees the durable missing-subscription refusal. It is a
        // failure, not an idle or deferred queue outcome: no cursor advances,
        // and recovery retires both process-local aliases before returning.
        let mut recovery_budget =
            OutboxClaimBudget::new(CLAIM_SWEEP_LIMIT, CLAIM_LEASE_MS, current_time_ms()).unwrap();
        assert!(
            !process_graph(
                &recreated_context,
                &held(&graph, &recreated_core),
                &mut recovery_budget
            )
            .await
        );
        assert!(!subscribed_graphs().read().await.contains(&graph_fname));
        assert!(persistence
            .read_mutation_projection_cursor(&graph_fname, CONSUMER)
            .await
            .unwrap()
            .is_none());
        assert!(read_index(Some(&root_str), &graph)
            .await
            .unwrap_err()
            .contains("not initialized"));

        // A later sweep owns a fresh budget, rebuilds from the recreated core,
        // re-subscribes once, and only then acknowledges the new event.
        let mut recreated_budget =
            OutboxClaimBudget::new(CLAIM_SWEEP_LIMIT, CLAIM_LEASE_MS, current_time_ms()).unwrap();
        assert!(
            process_graph(
                &recreated_context,
                &held(&graph, &recreated_core),
                &mut recreated_budget
            )
            .await
        );
        let cursor = persistence
            .read_mutation_projection_cursor(&graph_fname, CONSUMER)
            .await
            .unwrap()
            .expect("recreated event is acknowledged");
        assert_eq!(cursor.batch_id, recreated_batch.batch_id);
        let rebuilt = read_index(Some(&root_str), &graph).await.unwrap();
        assert_eq!(rebuilt.status_of("retired-derived"), None);
        assert_eq!(
            rebuilt.status_of("fresh-derived"),
            Some(MaterializationStatus::Fresh)
        );

        subscribed_graphs().write().await.remove(&graph_fname);
        backend.shutdown();
        drop(backend);
        let _ = std::fs::remove_dir_all(root);
    }

    /// The process that knew the deleted graph is gone, and its image is still on the disk. Neither
    /// a reader before the first sweep nor the worker takes it for a graph created again under the
    /// name, whether the old image had followed an event or was only built from the graph.
    // spec: MEDULLA-INCREMENTAL-VIEWS-R018
    #[cfg(feature = "redb")]
    #[tokio::test(flavor = "current_thread")]
    async fn a_graph_made_again_does_not_take_the_image_of_the_deleted_one() {
        for followed in [true, false] {
            made_again(followed).await;
        }
    }

    #[cfg(feature = "redb")]
    async fn made_again(followed: bool) {
        let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let (root, root_str, backend) = shard_backend("open projection restart backend");
        let graph = format!("projection-again-{followed}-{}", std::process::id());
        let fname = medulla_kernel::persist::sanitize(&graph);
        let persistence: Arc<dyn PersistenceBackend> = backend.clone();
        let served = || ImageOwner::of(Some(&persistence), Some(&root_str), &graph).unwrap();
        for (at, derived) in [(1, "retired-derived"), (2, "fresh-derived")] {
            // A new process remembers no subscription.
            subscribed_graphs().write().await.remove(&fname);
            let batch = projection_batch(&fname, 0, format!("again-{at}-{fname}"));
            persistence
                .commit_mutation_batch(&fname, &batch, None, at)
                .await
                .unwrap();
            let before = super::read_index(served()).await;
            assert_eq!(before.unwrap_err(), NOT_PROJECTED, "{at}: before a sweep");
            let core = Arc::new(medulla_graph_core::graph::GraphCore::new());
            core.add_node(derived.to_string(), derived_properties());
            core.mark_dirty_at(1);
            let context = ProjectionContext {
                persistence: persistence.clone(),
                persist_dir: Some(root_str.clone()),
                graphs: vec![held(&graph, &core)],
                clock: current_time_ms,
            };
            let mut budget =
                OutboxClaimBudget::new(CLAIM_SWEEP_LIMIT, CLAIM_LEASE_MS, current_time_ms())
                    .unwrap();
            if at == 2 || followed {
                process_graph(&context, &held(&graph, &core), &mut budget).await;
            } else {
                assert!(initialize_index(served(), core).await);
            }
            let index = super::read_index(served()).await.unwrap();
            assert_eq!(index.status_of("retired-derived").is_some(), at == 1);
            assert_eq!(index.status_of("fresh-derived").is_some(), at == 2);
            if at == 1 {
                persistence.purge_graph(&fname).await.unwrap();
            }
        }
        forget_graph(Some(&root_str), &graph).await;
        assert!(!snapshot_path(Some(&root_str), &fname).unwrap().exists());
        backend.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    /// A worker that died holds the first rows. The next one gets only a later row: it stops there
    /// once, writes nothing while it waits, and takes every row in order when the leases end.
    // spec: MEDULLA-FEDERATED-QUERY-R004
    #[cfg(feature = "redb")]
    #[tokio::test(flavor = "current_thread")]
    async fn rows_held_by_a_dead_worker_end_in_one_refusal_and_no_further_write() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NOW_MS: AtomicU64 = AtomicU64::new(1_000_000);
        let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let (root, root_str, backend) = shard_backend("open projection pause backend");
        let graph = format!("paused-{}", std::process::id());
        let core = Arc::new(medulla_graph_core::graph::GraphCore::new());
        core.add_node("derived".to_string(), derived_properties());
        let context = ProjectionContext {
            persistence: backend.clone(),
            persist_dir: Some(root_str.clone()),
            graphs: vec![held(&graph, &core)],
            clock: || NOW_MS.load(Ordering::SeqCst),
        };
        let commit = |row: u64| {
            let (backend, graph) = (backend.clone(), graph.clone());
            async move {
                let batch = projection_budget_batch(&graph, row);
                let committed = backend.commit_mutation_batch(&graph, &batch, None, row + 1);
                committed.await.expect("commit a projection event");
                batch.batch_id
            }
        };
        let cursor = || async {
            let read = backend.read_mutation_projection_cursor(&graph, CONSUMER);
            read.await.unwrap().map(|cursor| cursor.batch_id)
        };
        for row in 0..3 {
            commit(row).await;
        }
        assert!(ensure_subscription(&context.persistence, &graph).await);
        let mut dead =
            OutboxClaimBudget::new(CLAIM_SWEEP_LIMIT, CLAIM_LEASE_MS, 1_000_000).unwrap();
        let held = backend.claim_mutation_outbox(&graph, CONSUMER, &mut dead);
        assert_eq!(held.await.unwrap().claims.len(), 3);
        let last = commit(3).await;

        assert!(!process_graphs(&context).await);
        assert_eq!(cursor().await, None);
        let image = snapshot_path(Some(&root_str), &graph).unwrap();
        let written = std::fs::metadata(&image).unwrap().modified().unwrap();
        for _ in 0..100 {
            NOW_MS.fetch_add(250, Ordering::SeqCst);
            assert!(!process_graphs(&context).await);
        }
        assert_eq!(
            std::fs::metadata(&image).unwrap().modified().unwrap(),
            written,
            "a wait writes no image"
        );

        NOW_MS.fetch_add(CLAIM_LEASE_MS, Ordering::SeqCst);
        assert!(process_graphs(&context).await);
        assert_eq!(cursor().await, Some(last));
        let index = read_index(Some(&root_str), &graph).await.unwrap();
        assert_eq!(index.position.unwrap().source_graph_version, 4);
        backend.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(feature = "redb")]
    #[test]
    fn a_graph_that_keeps_failing_waits_longer_up_to_a_bound() {
        let graph = "paused-growing";
        let mut now = 0;
        let mut lengths = Vec::new();
        for _ in 0..6 {
            pause::after_stop(graph, now);
            let begin = now;
            while pause::waits(graph, now) {
                now += 1_000;
            }
            lengths.push((now - begin) / CLAIM_LEASE_MS);
        }
        assert_eq!(lengths, [1, 2, 4, 8, 8, 8]);
        pause::clear(graph);
        assert!(!pause::waits(graph, 0));
    }

    /// The worker that paused is gone. The clock ends the pause for the next one, which waits
    /// longer when it has to stop as well.
    // spec: MEDULLA-FEDERATED-QUERY-R004
    #[cfg(feature = "redb")]
    #[test]
    fn a_pause_ends_by_the_clock_when_the_worker_that_began_it_is_gone() {
        let graph = "paused-by-one-that-is-gone";
        let gone = std::thread::spawn(move || {
            pause::after_stop(graph, 1_000);
            panic!("the worker ends");
        });
        assert!(gone.join().is_err());
        assert!(pause::waits(graph, 1_000 + CLAIM_LEASE_MS));
        assert!(!pause::waits(graph, 1_001 + CLAIM_LEASE_MS));
        // The clock may be read again without a new wait.
        assert!(!pause::waits(graph, 1_000));
        pause::after_stop(graph, 0);
        assert!(pause::waits(graph, CLAIM_LEASE_MS + 1));
        pause::clear(graph);
        assert!(!pause::waits(graph, 0));
    }

    #[cfg(feature = "redb")]
    #[tokio::test(flavor = "current_thread")]
    async fn process_graphs_carries_one_claim_budget_across_graph_scopes() {
        // Reads the ambient encryption env at its durable open, so the env must hold
        // still for this whole body. READ guard: it excludes only a key MUTATOR, never
        // another opener. See `medulla_kernel::crypto::acquire_test_env_read_lock`'s doc.
        let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;

        let (root, root_str, backend) = shard_backend("open projection budget backend");
        let graph_names: Vec<String> = (0..5)
            .map(|index| format!("shared-budget-{}-{index}", std::process::id()))
            .collect();
        let persistence: Arc<dyn medulla_server_api::api::persistence::PersistenceBackend> =
            backend.clone();

        for graph in &graph_names {
            for row in 0..64 {
                let batch = projection_budget_batch(graph, row);
                persistence
                    .commit_mutation_batch(graph, &batch, None, row + 1)
                    .await
                    .unwrap_or_else(|error| {
                        panic!("commit projection budget fixture {graph}/{row}: {error}")
                    });
            }
        }

        let graphs = graph_names
            .iter()
            .map(|graph| {
                held(
                    graph,
                    &Arc::new(medulla_graph_core::graph::GraphCore::new()),
                )
            })
            .collect();
        let context = ProjectionContext {
            persistence: persistence.clone(),
            persist_dir: Some(root_str.clone()),
            graphs,
            clock: current_time_ms,
        };
        assert!(process_graphs(&context).await);

        // Each graph admits at most the 64-row consecutive cap. Reusing the
        // sweep budget lets exactly four graph scopes consume the 256-row
        // allowance; a per-graph reset would incorrectly acknowledge graph 5.
        for (index, graph) in graph_names.iter().enumerate() {
            let cursor = persistence
                .read_mutation_projection_cursor(graph, CONSUMER)
                .await
                .unwrap();
            if index < 4 {
                let cursor = cursor.expect("budget admitted the first four graph scopes");
                assert_eq!(cursor.batch_id, format!("projection-budget-{graph}-63"));
                assert_eq!(cursor.outbox_ordinal, 0);
                let image = read_index(Some(&root_str), graph).await.unwrap();
                assert_eq!(image.position.as_ref().unwrap().source_graph_version, 64);
                assert!(require_snapshot_not_behind_watermark(&image, Some(&cursor)).is_ok());
                assert_eq!(
                    cursor.committed_version,
                    CommittedVersion::Graph {
                        source: 63,
                        target: 64,
                    }
                );
            } else {
                assert!(
                    cursor.is_none(),
                    "a per-graph budget reset would acknowledge the fifth graph"
                );
            }
        }

        backend.shutdown();
        drop(backend);
        let _ = std::fs::remove_dir_all(root);
    }
}

/// A repository-sized batch's projection notice is bounded, and the consumer
/// still applies one event per committed operation (EH-280).
#[cfg(all(test, feature = "redb", feature = "epistemic-tms"))]
mod bounded_wakeup_tests {
    use medulla_mutation_types::mutation_scope::DurabilityDomain;
    use medulla_mutation_types::mutation_scope::MutationSurface;
    use medulla_protocol_types::mutation_batch::MutationOperation;

    use super::committed_events;
    use medulla_protocol_types::protocol::Method;

    fn operations(count: usize) -> Vec<MutationOperation> {
        (0..count)
            .map(|index| MutationOperation {
                ordinal: index as u32,
                surface: MutationSurface::Graph,
                domain: DurabilityDomain::GraphRows,
                method: Method::AddNode {
                    node_id: format!("repository-node-{index}"),
                    properties_msgpack: rmp_serde::to_vec_named(
                        &serde_json::json!({"type": "Blob"}),
                    )
                    .unwrap(),
                },
            })
            .collect()
    }

    #[test]
    fn a_large_batch_notice_is_bounded_and_the_consumer_gets_every_change() {
        let operations = operations(24_000);
        let payload =
            medulla_kernel::projection_wakeup::projection_payload_for_operations(&operations)
                .expect("projection notice");
        assert!(
            payload.len() < 4 * 1024,
            "notice is {} bytes",
            payload.len()
        );
        let notice: medulla_epistemic::ReasoningProjectionWakeup =
            rmp_serde::from_slice(&payload).unwrap();
        assert!(notice.events.is_empty());

        let resolved = committed_events(notice.clone(), &operations).expect("resolved");
        let methods: Vec<Method> = operations.iter().map(|op| op.method.clone()).collect();
        assert_eq!(
            resolved.events,
            medulla_epistemic::ReasoningProjectionWakeup::events_for_methods(&methods)
        );
        assert!(
            committed_events(notice, &operations[1..]).is_err(),
            "a notice never resolves against a different batch"
        );
    }
}
