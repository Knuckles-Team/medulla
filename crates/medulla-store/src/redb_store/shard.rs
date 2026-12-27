//! The graph shard as a kernel-owned store (RF-RULING-004 step 8, RF-RULING-008).
//!
//! One `graph-N.redb` file hosts many graphs. Under the kernel that file is one
//! `OwnerLayout::GraphShard` owner store, and each graph it hosts is one bound
//! serving scope on it, alongside the file's own reserved control scope. This
//! module owns the two types that replace the raw `redb` handles the shard used
//! to pass around:
//!
//! * [`Shard`] replaces `db: &redb::Database`. It holds the file's
//!   [`StorageKernel`], its [`MutationKernel`], the bound control handle, and an
//!   `Arc` cache of one bound handle per graph -- the same shape `medulla-tsdb`'s
//!   `SeriesStore` uses per series, and for the same reason:
//!   `OwnedStoreHandle` is not `Clone` because a handle IS a capability, so the
//!   cache hands out `Arc` clones of the one bound handle rather than copies.
//! * [`ShardWrite`] replaces `wtx: &redb::WriteTransaction`. It is a view over
//!   one [`AdmittedGroup`] -- N graph members plus the control member over ONE
//!   physical write transaction -- and hands out the per-member owner-row write
//!   each row access needs, by graph name.
//!
//! Reads have no wrapper: `&ScopedRead<'_, GraphShardOwner>` is already the
//! read-side equivalent of the `rtx: &redb::ReadTransaction` it replaces, and
//! [`Shard::read`] / [`Shard::control_read`] issue it.
//!
//! # Two behaviour bounds this shape imposes
//!
//! **Binding a cold graph is its own preceding write transaction.**
//! `StorageKernel::bind_serving_scope` opens and commits its own
//! `begin_write`, so it cannot run inside a group's transaction (redb admits one
//! writer). A drain that sees a graph this process has never bound therefore
//! binds it first, in a separate transaction, and only then admits the group:
//! the first-ever operation on a new graph costs two fsyncs. Every later
//! operation on it costs one, because the handle is cached and
//! `bind_scope_in` is idempotent for an identical proposed binding.
//!
//! **A group is bounded at `MAX_SHARD_GROUP_GRAPHS` graph members.** The kernel
//! admits at most `medulla_storage` `MAX_SCOPE_GROUP_MEMBERS` (1024) members
//! *including* the control member, so one drain covers at most 1023 distinct
//! graphs. A burst touching more flushes in chunks -- see [`chunk_graphs`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
#[cfg(any(test, feature = "test-support", feature = "server"))]
use std::sync::Mutex;
use std::sync::{Arc, RwLock};
#[cfg(all(any(test, feature = "test-support"), feature = "server"))]
use std::sync::{Barrier, OnceLock};

use medulla_mutation_types::governance_record::RecordWrites;
#[cfg(feature = "raft")]
use medulla_mutation_types::mutation_scope::MutationOutboxRecord;
use medulla_mutation_types::mutation_scope::COMPILED_BATCH_INCARNATION;
use medulla_mutation_types::{
    mutation_scope::MutationOutboxLease, mutation_scope::MutationProjectionCursor,
    mutation_scope::MutationScopeIdentity,
};
use medulla_protocol_types::mutation_batch::{
    MutationBatch, MutationBatchRecord, MUTATION_ACTOR_HEADER,
};
use medulla_semantic_index::declaration::VectorWriter;
use medulla_storage::{
    GraphShardOwner, OwnedStoreHandle, OwnerDomain, PhysicalStoreIdentity, ScopedRead,
    StorageKernel, StoreOpenOptions, GRAPH_SHARD_CONTROL_GRAPH, GRAPH_SHARD_TENANT,
};
use medulla_transaction::{
    AdmittedGroup, AdmittedOwnerWrite, Begin, CurrentIntent, MutationKernel, OutboxClaimBudget,
    OutboxClaimOutcome, OutboxStatus, ScopedIntent,
};
#[cfg(feature = "server")]
use medulla_transaction::{GraftDestination, GraftedScope};
use medulla_types_contract::object_root_machine::ObjectRootEvent;

pub mod batch;
pub use batch::bind_caller_batch;
use batch::drain_batch;

use super::commit_publish::{
    BatchSegmentEntry, CommitMaterial, CommitPublication, CommitPublisher, PublishedCommit,
};
use super::store_read::GraphMetaRecord;
use super::CommitPhaseTimer;

/// Physical store identity of every graph shard file.
///
/// One identity for all K shards: it names the *kind* of store, and the kernel
/// binds it to a specific file through that file's own store incarnation, so two
/// shards never share an authority despite sharing this name.
pub const SHARD_PHYSICAL_STORE: &str = "epistemic-graph:graph-shard";

/// Distinct graphs one admitted group may carry.
///
/// `MutationOwnerAuthority::group_write_capabilities` refuses a group whose
/// `members.len() + 1` exceeds `medulla-storage`'s `MAX_SCOPE_GROUP_MEMBERS` (1024),
/// and the control member is always present, so the graph budget is one less.
/// Stated here rather than imported because the kernel's constant is private;
/// [`the_group_budget_matches_the_kernels_own_bound`] proves the two agree by
/// admitting a group of exactly this size and refusing one graph more.
pub const MAX_SHARD_GROUP_GRAPHS: usize = 1023;

/// A bound serving scope on a shard file. Not `Clone` -- a handle IS a
/// capability -- so the cache hands out `Arc` clones of one bound handle.
pub type ShardHandle = Arc<OwnedStoreHandle<GraphShardOwner>>;

/// Test-only fault boundary for the two durable loser-cleanup steps.  The
/// catalog transaction intentionally commits before reservation cancellation;
/// injecting a failure at that boundary proves the reservation remains the
/// retry handle while the destination is still fenced.
///
/// Armed for ONE NAMED GRAPH, not globally. It used to be a process-wide
/// `AtomicBool` consumed by whichever graft reached the boundary first, and
/// `cargo test` runs this binary's tests in parallel: a sibling graft test
/// (`reserved_import_and_loser_cleanup_are_one_graph_protocol`) could take the
/// fault armed for `losing_graph_reservation_retires_staged_owner_rows_before_reopening`,
/// which left BOTH failing on assertions about state the other test's fault had
/// changed -- while each passed alone at `--test-threads=1`. Keying it by graph
/// name is the same device the rendezvous slots below already use, and it
/// removes the shared state rather than serializing the tests around it.
#[cfg(any(test, feature = "test-support"))]
pub static FAIL_AFTER_GRAFT_CATALOG_CLEANUP: Mutex<Option<String>> = Mutex::new(None);

/// Take the armed catalog-cleanup fault if it names `graph_fname`.
#[cfg(any(test, feature = "test-support"))]
fn take_graft_catalog_cleanup_fault(graph_fname: &str) -> bool {
    let Ok(mut armed) = FAIL_AFTER_GRAFT_CATALOG_CLEANUP.lock() else {
        return false;
    };
    if armed.as_deref() == Some(graph_fname) {
        *armed = None;
        return true;
    }
    false
}

/// A test-only rendezvous barrier armed for one named graph: `None` until a
/// test arms it with `(graph_fname, barrier)`, taken (and cleared) the first
/// time [`take_test_barrier`] sees that same graph name.
#[cfg(all(any(test, feature = "test-support"), feature = "server"))]
pub type NamedBarrierSlot = OnceLock<Mutex<Option<(String, Arc<Barrier>)>>>;

/// Test-only rendezvous after the staged owner transaction and before the
/// separate catalog transaction.  The graft/import interleave regression holds
/// the import at this boundary while it attempts the competing cleanup.
#[cfg(all(any(test, feature = "test-support"), feature = "server"))]
pub static IMPORT_AFTER_RESERVED_STAGE: NamedBarrierSlot = OnceLock::new();

/// Test-only rendezvous before a graft takes the graph protocol guard.  It lets
/// the interleave regression prove that the competing cleanup has entered the
/// protocol before the staged import is released.
#[cfg(all(any(test, feature = "test-support"), feature = "server"))]
pub static GRAFT_BEFORE_PROTOCOL_LOCK: NamedBarrierSlot = OnceLock::new();

#[cfg(all(any(test, feature = "test-support"), feature = "server"))]
pub fn take_test_barrier(slot: &NamedBarrierSlot, graph_fname: &str) -> Option<Arc<Barrier>> {
    let mut barrier = slot.get()?.lock().ok()?;
    if barrier
        .as_ref()
        .is_some_and(|(expected_graph, _)| expected_graph == graph_fname)
    {
        barrier.take().map(|(_, barrier)| barrier)
    } else {
        None
    }
}

/// The scope identity of one graph on a shard file.
///
/// Derived from the durable `graph_fname` ALONE (RF-RULING-004 application note
/// 2): the shard's tenant is the reserved `GRAPH_SHARD_TENANT`, never the
/// caller's, because no durable structure records a graph -> tenant binding and
/// the two paths that must bind without one -- the Raft follower apply path and
/// `load_all` recovery -- replay durable entries and have no request carrier.
/// Tenant isolation on a shard is by graph, as it has always been: the shard's
/// OCC counter and every shard table key lead with the graph name.
pub fn graph_scope_identity(graph_fname: &str) -> Result<MutationScopeIdentity, String> {
    MutationScopeIdentity::fixed_graph(GRAPH_SHARD_TENANT, graph_fname, COMPILED_BATCH_INCARNATION)
}

/// The scope identity of the shard file's own control scope, which owns the
/// Raft log and meta rows, the cross-shard 2PC records, the matview and series
/// key spaces, the encryption canary and the graph catalog.
pub fn control_scope_identity() -> Result<MutationScopeIdentity, String> {
    MutationScopeIdentity::fixed_graph(
        GRAPH_SHARD_TENANT,
        GRAPH_SHARD_CONTROL_GRAPH,
        COMPILED_BATCH_INCARNATION,
    )
}

/// Split a drained graph list into groups the kernel will admit.
///
/// Deterministic and order-preserving: the caller sorts the drained ops into a
/// `BTreeMap` by graph before calling, so every replica chunks the same burst
/// the same way and applies the chunks in the same order. Each chunk becomes one
/// admitted group -- one `begin_write`, one fsync -- so a burst of more than
/// [`MAX_SHARD_GROUP_GRAPHS`] graphs costs one fsync per chunk rather than
/// failing.
pub fn chunk_graphs<T: Clone>(graphs: &[T]) -> Vec<Vec<T>> {
    graphs
        .chunks(MAX_SHARD_GROUP_GRAPHS)
        .map(<[T]>::to_vec)
        .collect()
}

/// One graph shard file, opened through the storage kernel.
pub struct Shard {
    kernel: StorageKernel,
    mutations: MutationKernel,
    /// The exact path this shard was opened with (EH-290 write-amplification
    /// measurement, CONCEPT:MEDULLA-KG.storage.commit-ops-phase-timing): a stat of
    /// this path around a commit is the on-disk byte growth that commit cost.
    /// Diagnostic only -- not the kernel's canonicalized physical root -- so a
    /// caller-relative path is exactly as valid here as an absolute one.
    physical_path: PathBuf,
    /// The file's own control scope, bound at open: it exists before any graph
    /// is known, which is what lets the boot scan read the graph catalog.
    control: ShardHandle,
    /// Bound graph scopes, keyed by `graph_fname`. Bound on first use; see the
    /// module doc's note on the two-fsync cost of a graph's first operation.
    graphs: RwLock<BTreeMap<String, ShardHandle>>,
    /// The graph name of each bound graph scope, keyed by the scope's identity
    /// digest. A drain commit knows its members by batch identity only; this is
    /// how it names the graph a version bump belongs to when it publishes.
    graph_by_scope: RwLock<BTreeMap<String, String>>,
    /// One in-process protocol guard per graph.  Reserved owner imports and
    /// graft cleanup each span multiple durable transactions, so their whole
    /// protocol must be serialized even though each individual redb write is
    /// already serialized by the shard writer.
    #[cfg(feature = "server")]
    graft_protocols: RwLock<BTreeMap<String, Arc<Mutex<()>>>>,
    /// The publisher every commit passes before it is final
    /// (MEDULLA-OBJECT-STORAGE-BACKEND-R003). Set once, at startup.
    commit_publisher: std::sync::OnceLock<Arc<dyn CommitPublisher>>,
}

impl Shard {
    /// Open (creating if absent) one shard file as a kernel-owned store.
    ///
    /// `create_owner` materializes the WHOLE declared `OwnerLayout::GraphShard`
    /// census, so the hand-written `initialize_canonical_tables` bootstrap the
    /// raw path needed is not repeated here.
    pub fn open(path: &Path) -> Result<Self, String> {
        Self::open_with(path, StoreOpenOptions::default())
    }

    /// [`Self::open`] with explicit open options: the page-cache bound the served
    /// engine takes from the knob `store.redb_cache_bytes` (MEDULLA-DURABLE-KERNEL-R879.6).
    pub fn open_with(path: &Path, options: StoreOpenOptions) -> Result<Self, String> {
        // MEDULLA-OBJECT-STORAGE-BACKEND-R001: the graph is opened from its declared
        // backend spec; an unbound or unsupported spec refuses before any effect.
        admit_backend_setting(std::env::var("MEDULLA_STORAGE_BACKEND").ok().as_deref())?;
        let (kernel, mutations, control) = open_kernel_owned_store_with::<GraphShardOwner>(
            path,
            SHARD_PHYSICAL_STORE,
            &control_scope_identity()?,
            options,
        )?;
        Ok(Self {
            kernel,
            mutations,
            physical_path: path.to_path_buf(),
            control,
            graphs: RwLock::new(BTreeMap::new()),
            graph_by_scope: RwLock::new(BTreeMap::new()),
            #[cfg(feature = "server")]
            graft_protocols: RwLock::new(BTreeMap::new()),
            commit_publisher: std::sync::OnceLock::new(),
        })
    }

    /// Whether a publisher is attached (a commit then builds its publication).
    pub fn publishes_commits(&self) -> bool {
        self.commit_publisher.get().is_some()
    }

    /// Attach the publisher every commit of this shard passes before it is final.
    /// A second attach refuses.
    pub fn attach_commit_publisher(
        &self,
        publisher: Arc<dyn CommitPublisher>,
    ) -> Result<(), String> {
        self.commit_publisher
            .set(publisher)
            .map_err(|_| "a commit publisher is already attached to this shard".to_string())
    }

    /// The physical shard file's current on-disk size, or 0 if it cannot be
    /// stat'd right now (EH-290: a before/after pair around one `commit_ops`
    /// drain is that drain's on-disk byte growth, the write-amplification
    /// signal the storage durability design calls for). Diagnostic only --
    /// never load-bearing, so a transient stat failure must not become a
    /// write-path error.
    pub fn physical_file_len(&self) -> u64 {
        std::fs::metadata(&self.physical_path)
            .map(|meta| meta.len())
            .unwrap_or(0)
    }

    pub fn mutations(&self) -> &MutationKernel {
        &self.mutations
    }

    /// Return the process-local protocol guard for one graph's multi-transaction
    /// graft/import operations.  The durable reservation remains the recovery
    /// authority across restart; this guard only closes the live interleave
    /// between owner staging/catalog metadata and source-writer cancellation.
    #[cfg(feature = "server")]
    pub fn graft_protocol_guard(&self, graph_fname: &str) -> Result<Arc<Mutex<()>>, String> {
        let mut guards = self
            .graft_protocols
            .write()
            .map_err(|_| "graph graft protocol map is poisoned".to_string())?;
        Ok(Arc::clone(
            guards
                .entry(graph_fname.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        ))
    }

    /// The file's storage kernel.
    ///
    /// Needed by the whole-FILE operations that are the storage kernel's own
    /// and not any scope's: `backup_recovery_store`, `recovery_store_fingerprint`
    /// and `validate_recovery_store`. Handing it out is not a widening -- a
    /// `StorageKernel` mints capabilities, it does not bypass them, and every
    /// row access still goes through a bound scope.
    pub fn kernel(&self) -> &StorageKernel {
        &self.kernel
    }

    /// The file's control handle.
    pub fn control(&self) -> &OwnedStoreHandle<GraphShardOwner> {
        &self.control
    }

    /// The bound handle for one graph, binding it on first use.
    ///
    /// The bind is its own write transaction and CANNOT be called while a
    /// group's transaction is open. Callers that are about to admit a group
    /// resolve every handle they need through this first -- see
    /// [`Shard::graph_handles`].
    pub fn graph(&self, graph_fname: &str) -> Result<ShardHandle, String> {
        crate::redb_store::reject_reserved_graph(graph_fname)?;
        if let Some(handle) = self
            .graphs
            .read()
            .map_err(|_| "graph shard scope cache is poisoned".to_string())?
            .get(graph_fname)
        {
            return Ok(Arc::clone(handle));
        }
        let handle =
            bind_scope::<GraphShardOwner>(&self.kernel, &graph_scope_identity(graph_fname)?)?;
        self.graph_by_scope
            .write()
            .map_err(|_| "graph shard scope cache is poisoned".to_string())?
            .insert(
                handle.identity().identity_digest().to_hex(),
                graph_fname.to_string(),
            );
        self.graphs
            .write()
            .map_err(|_| "graph shard scope cache is poisoned".to_string())?
            .insert(graph_fname.to_string(), Arc::clone(&handle));
        Ok(handle)
    }

    /// Resolve every graph handle a group is about to need, binding the cold
    /// ones, BEFORE the group's write transaction is opened.
    ///
    /// This is the one place the two-fsync cost of a new graph is paid, and
    /// keeping it here is what makes the group path itself free of any
    /// transaction-opening call.
    pub fn graph_handles(&self, graphs: &[String]) -> Result<Vec<ShardHandle>, String> {
        graphs.iter().map(|graph| self.graph(graph)).collect()
    }

    /// The `(name, handle)` members one group needs, binding the cold graphs,
    /// in the caller's order.
    ///
    /// This is the shape every write path wants -- [`Self::admit_drain`],
    /// [`Self::admit_maintenance`] and [`ShardWrite::open`] all take it -- so
    /// the pairing is done once here rather than at each of the shard's write
    /// sites.
    pub fn graph_members<S: AsRef<str>>(
        &self,
        graphs: &[S],
    ) -> Result<Vec<(String, ShardHandle)>, String> {
        graphs
            .iter()
            .map(|graph| {
                let graph = graph.as_ref();
                Ok((graph.to_string(), self.graph(graph)?))
            })
            .collect()
    }

    /// Forget a graph handle after its serving scope has been retired.
    ///
    /// A cached `OwnedStoreHandle` is a capability for one exact incarnation;
    /// retaining it after `purge_scope_with` or `graft_scope` would make a
    /// same-name recreate reuse a retired binding and fail closed forever. The
    /// identity check keeps a concurrent replacement from being removed by a
    /// late cleanup of the old generation.
    pub fn forget_graph(
        &self,
        graph_fname: &str,
        retired_identity: &MutationScopeIdentity,
    ) -> Result<(), String> {
        let mut graphs = self
            .graphs
            .write()
            .map_err(|_| "graph shard scope cache is poisoned".to_string())?;
        if graphs
            .get(graph_fname)
            .is_some_and(|handle| handle.identity() == retired_identity)
        {
            graphs.remove(graph_fname);
            self.graph_by_scope
                .write()
                .map_err(|_| "graph shard scope cache is poisoned".to_string())?
                .remove(&retired_identity.identity_digest().to_hex());
        }
        Ok(())
    }

    /// Admit one drain: the control member plus one member per graph, each at
    /// its OWN authoritative version resolved inside the group's single write
    /// transaction (RF-RULING-008 + `admit_group_current`).
    ///
    /// `handles` must already be bound -- resolve them through
    /// [`Self::graph_handles`] first, because binding opens its own transaction
    /// and redb admits one writer.
    ///
    /// Returns the group and the batches the kernel built, control member
    /// first, in admission order: [`ShardWrite::open`] pairs them back up.
    /// A coalesced drain has no single caller replay carrier, so every member is
    /// an owner-maintenance write; the outbox retains per-operation attribution.
    pub fn admit_drain<'a>(
        &'a self,
        members: &'a [(String, ShardHandle)],
        drain_id: &'a str,
    ) -> Result<(AdmittedGroup<'a, GraphShardOwner>, Vec<MutationBatch>), String> {
        self.mutations.admit_group_current(
            self.control_intent(drain_id),
            members.iter().map(move |(graph, handle)| {
                CurrentIntent::maintenance(handle, move |version| {
                    drain_batch(handle, drain_id, graph, version)
                })
            }),
        )
    }

    /// Admit the shard's OWN bookkeeping over the control scope and zero or
    /// more graphs: a graph-meta backfill, a matview or cross-shard record, a
    /// checkpoint apply, a purge.
    ///
    /// The difference from [`Self::admit_drain`] is the class, and the class is
    /// the honest label rather than a knob: none of these writes carries a
    /// caller operation identity, so under RF-RULING-005 they are the ledgered
    /// maintenance class -- durable and version-bumping like any other
    /// mutation, but outside operation-replay conflict semantics entirely.
    /// `members` may be empty, which is the control-only write.
    pub fn admit_maintenance<'a>(
        &'a self,
        members: &'a [(String, ShardHandle)],
        op_id: &'a str,
    ) -> Result<(AdmittedGroup<'a, GraphShardOwner>, Vec<MutationBatch>), String> {
        self.mutations.admit_group_current(
            self.control_intent(op_id),
            members.iter().map(move |(graph, handle)| {
                CurrentIntent::maintenance(handle, move |version| {
                    drain_batch(handle, op_id, graph, version)
                })
            }),
        )
    }

    /// Admit ONE caller-originated batch on its graph, with the control member
    /// alongside it for the file-wide rows the same commit writes (the graph's
    /// catalog entry, cross-modal series rows, matview state).
    ///
    /// The caller's batch is admitted verbatim -- its own `batch_id`,
    /// idempotency key, fence and outbox intents are the kernel's inputs, which
    /// is what makes an exact retry a replay rather than a second commit. Its
    /// OCC claim is checked against the version resolved INSIDE this
    /// transaction, so the window between the caller's read and this write is
    /// closed rather than retried around.
    ///
    /// `batch.identity` must already be the shard's own scope identity for
    /// `graph` (RF-RULING-004 application note 2): the caller's tenant is
    /// request-boundary authorization and outbox attribution, never part of the
    /// scope. [`bind_caller_batch`] performs that rewrite at the one place the
    /// compiled batch enters the shard; the envelope's serving principal is rebound
    /// while its verified caller remains in the authority context and outbox.
    pub fn admit_batch<'a>(
        &'a self,
        graph: &'a str,
        handle: &'a ShardHandle,
        batch: &'a MutationBatch,
        op_id: &'a str,
    ) -> Result<(AdmittedGroup<'a, GraphShardOwner>, Vec<MutationBatch>), String> {
        let expected = graph_scope_identity(graph)?.identity_digest();
        if batch.identity.identity_digest() != expected {
            return Err(
                "mutation batch identity is not this graph's shard scope identity".to_string(),
            );
        }
        self.mutations.admit_group_current_control(
            self.control_intent(op_id),
            std::iter::once(ScopedIntent::new(handle, batch)),
        )
    }

    /// Prove that `batch` is already bound to THIS store: its identity is the
    /// shard scope identity of `graph` and its serving principal is the
    /// store's own. This is the whole admission precondition of a pre-bound
    /// batch (a Raft top-up parent, an archived record replayed on restore):
    /// the caller-binding step is skipped because the batch crossed it once,
    /// and a batch bound to any other store, tenant or principal is refused
    /// here rather than rebound (MEDULLA-ENGINE-PARITY-R016.2).
    pub fn ensure_batch_bound(
        &self,
        graph: &str,
        handle: &ShardHandle,
        batch: &MutationBatch,
    ) -> Result<(), String> {
        if batch.identity != graph_scope_identity(graph)? {
            return Err(
                "BATCH_NOT_BOUND_TO_STORE: the batch identity is not this store's shard scope identity"
                    .to_string(),
            );
        }
        if batch.serving_principal() != handle.principal() {
            return Err(
                "BATCH_NOT_BOUND_TO_STORE: the batch serving principal is not this store's"
                    .to_string(),
            );
        }
        batch.validate()
    }

    /// Admit the exact leader-sealed EH-557 replacement parent. Unlike a
    /// caller batch, this reserved maintenance parent is already bound to the
    /// graph shard scope; the private kernel gate refuses it from ordinary
    /// mutation admission. Its OCC version stays verbatim for exact replay.
    #[cfg(feature = "raft")]
    pub fn admit_repository_enrichment_top_up_batch<'a>(
        &'a self,
        graph: &'a str,
        handle: &'a ShardHandle,
        batch: &'a MutationBatch,
        op_id: &'a str,
    ) -> Result<(AdmittedGroup<'a, GraphShardOwner>, Vec<MutationBatch>), String> {
        if !batch.is_repository_enrichment_top_up()
            || self.ensure_batch_bound(graph, handle, batch).is_err()
        {
            return Err("CONFLICT: repository enrichment replacement parent is unbound".into());
        }
        self.mutations
            .admit_group_current_repository_enrichment_top_up(
                self.control_intent(op_id),
                ScopedIntent::new(handle, batch),
            )
    }

    /// Build the shard's control-scope maintenance batch for a later member of
    /// a shared caller transaction.  The first control member is created by
    /// [`Self::admit_batch`]; subsequent envelope members reuse the same
    /// admitted control capability and need the same canonical maintenance
    /// batch shape at its next in-transaction version.
    pub fn maintenance_batch_at(
        &self,
        operation_id: &str,
        version: u64,
    ) -> Result<MutationBatch, String> {
        // The control scope survives graph-generation receipt purges. Reusing
        // a caller key after DeleteGraph must admit fresh control rows too.
        let claim = format!("{operation_id}:control-v{version}");
        drain_batch(&self.control, &claim, GRAPH_SHARD_CONTROL_GRAPH, version)
    }

    /// The control member every shard group carries.
    fn control_intent<'a>(&'a self, op_id: &'a str) -> CurrentIntent<'a, GraphShardOwner> {
        CurrentIntent::maintenance(&self.control, move |version| {
            self.maintenance_batch_at(op_id, version)
        })
    }

    /// Seal every member of an admitted drain and commit the whole group as ONE
    /// physical transaction.
    ///
    /// Finishing each member is not optional and is not the caller's to
    /// remember: `commit_group` refuses a member whose terminal metadata is
    /// missing ("mutation commit does not match a finished batch"), so the two
    /// steps are one operation here. A member admission resolved to
    /// `Begin::Replay` has a durable receipt already and is skipped -- it wrote
    /// no rows, and re-finishing it would rewrite the receipt of a batch this
    /// drain did not apply.
    pub fn commit_drain(
        &self,
        group: AdmittedGroup<'_, GraphShardOwner>,
        batches: &[MutationBatch],
        committed_at_ms: u64,
    ) -> Result<(), String> {
        self.commit_drain_with(group, batches, committed_at_ms, DrainCommit::default())
    }

    /// [`Self::commit_drain`] with what a drain-class group publishes and installs.
    ///
    /// A drain-class group (a coalesced `commit_ops` drain or a maintenance
    /// write) bumps the version of every graph member it applies. Each such
    /// bump is published through the same seam as a caller batch, before the
    /// group commits, so no version bump goes unpublished and a refused
    /// publication aborts the group. A member with no entry in
    /// `drain.materials` publishes [`CommitMaterial::VersionBump`].
    pub fn commit_drain_with(
        &self,
        group: AdmittedGroup<'_, GraphShardOwner>,
        batches: &[MutationBatch],
        committed_at_ms: u64,
        drain: DrainCommit,
    ) -> Result<(), String> {
        // EH-290 phase split: `ledger_finish` is per-batch terminal-metadata
        // bookkeeping, still inside the one shared transaction (no fsync yet).
        // `durability_commit` is sealing every member and ending the group's
        // transaction -- the redb `commit()` call that performs the actual
        // `Durability::Immediate` fsync. See `CommitPhaseTimer`.
        let DrainCommit {
            mut materials,
            install_version,
            kind,
        } = drain;
        let ledger_finish = CommitPhaseTimer::start("ledger_finish");
        let installed_member = match &install_version {
            Some((graph, version)) => Some((self.drain_member_index(batches, graph)?, *version)),
            None => None,
        };
        let mut receipts: Vec<(usize, MutationBatchRecord)> = Vec::new();
        for (index, batch) in batches.iter().enumerate() {
            let Begin::Apply { source_version } = group.begun(index)? else {
                continue;
            };
            let source_version = *source_version;
            // A restore's member installs the published version before its
            // receipt is written, so the receipt names the installed version.
            let receipt = match installed_member {
                Some((member, version)) if member == index => self.mutations.finish_installed(
                    group.member(index)?,
                    batch,
                    None,
                    committed_at_ms,
                    version,
                )?,
                _ => self.mutations.finish(
                    group.member(index)?,
                    batch,
                    None,
                    committed_at_ms,
                    source_version,
                )?,
            };
            if index > 0 {
                receipts.push((index, receipt));
            }
        }
        let publisher = match kind {
            ScopeKind::Graph => self.commit_publisher.get(),
            ScopeKind::Record => None,
        };
        if let Some(publisher) = publisher {
            for (index, receipt) in &receipts {
                let batch = &batches[*index];
                let published = self.graph_of_scope(batch).and_then(|graph| {
                    let material = materials
                        .remove(&graph)
                        .unwrap_or(CommitMaterial::VersionBump);
                    let catalog =
                        crate::redb_store::store_read::read_graph_meta_record(self, &graph)?;
                    self.publish_before_commit(
                        publisher.as_ref(),
                        &graph,
                        batch,
                        material,
                        receipt,
                        catalog,
                    )
                });
                if let Err(error) = published {
                    self.mutations.abort_group(group)?;
                    return Err(error);
                }
            }
        }
        ledger_finish.finish();
        let refs: Vec<&MutationBatch> = batches.iter().collect();
        let durability_commit = CommitPhaseTimer::start("durability_commit");
        let result = self.mutations.commit_group(group, &refs);
        durability_commit.finish();
        result
    }

    /// The graph a drain member's batch was admitted for.
    fn graph_of_scope(&self, batch: &MutationBatch) -> Result<String, String> {
        self.graph_by_scope
            .read()
            .map_err(|_| "graph shard scope cache is poisoned".to_string())?
            .get(&batch.identity.identity_digest().to_hex())
            .cloned()
            .ok_or_else(|| "a drain member's graph scope is not bound on this shard".to_string())
    }

    /// The index in `batches` of the member admitted for `graph`.
    fn drain_member_index(&self, batches: &[MutationBatch], graph: &str) -> Result<usize, String> {
        for (index, batch) in batches.iter().enumerate().skip(1) {
            if self.graph_of_scope(batch)? == graph {
                return Ok(index);
            }
        }
        Err(format!("the drain group has no member for graph {graph}"))
    }

    // -- the two kernel surfaces this shard reaches through ONE call site each --
    //
    // K4's outbox protocol and `graft_scope` are still under dual review, so
    // every shard-side use of them is funnelled through the wrappers below
    // rather than spread across the movers and the backend. A signature change
    // upstream is then a change here, once, instead of at every call site --
    // which is also the right shape independently: both take a bound handle,
    // and resolving a graph name to its bound handle is this type's job.

    /// Subscribe one durable consumer to a graph's outbox stream.
    ///
    /// A precondition of [`Self::outbox_claim`], not a convenience: the
    /// subscription is the durable record of which topic a consumer reads, and
    /// a claim by an unsubscribed consumer is refused rather than silently
    /// treated as "everything".
    pub fn outbox_subscribe(
        &self,
        graph_fname: &str,
        consumer: &str,
        topic: &str,
    ) -> Result<(), String> {
        let handle = self.graph(graph_fname)?;
        self.mutations
            .outbox_subscribe(handle.as_ref(), consumer, topic)
    }

    /// Claim up to `limit` pending outbox rows of one graph for one consumer.
    ///
    /// Selection and lease installation share one transaction, so queue
    /// pressure can delay a claim but never lose one. Fairness -- DESIGN.md's
    /// per-tenant weighted round robin with the 25% consecutive cap -- lives in
    /// the budget, which a sweep carries between graphs and which the kernel
    /// also mirrors durably per `(scope, consumer)` so the cap survives a
    /// restart.
    pub fn outbox_claim(
        &self,
        graph_fname: &str,
        consumer: &str,
        budget: &mut OutboxClaimBudget,
    ) -> Result<OutboxClaimOutcome, String> {
        let handle = self.graph(graph_fname)?;
        self.mutations
            .outbox_claim(handle.as_ref(), consumer, budget)
    }

    /// Acknowledge one lease. The ack IS the cursor advance, in one
    /// transaction: a crash between the two is not representable.
    pub fn outbox_ack(
        &self,
        graph_fname: &str,
        lease: &MutationOutboxLease,
        now_ms: u64,
    ) -> Result<MutationProjectionCursor, String> {
        let handle = self.graph(graph_fname)?;
        self.mutations.outbox_ack(handle.as_ref(), lease, now_ms)
    }

    /// Resolve the old enrichment source by exact record in the replacement
    /// parent's admitted graph member; no node-local delivery lease is used.
    #[cfg(feature = "raft")]
    pub fn outbox_supersede_batch_record(
        &self,
        group: &AdmittedGroup<'_, GraphShardOwner>,
        handle: &ShardHandle,
        consumer: &str,
        record: &MutationOutboxRecord,
        now_ms: u64,
    ) -> Result<MutationProjectionCursor, String> {
        self.mutations.outbox_supersede_in(
            group.member(1)?,
            handle.as_ref(),
            consumer,
            record,
            now_ms,
        )
    }

    /// Read the retained terminal source receipt on an exact Raft retry.
    #[cfg(feature = "raft")]
    pub fn outbox_supersession_receipt_batch_record(
        &self,
        group: &AdmittedGroup<'_, GraphShardOwner>,
        handle: &ShardHandle,
        consumer: &str,
        record: &MutationOutboxRecord,
        original_ms: u64,
    ) -> Result<MutationProjectionCursor, String> {
        self.mutations.outbox_supersession_receipt_in(
            group.member(1)?,
            handle.as_ref(),
            consumer,
            record,
            original_ms,
        )
    }

    /// Give one lease back unacknowledged, so another worker may claim it now
    /// rather than after it expires.
    pub fn outbox_release(
        &self,
        graph_fname: &str,
        lease: &MutationOutboxLease,
    ) -> Result<(), String> {
        let handle = self.graph(graph_fname)?;
        self.mutations.outbox_release(handle.as_ref(), lease)
    }

    /// Expire one consumer's timed-out leases; returns how many were reclaimed.
    pub fn outbox_expire(
        &self,
        graph_fname: &str,
        consumer: &str,
        now_ms: u64,
    ) -> Result<u32, String> {
        let handle = self.graph(graph_fname)?;
        self.mutations
            .outbox_expire(handle.as_ref(), consumer, now_ms)
    }

    /// One consumer's durable projection watermark on one graph.
    pub fn outbox_cursor(
        &self,
        graph_fname: &str,
        consumer: &str,
    ) -> Result<Option<MutationProjectionCursor>, String> {
        let handle = self.graph(graph_fname)?;
        medulla_transaction::outbox_cursor(&self.read(&handle)?, consumer)
    }

    /// One consumer's queue depth, lag and saturation on one graph.
    pub fn outbox_status(
        &self,
        graph_fname: &str,
        consumer: &str,
        now_ms: u64,
    ) -> Result<OutboxStatus, String> {
        let handle = self.graph(graph_fname)?;
        medulla_transaction::outbox_status(&self.read(&handle)?, consumer, now_ms)
    }

    /// Run one owner-only staging transaction under the destination's exact
    /// graft reservation. The source authority digest binds the staged rows to
    /// the source that will later provide Phase B's ledger copy.
    #[cfg(feature = "server")]
    pub fn stage_graft_owner_payload<F>(
        &self,
        source: &Shard,
        graph_fname: &str,
        stage: F,
    ) -> Result<(), String>
    where
        F: for<'cap, 'store> FnOnce(
            &medulla_transaction::GraftOwnerWrite<'cap, 'store, GraphShardOwner>,
        ) -> Result<(), String>,
    {
        let identity = graph_scope_identity(graph_fname)?;
        let destination_handle = self.graph(graph_fname)?;
        let destination =
            GraftDestination::new(self.mutations(), self.kernel(), destination_handle.as_ref());
        let source_digest = hex::encode(source.kernel().owner_authority_digest()?);
        self.mutations.graft_stage_destination_payload(
            &destination,
            &identity,
            &source_digest,
            stage,
        )
    }

    /// Whether this graph carries a durable graft reservation.  The read is
    /// used only to select the owner-only staging path; the subsequent write
    /// re-proves the exact reservation and its source/destination digests.
    #[cfg(feature = "server")]
    pub fn graft_destination_reserved(&self, graph_fname: &str) -> Result<bool, String> {
        let handle = self.graph(graph_fname)?;
        let read = self.read(&handle)?;
        Ok(medulla_transaction::read_batches(&read)?
            .iter()
            .any(|record| {
                record
                    .batch
                    .batch_id
                    .starts_with("kernel.graft/reservation/")
            }))
    }

    /// Re-enter the authenticated graft path for a destination that already
    /// owns a reservation when the source has durably chosen another target.
    ///
    /// The scope-binding check is deliberately before `graph()`: a wrong-target
    /// refusal must not bind an absent destination.  Once a reservation is
    /// proven to exist, `graft_begin` rechecks the source marker while holding
    /// the source writer and invokes the kernel's proof-gated loser cleanup.  A
    /// retained reservation is left fenced as the recovery handle; this helper
    /// never clears it by observation alone.
    #[cfg(feature = "server")]
    pub fn cleanup_wrong_target_reservation(
        &self,
        source: &Shard,
        graph_fname: &str,
        source_handle: &ShardHandle,
        identity: &MutationScopeIdentity,
        retirement: &dyn medulla_storage::OwnerPayloadRetirement<GraphShardOwner>,
    ) -> Result<(), String> {
        if !self.kernel.scope_binding_exists(identity)?
            || !self.graft_destination_reserved(graph_fname)?
        {
            return Ok(());
        }
        let destination_handle = self.graph(graph_fname)?;
        let destination = retiring_graft_destination(self, &destination_handle, retirement);
        let source_digest = hex::encode(source.kernel().owner_authority_digest()?);
        // `graft_destination_reserved` is intentionally broad because import
        // selection only needs to know whether the owner-only path may apply.
        // Cleanup has a destructive catalog side effect, so it must first prove
        // the exact source/target reservation.  An unrelated reservation is a
        // live recovery handle and cannot authorize deleting this graph's
        // catalog.
        if !self
            .mutations()
            .graft_reservation_matches(&destination, identity, &source_digest)?
        {
            return Ok(());
        }
        // `graph_meta` is file-wide and therefore cannot be swept through the
        // graph owner capability.  Reservation admission proved this row was
        // absent; a row observed here is separately staged payload for this
        // graph.  Remove only this graph's catalog entry while the reservation
        // still fences the destination.  If this transaction fails, the
        // source-writer proof below is never attempted and the reservation stays
        // available for retry; a crash after this commit has the same property.
        let remove_staged_catalog = || -> Result<(), String> {
            let has_staged_catalog = {
                let read = self.control_read()?;
                let catalog = read
                    .open_owner_table(crate::redb_store::GRAPH_META)
                    .map_err(|error| error.to_string())?;
                let value = catalog
                    .get(graph_fname)
                    .map_err(|error| error.to_string())?;
                value.is_some()
            };
            if has_staged_catalog {
                crate::redb_store::remove_graph_catalog_row(self, graph_fname)?;
            }
            Ok(())
        };
        remove_staged_catalog()?;
        #[cfg(any(test, feature = "test-support"))]
        if take_graft_catalog_cleanup_fault(graph_fname) {
            return Err("injected failure after durable graft catalog cleanup".to_string());
        }

        let _ = source
            .mutations()
            .graft_begin(source_handle.as_ref(), &destination);

        // The source-writer proof and the destination transaction are the only
        // authority for cancellation.  If either proof was inconclusive, keep
        // the reservation fenced and let the caller return its original
        // wrong-target refusal.
        if self.graft_destination_reserved(graph_fname)? {
            return Ok(());
        }
        Ok(())
    }

    /// Stage owner rows through the unique reservation already held by this
    /// destination.  The kernel authenticates the source digest from that
    /// durable receipt, so the command need not trust an out-of-band source
    /// string.
    #[cfg(feature = "server")]
    pub fn stage_reserved_graft_owner_payload<F>(
        &self,
        graph_fname: &str,
        stage: F,
    ) -> Result<(), String>
    where
        F: for<'cap, 'store> FnOnce(
            &medulla_transaction::GraftOwnerWrite<'cap, 'store, GraphShardOwner>,
        ) -> Result<(), String>,
    {
        let identity = graph_scope_identity(graph_fname)?;
        let destination_handle = self.graph(graph_fname)?;
        let destination =
            GraftDestination::new(self.mutations(), self.kernel(), destination_handle.as_ref());
        let result = self
            .mutations
            .graft_stage_reserved_payload(&destination, &identity, stage);
        #[cfg(all(any(test, feature = "test-support"), feature = "server"))]
        if let Some(barrier) = take_test_barrier(&IMPORT_AFTER_RESERVED_STAGE, graph_fname) {
            // Trip the barrier on BOTH outcomes. It is a rendezvous, not a
            // success signal: the waiting test has already committed to two
            // parties arriving. Skipping it when `result` is an error stranded
            // the test on `Barrier::wait` FOREVER -- an operation that failed
            // was reported as a hang instead of as the assertion failure it is,
            // and a hung test binary silently truncates the whole run. The
            // error still propagates below and fails the test on its merits.
            medulla_kernel::test_rendezvous::meet(&barrier, "import staged-payload rendezvous");
            // The first trip tells the test that the staged transaction has
            // committed; the second keeps this import paused until the
            // competing cleanup has attempted the same graph guard.
            medulla_kernel::test_rendezvous::meet(&barrier, "import staged-payload release");
        }
        result
    }

    /// Seal and commit a group whose ONE graph member carries a caller batch,
    /// handing that member's receipt back.
    ///
    /// [`Self::commit_drain`] is the coalesced form and records no result; a
    /// caller batch has one, and the receipt it produces is what the caller is
    /// waiting for. A member whose admission resolved to [`Begin::Replay`]
    /// already has a durable receipt: it wrote nothing, it must not be
    /// re-finished, and its stored receipt is the answer.
    pub fn commit_batch(
        &self,
        group: AdmittedGroup<'_, GraphShardOwner>,
        batches: &[MutationBatch],
        result_msgpack: Option<Vec<u8>>,
        committed_at_ms: u64,
        publication: Option<CommitPublication<'_>>,
    ) -> Result<CommittedBatch, String> {
        const MEMBER: usize = 1;
        if batches.len() != 2 {
            return Err("a caller batch commits exactly one graph member".to_string());
        }
        if let Begin::Replay(record) = group.begun(MEMBER)? {
            let record = record.as_ref().clone();
            // The control member still has real rows to seal -- the catalog
            // entry and any file-wide row this commit wrote -- so the group
            // commits even though the caller's member replayed.
            self.finish_member(&group, batches, 0, None, committed_at_ms)?;
            let refs: Vec<&MutationBatch> = batches.iter().collect();
            self.mutations.commit_group(group, &refs)?;
            return Ok(CommittedBatch {
                record,
                replayed: true,
            });
        }
        let staged_catalog = match (self.commit_publisher.get(), &publication) {
            (Some(_), Some(publication)) => {
                Self::staged_catalog_record(&group, publication.graph_fname)?
            }
            _ => None,
        };
        self.finish_member(&group, batches, 0, None, committed_at_ms)?;
        let record =
            self.finish_member(&group, batches, MEMBER, result_msgpack, committed_at_ms)?;
        let record =
            record.ok_or_else(|| "admitted caller batch produced no receipt".to_string())?;
        // The ONE publication chokepoint: the receipt is final, the transaction
        // is not committed. A refused publication (a lost fence) aborts the group,
        // so the local write rolls back and the caller is never acked.
        if let (Some(publisher), Some(publication)) = (self.commit_publisher.get(), publication) {
            if let Err(error) = self.publish_before_commit(
                publisher.as_ref(),
                publication.graph_fname,
                publication.caller_batch,
                publication.material,
                &record,
                staged_catalog,
            ) {
                self.mutations.abort_group(group)?;
                return Err(error);
            }
        }
        let refs: Vec<&MutationBatch> = batches.iter().collect();
        self.mutations.commit_group(group, &refs)?;
        Ok(CommittedBatch {
            record,
            replayed: false,
        })
    }

    /// The graph's catalog row as the open group leaves it; `None` when the group
    /// deletes the graph.
    fn staged_catalog_record(
        group: &AdmittedGroup<'_, GraphShardOwner>,
        graph: &str,
    ) -> Result<Option<GraphMetaRecord>, String> {
        group
            .control()
            .open_read_table(crate::redb_store::GRAPH_META)?
            .get(graph)?
            .map(|row| crate::redb_store::store_read::decode_meta_record(graph, row.value()))
            .transpose()
    }

    /// Hand one fresh commit to the publisher. The entry is the caller's batch
    /// (the replay re-commits it, so it must not be the shard-bound copy) with
    /// the receipt's committed version. `staged` is the graph's catalog row as the
    /// commit leaves it; a commit that leaves none deletes the graph.
    fn publish_before_commit(
        &self,
        publisher: &dyn CommitPublisher,
        graph: &str,
        caller_batch: &MutationBatch,
        material: CommitMaterial,
        receipt: &MutationBatchRecord,
        staged: Option<GraphMetaRecord>,
    ) -> Result<(), String> {
        let event = if staged.is_some() {
            ObjectRootEvent::Commit
        } else {
            ObjectRootEvent::Retire
        };
        let catalog = match staged {
            Some(record) => Some(record),
            None => crate::redb_store::store_read::read_graph_meta_record(self, graph)?,
        }
        .ok_or_else(|| {
            format!(
                "{}: graph {graph} has no durable identity row to publish under",
                medulla_types_contract::contract::ServerErrorCode::ObjectGraphIdentityMissing
                    .as_str()
            )
        })?;
        let prior_graph_version =
            crate::redb_store::store_read::read_mutation_graph_version(self, graph)?;
        let entry = BatchSegmentEntry {
            record: MutationBatchRecord {
                batch: caller_batch.clone(),
                identity: caller_batch.identity.clone(),
                status: receipt.status,
                committed_version: receipt.committed_version,
                result_msgpack: receipt.result_msgpack.clone(),
                committed_at_ms: receipt.committed_at_ms,
            },
            material,
        };
        publisher.publish(&PublishedCommit {
            graph_fname: graph,
            catalog: &catalog,
            event,
            graph_version: receipt.committed_version.target().filter(|_| {
                matches!(
                    receipt.committed_version,
                    medulla_mutation_types::mutation_scope::CommittedVersion::Graph { .. }
                )
            }),
            prior_graph_version,
            entry: &entry,
        })
    }

    /// Seal ONE member, returning its receipt. A replayed member is skipped:
    /// re-finishing it would rewrite the receipt of a batch this commit did not
    /// apply.
    fn finish_member(
        &self,
        group: &AdmittedGroup<'_, GraphShardOwner>,
        batches: &[MutationBatch],
        index: usize,
        result_msgpack: Option<Vec<u8>>,
        committed_at_ms: u64,
    ) -> Result<Option<MutationBatchRecord>, String> {
        let Begin::Apply { source_version } = group.begun(index)? else {
            return Ok(None);
        };
        let source_version = *source_version;
        let batch = batches
            .get(index)
            .ok_or_else(|| "admitted scope group has no batch for that member".to_string())?;
        self.mutations
            .finish(
                group.member(index)?,
                batch,
                result_msgpack,
                committed_at_ms,
                source_version,
            )
            .map(Some)
    }

    /// One kernel-issued scoped read bounded to one graph's rows.
    pub fn read(
        &self,
        owner: &OwnedStoreHandle<GraphShardOwner>,
    ) -> Result<ScopedRead<'_, GraphShardOwner>, String> {
        self.kernel.read_scope(owner)
    }

    /// One kernel-issued scoped read on the file's control scope: the graph
    /// catalog, the Raft rows, the cross-shard records and the other key spaces
    /// that belong to the file rather than to any one graph.
    pub fn control_read(&self) -> Result<ScopedRead<'_, GraphShardOwner>, String> {
        self.kernel.read_scope(&self.control)
    }
}

#[cfg(feature = "server")]
pub const FOREIGN_GRAFT_MARKER: &str =
    "graft source carries a marker for a different authority or destination";

/// What the source's durable graft marker says about this destination.
#[cfg(feature = "server")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceGraftMarker {
    /// No graft has begun from the source.
    Absent,
    /// A graft to exactly this (source authority, destination authority) began.
    ForThisDestination,
    /// A graft to another authority or destination began.
    ForAnotherDestination,
}

/// Classify the source's graft marker against this destination.
///
/// The destination's mutation and storage kernels must first prove one
/// authority, since the marker binds the destination by that digest.
#[cfg(feature = "server")]
pub fn source_graft_marker(
    destination: &Shard,
    source: &Shard,
    source_handle: &ShardHandle,
) -> Result<SourceGraftMarker, String> {
    let source_digest = hex::encode(source.kernel().owner_authority_digest()?);
    let destination_storage_digest = destination.kernel.owner_authority_digest()?;
    if destination.mutations().owner_authority_digest()? != destination_storage_digest {
        return Err(
            "graft destination mutation and storage kernels use different authorities".to_string(),
        );
    }
    let destination_digest = hex::encode(destination_storage_digest);
    Ok(
        match source
            .mutations()
            .graft_source_marker(source_handle.as_ref())?
        {
            None => SourceGraftMarker::Absent,
            Some(marker)
                if marker.source == source_digest && marker.destination == destination_digest =>
            {
                SourceGraftMarker::ForThisDestination
            }
            Some(_) => SourceGraftMarker::ForAnotherDestination,
        },
    )
}

/// The graft destination over `handle` that may retire staged owner rows.
#[cfg(feature = "server")]
pub fn retiring_graft_destination<'a>(
    shard: &'a Shard,
    handle: &'a ShardHandle,
    retirement: &'a dyn medulla_storage::OwnerPayloadRetirement<GraphShardOwner>,
) -> GraftDestination<'a, GraphShardOwner> {
    GraftDestination::new(shard.mutations(), shard.kernel(), handle.as_ref())
        .with_owner_payload(retirement)
}

/// Finish a graft whose Phase C already retired the source binding.
///
/// `graph()` is never called on the source here: binding the old name again
/// would resurrect the retired scope. The recovery API authenticates the
/// destination marker and proves the source binding absent from the source
/// kernel directly.
#[cfg(feature = "server")]
pub fn recover_retired_graft(
    destination: &Shard,
    source: &Shard,
    graph_fname: &str,
    source_identity: &MutationScopeIdentity,
) -> Result<GraftedScope, String> {
    let destination_handle = destination.graph(graph_fname)?;
    let graft_destination = GraftDestination::new(
        destination.mutations(),
        destination.kernel(),
        destination_handle.as_ref(),
    );
    let recovered = destination.mutations.graft_recover(
        source.kernel(),
        source_identity,
        &graft_destination,
    )?;
    source.forget_graph(graph_fname, source_identity)?;
    Ok(recovered)
}

/// Authenticate and bind ONE serving scope on a kernel-owned store, generic
/// over the store's owner domain. The proof bytes are the composition root's;
/// the caller supplies only the identity and picks the layout through `D`.
/// Shared by every kernel-owned store this crate binds a scope on -- a graph
/// shard's control/graph scopes here, the KV store's per-namespace scopes, and
/// the blob store's per-(tenant, resource) scopes -- which differ only in
/// which [`OwnerDomain`] they authenticate against.
pub fn bind_scope<D: OwnerDomain>(
    kernel: &StorageKernel,
    scope: &MutationScopeIdentity,
) -> Result<Arc<OwnedStoreHandle<D>>, String> {
    let authority = medulla_kernel::store_authority::process_authority();
    let grant = kernel.authenticate_scope::<D>(
        authority.as_ref(),
        scope.clone(),
        authority.principal().to_string(),
        &authority.proof(),
    )?;
    kernel.bind_serving_scope(grant, 0).map(Arc::new)
}

/// Parse and admit the `MEDULLA_STORAGE_BACKEND` setting: unset or `local` is the
/// redb default; anything else is a JSON [`StorageBackendSpec`]. Refusals are
/// typed and name their reason; a valid `object_store` spec is admitted here and
/// opened by the served open path (MEDULLA-OBJECT-STORAGE-BACKEND-R002.1).
/// An unknown variant refuses as `STORAGE_BACKEND_UNKNOWN` (MEDULLA-ENGINE-PARITY-R019.1).
pub fn admit_backend_setting(setting: Option<&str>) -> Result<(), String> {
    use medulla_storage_backend_spec::StorageBackendSpec;
    let spec = StorageBackendSpec::from_setting(setting)
        .map_err(|e| format!("STORAGE_BACKEND_UNKNOWN: {e:?}"))?;
    spec.admit().map_err(|r| match r.wire_code() {
        Some(code) => format!("{code}: {r:?}"),
        None => format!("storage_backend_refused: {r:?}"),
    })
}

/// The bootstrap sequence shared by every kernel-owned store this crate opens:
/// open the file if it exists, else create it; split the kernel into its read
/// half and its one mutation authority; wrap that authority in a
/// [`MutationKernel`]; authenticate and bind the store's one bootstrap/control
/// scope; and run that scope's ledger bootstrap. A graph shard's file control
/// scope and the KV store's cross-namespace bootstrap scope both start this
/// way, diverging only afterward in what else the caller's struct holds.
pub fn open_kernel_owned_store<D: OwnerDomain>(
    path: &Path,
    physical_name: &str,
    scope_identity: &MutationScopeIdentity,
) -> Result<(StorageKernel, MutationKernel, Arc<OwnedStoreHandle<D>>), String> {
    open_kernel_owned_store_with::<D>(
        path,
        physical_name,
        scope_identity,
        StoreOpenOptions::default(),
    )
}

/// [`open_kernel_owned_store`] under explicit open options.
pub fn open_kernel_owned_store_with<D: OwnerDomain>(
    path: &Path,
    physical_name: &str,
    scope_identity: &MutationScopeIdentity,
    options: StoreOpenOptions,
) -> Result<(StorageKernel, MutationKernel, Arc<OwnedStoreHandle<D>>), String> {
    let started = std::time::Instant::now();
    let physical = PhysicalStoreIdentity::new(physical_name)?;
    let existed = path.exists();
    // A fresh file binds its control scope inside the single create commit
    // (MEDULLA-DURABLE-KERNEL-R006.1); the bind below then finds it current.
    let kernel = if existed {
        StorageKernel::open_owner_with::<D>(path, physical, None, options)
    } else {
        StorageKernel::create_owner_bound_with::<D>(
            path,
            physical,
            None,
            &[(scope_identity.clone(), 0)],
            options,
        )
    }?;
    let kernel_elapsed = started.elapsed();
    let report = kernel.open_report();
    let (kernel, authority) = kernel.into_read_and_mutation_authority()?;
    let mutations = MutationKernel::new(authority);
    let bind_started = std::time::Instant::now();
    let bound = bind_scope::<D>(&kernel, scope_identity)?;
    let bind_elapsed = bind_started.elapsed();
    let ledger_started = std::time::Instant::now();
    mutations.bootstrap_ledger(&bound)?;
    tracing::info!(
        store = %path.display(),
        existed,
        recovery_scan_skipped = report.recovery_scan_skipped,
        file_open_ms = report.file_open.as_millis() as u64,
        table_validation_ms = report.table_validation.as_millis() as u64,
        recovery_ms = report.recovery.as_millis() as u64,
        kernel_ms = kernel_elapsed.as_millis() as u64,
        bind_ms = bind_elapsed.as_millis() as u64,
        ledger_ms = ledger_started.elapsed().as_millis() as u64,
        total_ms = started.elapsed().as_millis() as u64,
        "redb: store opened in {:?} (kernel {:?}, bind {:?}, ledger {:?})",
        started.elapsed(),
        kernel_elapsed,
        bind_elapsed,
        ledger_started.elapsed(),
    );
    medulla_kernel::metrics::process().store_open(
        &[
            ("file_open", report.file_open.as_secs_f64()),
            ("table_validation", report.table_validation.as_secs_f64()),
            ("recovery", report.recovery.as_secs_f64()),
            ("bind", bind_elapsed.as_secs_f64()),
            ("ledger", ledger_started.elapsed().as_secs_f64()),
            ("total", started.elapsed().as_secs_f64()),
        ],
        if !existed {
            "created"
        } else if report.recovery_scan_skipped {
            "skipped_clean_marker"
        } else {
            "ran"
        },
    );
    Ok((kernel, mutations, bound))
}

/// What one committed caller batch produced.
///
/// `replayed` is the kernel's answer, not a pre-check the shard ran first: an
/// exact retry resolves to [`Begin::Replay`] at admission and its durable
/// receipt IS the result, so there is no second idempotency authority to
/// consult and no window between checking and committing.
pub struct CommittedBatch {
    pub record: MutationBatchRecord,
    pub replayed: bool,
}

/// What a drain-class commit publishes and installs
/// ([`Shard::commit_drain_with`]).
#[derive(Default)]
pub struct DrainCommit {
    /// The material each graph member's published entry carries, by graph.
    pub materials: BTreeMap<String, CommitMaterial>,
    /// A restore install: after the member for this graph is finished, its
    /// authoritative graph version is raised to this value.
    pub install_version: Option<(String, u64)>,
    /// What the members of the group are.
    pub kind: ScopeKind,
}

impl DrainCommit {
    /// A commit of rows that need no material, for members of `kind`.
    pub fn of(kind: ScopeKind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }
}

/// What a scope of a shard file is. The writer states it: the durable key of a long name is a
/// digest and does not tell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScopeKind {
    /// A graph. With an object store configured, each of its commits is published to its root.
    #[default]
    Graph,
    /// A read-audit chain or an observer log. It has no catalog row and no root, and is committed
    /// in this store only.
    Record,
}

/// The owner-row writes of one admitted scope group, addressable by graph.
///
/// Replaces the `wtx: &redb::WriteTransaction` the shard used to thread through
/// every row helper. The substitution at each row access is mechanical:
///
/// ```text
/// wtx.open_table(NODES)      ->  w.graph(g)?.open_scoped_table(NODES)   // 41 scope-prefixed
/// wtx.open_table(RAFT_LOG)   ->  w.control().open_table(RAFT_LOG)       // 12 file-wide
/// ```
///
/// **Table-handle discipline.** Holding several members' owner writes at once is
/// fine -- they open no tables by themselves -- but `redb` refuses to open one
/// table twice in a transaction while the first handle is alive. Two graph
/// members writing `nodes` must therefore open it in turn: finish one graph's
/// row work, drop its tables, then start the next. The per-graph loop the
/// coalesced write path uses does exactly that.
pub struct ShardWrite<'g> {
    control: AdmittedOwnerWrite<'g, GraphShardOwner>,
    graphs: BTreeMap<String, AdmittedOwnerWrite<'g, GraphShardOwner>>,
    /// The graphs whose batch may write governance records (MEDULLA-IDENTITY-R760.8).
    record_writers: BTreeMap<String, RecordWrites>,
    /// Whose write the batch of each graph is, and when it was made.
    vector_writers: BTreeMap<String, (String, u64)>,
}

/// Whose write `batch` is and when, as a declaration made by its first vector names it
/// (MEDULLA-FEDERATED-QUERY-R039.1.8).
pub fn vector_writer_of(batch: &MutationBatch) -> Option<VectorWriter<'_>> {
    let by = batch
        .outbox
        .iter()
        .find_map(|intent| intent.headers.get(MUTATION_ACTOR_HEADER))?;
    Some(VectorWriter {
        by,
        at_ms: batch.created_at_ms,
    })
}

impl<'g> ShardWrite<'g> {
    /// Open the owner-row admission of every member of `group`.
    ///
    /// `members[i]` is the `(graph_fname, handle, batch)` that member `i + 1`
    /// was admitted with -- member 0 is always the control member -- and
    /// `control` is the control member's own handle and batch. The kernel has
    /// already bound each member to its scope; this only opens the owner-row
    /// gate on each, which is what `open_scoped_table` and `open_table` require.
    pub fn open(
        shard: &Shard,
        group: &'g AdmittedGroup<'g, GraphShardOwner>,
        members: &[(String, ShardHandle)],
        batches: &[MutationBatch],
    ) -> Result<Self, String> {
        if batches.len() != members.len() + 1 {
            return Err("admitted scope group and its batches disagree on length".to_string());
        }
        let control = group.control().owner_rows(shard.control(), &batches[0])?;
        let mut graphs = BTreeMap::new();
        let mut record_writers = BTreeMap::new();
        let mut vector_writers = BTreeMap::new();
        for (index, (graph, handle)) in members.iter().enumerate() {
            record_writers.insert(graph.clone(), batches[index + 1].record_writes());
            if let Some(writer) = vector_writer_of(&batches[index + 1]) {
                vector_writers.insert(graph.clone(), (writer.by.to_string(), writer.at_ms));
            }
            let write = group
                .member(index + 1)?
                .owner_rows(handle, &batches[index + 1])?;
            if graphs.insert(graph.clone(), write).is_some() {
                return Err("an admitted scope group may not repeat a graph".to_string());
            }
        }
        Ok(Self {
            control,
            graphs,
            record_writers,
            vector_writers,
        })
    }

    /// Whose write the batch admitted on `graph_fname` is.
    pub fn vector_writer(&self, graph_fname: &str) -> Option<VectorWriter<'_>> {
        self.vector_writers
            .get(graph_fname)
            .map(|(by, at_ms)| VectorWriter { by, at_ms: *at_ms })
    }

    /// What the batch admitted on `graph_fname` may write (MEDULLA-IDENTITY-R760.8, R760.24).
    pub fn record_writes(&self, graph_fname: &str) -> RecordWrites {
        self.record_writers
            .get(graph_fname)
            .copied()
            .unwrap_or_default()
    }

    /// The control member's owner-row write: the 12 file-wide shard tables.
    pub fn control(&self) -> &AdmittedOwnerWrite<'g, GraphShardOwner> {
        &self.control
    }

    /// One graph member's owner-row write: the 41 scope-prefixed shard tables,
    /// bounded to that graph's rows by the capability, not by an argument.
    pub fn graph(
        &self,
        graph_fname: &str,
    ) -> Result<&AdmittedOwnerWrite<'g, GraphShardOwner>, String> {
        self.graphs
            .get(graph_fname)
            .ok_or_else(|| format!("'{graph_fname}' is not a member of this admitted scope group"))
    }

    /// The graphs this group carries, in deterministic order.
    pub fn graphs(&self) -> impl Iterator<Item = &str> {
        self.graphs.keys().map(String::as_str)
    }

    /// Close every member's owner-row admission. Dropping one unfinished
    /// poisons the shared transaction, so this is not optional.
    pub fn finish(self) -> Result<(), String> {
        for (_, write) in self.graphs {
            write.finish_owner()?;
        }
        self.control.finish_owner()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redb_store::GRAPH_META;
    use crate::redb_store::NODES;
    use crate::redb_store::RAFT_LOG;
    use medulla_mutation_types::mutation_scope::{
        DurabilityDomain, MutationSurface, MUTATION_BATCH_VERSION,
    };
    use medulla_protocol_types::mutation_batch::{
        authority_scope_for, MutationOperation, VersionExpectation,
    };
    use medulla_protocol_types::protocol::Method;
    use redb::ReadableTable;

    fn temp_path(tag: &str) -> std::path::PathBuf {
        crate::redb_store::temp_path("medulla-shard-seam", tag)
    }

    fn members(shard: &Shard, graphs: &[&str]) -> Vec<(String, ShardHandle)> {
        let names: Vec<String> = graphs.iter().map(|g| (*g).to_string()).collect();
        let handles = shard.graph_handles(&names).unwrap();
        names.into_iter().zip(handles).collect()
    }

    #[test]
    fn control_maintenance_reused_label_admits_at_the_current_version() {
        let path = temp_path("control-reused-label");
        let shard = Shard::open(&path).unwrap();
        let mut claims = Vec::new();
        for _ in 0..2 {
            let (group, batches) = shard.admit_maintenance(&[], "reused-caller-key").unwrap();
            assert!(matches!(group.begun(0).unwrap(), Begin::Apply { .. }));
            claims.push(batches[0].idempotency_key().to_string());
            ShardWrite::open(&shard, &group, &[], &batches)
                .unwrap()
                .finish()
                .unwrap();
            shard.commit_drain(group, &batches, 0).unwrap();
        }
        assert_ne!(claims[0], claims[1]);
        drop(shard);
        let _ = std::fs::remove_file(path);
    }

    /// The seam end to end: N graph members plus the control member write their
    /// own rows through ONE admitted group, and every row is durable together.
    ///
    /// This is the property `commit_ops` exists for -- "one fsync, N notified",
    /// with the Raft entry riding the same fsync as the graph rows -- expressed
    /// through the kernel instead of through a raw `WriteTransaction`, and
    /// admitted at each member's in-lock version.
    #[test]
    fn a_group_writes_every_graphs_rows_and_the_control_rows_in_one_transaction() {
        let path = temp_path("group");
        let shard = Shard::open(&path).unwrap();
        let members = members(&shard, &["graph-a", "graph-b"]);
        let (group, batches) = shard.admit_drain(&members, "drain-1").unwrap();

        let write = ShardWrite::open(&shard, &group, &members, &batches).unwrap();
        // One graph's tables at a time: `redb` refuses a second open of a table
        // whose first handle is still alive, and every graph member writes the
        // same `nodes` table.
        for (graph, _) in &members {
            let mut nodes = write
                .graph(graph)
                .unwrap()
                .open_scoped_table(NODES)
                .unwrap();
            nodes
                .insert((graph.as_str(), "n1"), b"row".as_slice())
                .unwrap();
        }
        write
            .control()
            .open_table(RAFT_LOG)
            .unwrap()
            .insert((1u64, 1u64), b"entry".as_slice())
            .unwrap();
        assert_eq!(
            write.graphs().collect::<Vec<_>>(),
            vec!["graph-a", "graph-b"]
        );
        write.finish().unwrap();

        shard.commit_drain(group, &batches, 2).unwrap();
        drop(shard);

        // Reopen: every member's rows survived the one commit, each reachable
        // only through the scope that owns it.
        let shard = Shard::open(&path).unwrap();
        for (graph, _) in &members {
            let handle = shard.graph(graph).unwrap();
            let read = shard.read(&handle).unwrap();
            let nodes = read.scoped_owner_table(NODES).unwrap();
            assert!(
                nodes.get((graph.as_str(), "n1")).unwrap().is_some(),
                "{graph} lost its row"
            );
            assert!(
                nodes.get(("graph-other", "n1")).is_err(),
                "{graph}'s scope reached another graph's rows"
            );
        }
        let control = shard.control_read().unwrap();
        assert!(control
            .open_owner_table(RAFT_LOG)
            .unwrap()
            .get((1u64, 1u64))
            .unwrap()
            .is_some());
        let _ = std::fs::remove_file(&path);
    }

    /// Each member advances its OWN version, and the next drain is admitted at
    /// the version the previous one produced -- resolved in-lock, not carried
    /// from a read the caller took before the transaction existed (G2-B1).
    #[test]
    fn each_drain_is_admitted_at_the_version_the_previous_drain_produced() {
        let path = temp_path("versions");
        let shard = Shard::open(&path).unwrap();
        let members = members(&shard, &["graph-a"]);

        let mut seen = Vec::new();
        for attempt in 0..3 {
            let drain_id = format!("drain-{attempt}");
            let (group, batches) = shard.admit_drain(&members, &drain_id).unwrap();
            seen.push(batches[1].version_expectation);
            let write = ShardWrite::open(&shard, &group, &members, &batches).unwrap();
            write
                .graph("graph-a")
                .unwrap()
                .open_scoped_table(NODES)
                .unwrap()
                .insert(("graph-a", "n1"), b"row".as_slice())
                .unwrap();
            write.finish().unwrap();
            shard.commit_drain(group, &batches, 2).unwrap();
        }
        assert_eq!(
            seen,
            vec![
                VersionExpectation::Graph(0),
                VersionExpectation::Graph(1),
                VersionExpectation::Graph(2),
            ]
        );
        let _ = std::fs::remove_file(&path);
    }

    /// The catalog is readable on the scope that exists before any graph is
    /// known -- the boot scan's precondition (G2-B2).
    #[test]
    fn the_control_scope_enumerates_the_catalog_before_any_graph_is_bound() {
        let path = temp_path("catalog");
        let shard = Shard::open(&path).unwrap();
        let control = shard.control_read().unwrap();
        // Enumerable, not merely openable: the scan needs `iter`, which only the
        // raw `ReadOnlyTable` a file-wide owner table yields can provide.
        assert_eq!(
            control
                .open_owner_table(GRAPH_META)
                .unwrap()
                .iter()
                .unwrap()
                .count(),
            0
        );
        // The same table through a graph scope is refused, so the catalog has
        // exactly one reader class.
        let handle = shard.graph("graph-a").unwrap();
        let read = shard.read(&handle).unwrap();
        assert!(read.open_owner_table(GRAPH_META).is_err());
        assert!(read.scoped_owner_table(GRAPH_META).is_err());
        let _ = std::fs::remove_file(&path);
    }

    /// A caller cannot bind the file's own control scope as if it were a graph.
    #[test]
    fn the_reserved_control_name_is_not_a_bindable_graph() {
        let path = temp_path("reserved");
        let shard = Shard::open(&path).unwrap();
        assert!(shard.graph(GRAPH_SHARD_CONTROL_GRAPH).is_err());
        let _ = std::fs::remove_file(&path);
    }

    /// A complete caller envelope must not smuggle the shard's internal tenant
    /// through the request boundary and then get rewritten as a graph member.
    #[test]
    fn complete_caller_envelope_rejects_the_reserved_shard_tenant() {
        let path = temp_path("reserved-caller");
        let shard = Shard::open(&path).unwrap();
        let handle = shard.graph("graph-a").unwrap();
        let identity = MutationScopeIdentity::fixed_graph(
            GRAPH_SHARD_TENANT,
            "graph-a",
            COMPILED_BATCH_INCARNATION,
        )
        .unwrap();
        let actor = format!("principal:sha256:{}", "a".repeat(64));
        let mut batch = MutationBatch {
            graph_owner_tenant: None,
            schema_version: MUTATION_BATCH_VERSION,
            batch_id: "reserved-caller-batch".to_string(),
            envelope: super::super::fixture_operation_envelope(
                &identity,
                &actor,
                42,
                "reserved-caller-idem",
            ),
            identity,
            placement_epoch: 0,
            version_expectation: VersionExpectation::Graph(0),
            fencing_token: None,
            authoritative_state: None,
            operations: vec![MutationOperation {
                ordinal: 0,
                surface: MutationSurface::Graph,
                domain: DurabilityDomain::GraphRows,
                method: Method::AddNode {
                    node_id: "node-a".to_string(),
                    properties_msgpack: Vec::new(),
                },
            }]
            .into(),
            outbox: Default::default(),
            created_at_ms: 1,
        };
        batch
            .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
                [1_u8; 32],
            ))
            .unwrap();

        let error = bind_caller_batch(handle.as_ref(), "graph-a", &batch).unwrap_err();
        assert!(error.contains("reserved scope tenant"), "got: {error}");
        let _ = std::fs::remove_file(&path);
    }

    /// A complete caller envelope must retain the logical authority contract:
    /// a sanitized physical spelling in a non-reserved caller tenant is
    /// rejected before the batch can be rebound onto the shard scope.
    #[test]
    fn complete_caller_envelope_rejects_physical_spelling_before_rebind() {
        let path = temp_path("physical-caller");
        let shard = Shard::open(&path).unwrap();
        let logical_identity = MutationScopeIdentity::fixed_graph(
            "tenant-a",
            "tenant:scope",
            COMPILED_BATCH_INCARNATION,
        )
        .unwrap();
        let malformed_identity = MutationScopeIdentity::fixed_graph(
            "tenant-a",
            "tenant~3ascope",
            COMPILED_BATCH_INCARNATION,
        )
        .unwrap();
        let physical_graph = crate::redb_store::sanitize("tenant~3ascope");
        let handle = shard.graph(&physical_graph).unwrap();
        let actor = format!("principal:sha256:{}", "a".repeat(64));
        let mut batch = MutationBatch {
            graph_owner_tenant: None,
            schema_version: MUTATION_BATCH_VERSION,
            batch_id: "physical-caller-batch".to_string(),
            envelope: super::super::fixture_operation_envelope(
                &logical_identity,
                &actor,
                43,
                "physical-caller-idem",
            ),
            identity: logical_identity,
            placement_epoch: 0,
            version_expectation: VersionExpectation::Graph(0),
            fencing_token: None,
            authoritative_state: None,
            operations: vec![MutationOperation {
                ordinal: 0,
                surface: MutationSurface::Graph,
                domain: DurabilityDomain::GraphRows,
                method: Method::AddNode {
                    node_id: "node-a".to_string(),
                    properties_msgpack: Vec::new(),
                },
            }]
            .into(),
            outbox: Default::default(),
            created_at_ms: 1,
        };
        batch
            .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
                [1_u8; 32],
            ))
            .unwrap();
        batch.identity = malformed_identity;

        let error = bind_caller_batch(handle.as_ref(), &physical_graph, &batch).unwrap_err();
        assert!(
            error.contains("canonical ASCII identifier alphabet"),
            "got: {error}"
        );
        let _ = std::fs::remove_file(&path);
    }
    /// A request-bound logical identity must not be reinterpreted as an
    /// already-sanitized physical key merely because it contains `~xx`.
    #[test]
    fn caller_physical_spelling_is_rejected_before_shard_rebind() {
        let identity = MutationScopeIdentity::fixed_graph(
            "tenant-a",
            "tenant~3ascope",
            COMPILED_BATCH_INCARNATION,
        )
        .unwrap();
        let error = authority_scope_for(&identity).unwrap_err();
        assert!(
            error.contains("canonical ASCII identifier alphabet"),
            "got: {error}"
        );
    }

    /// A logical graph name may contain punctuation that the shard's physical
    /// key escapes. The owner-row scope remains that physical key across a
    /// restart, while the authority boundary records the complete physical
    /// spelling in its internal subject namespace without widening `ResourceId`
    /// to admit `~`.
    #[test]
    fn escaped_graph_key_keeps_rows_and_authority_scope_across_reopen() {
        let path = temp_path("escaped-reopen");
        let physical = crate::redb_store::sanitize("tenant:scope");
        assert_eq!(physical, "tenant~3ascope");

        {
            let shard = Shard::open(&path).unwrap();
            let members = members(&shard, &[physical.as_str()]);
            let (group, batches) = shard.admit_drain(&members, "drain-escaped").unwrap();
            let medulla_protocol_types::mutation_batch::MutationEnvelope::Maintenance(maintenance) =
                &batches[1].envelope
            else {
                panic!("shard drain must use a maintenance envelope");
            };
            assert_eq!(
                maintenance.subject.as_str(),
                "physical:74656e616e747e336173636f7065"
            );
            let write = ShardWrite::open(&shard, &group, &members, &batches).unwrap();
            write
                .graph(&physical)
                .unwrap()
                .open_scoped_table(NODES)
                .unwrap()
                .insert((physical.as_str(), "n1"), b"row".as_slice())
                .unwrap();
            write.finish().unwrap();
            shard.commit_drain(group, &batches, 2).unwrap();
        }

        {
            let shard = Shard::open(&path).unwrap();
            let handle = shard.graph(&physical).unwrap();
            let read = shard.read(&handle).unwrap();
            assert!(read
                .scoped_owner_table(NODES)
                .unwrap()
                .get((physical.as_str(), "n1"))
                .unwrap()
                .is_some());
        }

        let _ = std::fs::remove_file(&path);
    }

    /// `MAX_SHARD_GROUP_GRAPHS` is the kernel's own bound, not a guess.
    ///
    /// Asserted by admitting a group of exactly that many graph members and
    /// then one more, because `medulla-storage`'s `MAX_SCOPE_GROUP_MEMBERS` is
    /// private: if the kernel's budget moved, one of these two halves would
    /// fail.
    #[test]
    fn the_group_budget_matches_the_kernels_own_bound() {
        let path = temp_path("budget");
        let shard = Shard::open(&path).unwrap();
        let names: Vec<String> = (0..=MAX_SHARD_GROUP_GRAPHS)
            .map(|i| format!("graph-{i}"))
            .collect();
        let handles = shard.graph_handles(&names).unwrap();
        let all: Vec<(String, ShardHandle)> = names.into_iter().zip(handles).collect();

        let full = shard.admit_drain(&all[..MAX_SHARD_GROUP_GRAPHS], "drain-full");
        assert!(full.is_ok(), "{:?}", full.as_ref().err());
        shard.mutations().abort_group(full.unwrap().0).unwrap();

        let over = shard.admit_drain(&all, "drain-over");
        assert_eq!(
            over.err().as_deref(),
            Some("admitted scope group exceeds its member budget")
        );
        let _ = std::fs::remove_file(&path);
    }

    /// A burst wider than one group flushes in chunks, deterministically.
    #[test]
    fn a_burst_wider_than_one_group_flushes_in_chunks() {
        let graphs: Vec<usize> = (0..MAX_SHARD_GROUP_GRAPHS * 2 + 7).collect();
        let chunks = chunk_graphs(&graphs);
        assert_eq!(chunks.len(), 3);
        assert_eq!(
            chunks.iter().map(Vec::len).collect::<Vec<_>>(),
            vec![MAX_SHARD_GROUP_GRAPHS, MAX_SHARD_GROUP_GRAPHS, 7]
        );
        // Order preserving: replicas that drained the same burst chunk it the
        // same way and apply the chunks in the same order.
        assert_eq!(chunks.concat(), graphs);
        assert!(chunk_graphs::<usize>(&[]).is_empty());
    }
}

#[cfg(test)]
mod backend_setting_tests {
    use super::admit_backend_setting;

    #[test]
    fn backend_setting_local_default_and_typed_refusals() {
        assert!(admit_backend_setting(None).is_ok());
        assert!(admit_backend_setting(Some("local")).is_ok());
        let unknown = admit_backend_setting(Some(r#"{"variant":"tape"}"#)).unwrap_err();
        assert!(unknown.starts_with("STORAGE_BACKEND_UNKNOWN"));
        let unbound = admit_backend_setting(Some(r#"{"variant":"object_store"}"#)).unwrap_err();
        assert!(unbound.contains("MissingSecretRef"), "{unbound}");
    }
}
