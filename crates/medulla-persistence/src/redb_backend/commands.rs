use super::*;
use medulla_transaction::{OutboxClaimBudget, OutboxClaimOutcome};
use tokio::sync::oneshot;

use medulla_mutation_types::mutation_scope::MutationOutboxLease;
use medulla_mutation_types::mutation_scope::MutationProjectionCursor;
use medulla_protocol_types::change_envelope::ChangeEnvelope;
use medulla_protocol_types::mutation_batch::MutationBatch;
use medulla_protocol_types::mutation_batch::MutationBatchCommit;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::change_envelope::ChangeEnvelopeCommit;
use medulla_protocol_types_result_contract::support_04::GraphType;
#[cfg(any(feature = "compute-dist", feature = "matview"))]
use medulla_store::redb_store::MatViewScanResult;
use medulla_store::redb_store::XshardDecisionScan;
use medulla_store::redb_store::XshardPrepareScan;

/// Boxed payload of a [`Cmd::CrossModalCommit`] (CONCEPT:MEDULLA-KG.txn.reader-never-sees-node + MEDULLA-360). Holds ONE
/// graph's full multi-modal write-set — graph methods (incl. lowered OWL-axiom /
/// SPARQL-CONSTRUCT triples), vector upserts, blob-refs, and time-series measurement
/// batches — all of which land in ONE `WriteTransaction`.
pub struct CrossModalPayload {
    pub(crate) graph: String,
    pub(crate) methods: Vec<Method>,
    pub(crate) vectors: Vec<(String, Vec<f32>)>,
    pub(crate) blob_refs: Vec<(String, String)>,
    pub(crate) measurements: Vec<medulla_store::MeasurementBatch>,
}

/// Boxed payload for one authoritative MutationBatch writer command.  Keeping
/// the complete batch together is what prevents queue pressure from splitting a
/// logical Commit into independently acknowledged records.
pub struct MutationBatchPayload {
    pub(crate) graph: String,
    pub(crate) batch: MutationBatch,
    pub(crate) authoritative_state_msgpack: Option<Vec<u8>>,
    /// The ordered segments of a staged delta (MEDULLA-DURABLE-KERNEL-R879.2); exclusive with
    /// `authoritative_state_msgpack`.
    pub(crate) staged_segments: Option<medulla_kernel::graph_delta::StagedDeltaHandle>,
    pub(crate) result_msgpack: Option<Vec<u8>>,
    pub(crate) committed_at_ms: u64,
    /// The counted write this batch is (MEDULLA-IDENTITY-R700.7), applied in the batch's own
    /// transaction.
    pub(crate) write_count: Option<medulla_store::redb_store::write_ledger::WriteCount>,
    /// Whether this commit should append audit-chain entries. Only meaningful
    /// when `authoritative_state_msgpack` is `Some`; `commit_mutation_batch`
    /// (compact-row, `authoritative_state_msgpack: None`) always stamps `true`
    /// here since that path gates audit per-operation from the (identity-
    /// preserving) method itself. See `redb_store::commit_mutation_batch_inner`'s
    /// doc comment.
    pub(crate) audited: bool,
    /// The ORIGIN method of the staged rows (MEDULLA-UNIFIED-DATA-PLANE-R030.4), for the
    /// same reason `audited` exists: the compiled receipt names no method, and the
    /// durable row applier judges the same-as guard against this origin. `None` unless
    /// the commit is a staged delta of a served method.
    pub(crate) origin_method: Option<&'static str>,
    /// The batch is already bound to this store (an archived record replayed on restore):
    /// the writer proves the binding and skips the caller-binding step. Only the compact
    /// commit reads it.
    pub(crate) pre_bound: bool,
}

/// One writer command for a cross-modal universal batch. It carries the coordinator
/// record and result so modality rows and status/fence/idempotency/outbox share the
/// exact same fsync point.
pub struct CrossModalBatchPayload {
    pub(crate) graph: String,
    pub(crate) batch: MutationBatch,
    pub(crate) methods: Vec<Method>,
    pub(crate) vectors: Vec<(String, Vec<f32>)>,
    pub(crate) blob_refs: Vec<(String, String)>,
    pub(crate) measurements: Vec<medulla_store::MeasurementBatch>,
    pub(crate) result_msgpack: Option<Vec<u8>>,
    pub(crate) committed_at_ms: u64,
    /// The counted write this batch is (MEDULLA-IDENTITY-R700.7).
    pub(crate) write_count: Option<medulla_store::redb_store::write_ledger::WriteCount>,
}

pub struct ChangeEnvelopePayload {
    pub(crate) graph: String,
    pub(crate) envelope: ChangeEnvelope,
    pub(crate) committed_at_ms: u64,
    /// The counted write this envelope is (MEDULLA-IDENTITY-R700.7).
    pub(crate) write_count: Option<medulla_store::redb_store::write_ledger::WriteCount>,
    pub(crate) source_budget:
        Option<medulla_store::redb_store::enrichment_budget::SourceBudgetAuthority>,
    /// The clock of the request and the moment it was sent (MEDULLA-TYPED-PACKS-R106.35).
    pub(crate) sent: SentUnder,
}

/// Payload of a [`Cmd::ChangeEnvelopesCommit`] — a batch of governed envelopes that
/// all target `graph`, committed in ONE shard transaction.
pub struct ChangeEnvelopesPayload {
    pub(crate) graph: String,
    pub(crate) envelopes: Vec<ChangeEnvelope>,
    pub(crate) committed_at_ms: u64,
    /// The counted write of the request; each envelope committed is one write.
    pub(crate) write_count: Option<medulla_store::redb_store::write_ledger::WriteCount>,
    /// The clock of the request and the moment it was sent (MEDULLA-TYPED-PACKS-R106.35).
    pub(crate) sent: SentUnder,
}

/// The clock a command was sent under, and when.
pub struct SentUnder {
    clock: Option<Arc<medulla_kernel::commit_clock::CommitClock>>,
    at: std::time::Instant,
}

impl SentUnder {
    pub(crate) fn now() -> Self {
        Self {
            clock: medulla_kernel::commit_clock::current(),
            at: std::time::Instant::now(),
        }
    }

    /// Run the `work` of the writer thread and note how long it waited and took.
    pub(crate) fn write<T>(self, work: impl FnOnce() -> T) -> T {
        use medulla_kernel::commit_clock::{note, on_this_thread, Stage};
        on_this_thread(self.clock, || {
            note(Stage::Queue, self.at.elapsed());
            let began = std::time::Instant::now();
            let done = work();
            note(Stage::Write, began.elapsed());
            done
        })
    }
}

/// How often a stop that waits for a shard writer says so in the log.
pub(super) const SHARD_CLOSE_PROGRESS: std::time::Duration = std::time::Duration::from_secs(10);

/// A bounded page request over one graph's durable rows — every
/// [`Cmd::ReadGraphDumpPage`] field except the routing `graph` name and the
/// reply channel. Boxed inside the command so an unsent `Cmd` (returned whole
/// inside a channel `SendError`) stays small.
pub struct PageQuery {
    pub(crate) node_offset: usize,
    pub(crate) edge_offset: usize,
    pub(crate) node_after: Option<String>,
    pub(crate) edge_after: Option<(String, String, u32)>,
    pub(crate) page_size: usize,
}

/// One write command handed to the off-reactor thread. A `Mutation` carries the
/// graph file-name + the applied method; the thread translates it into row writes
/// inside the current group-commit transaction.
pub enum Cmd {
    Mutation {
        graph: String,
        method: Box<Method>,
        /// The counted write this op is (MEDULLA-IDENTITY-R700.7): applied in the same group
        /// commit transaction as the op, so the write-day bump is part of the write's own commit.
        write_count: Option<medulla_store::redb_store::write_ledger::WriteCount>,
        /// The writer fires this oneshot after the
        /// `WriteTransaction` carrying this op has durably committed, so the awaiting
        /// dispatch task only acks the client once the write is on disk. Many such
        /// senders ride the SAME group-commit batch — one fsync, N notified writers.
        /// `Err` is sent if that op's commit failed (dispatch → ERROR response).
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Durably persist a graph's identity row (`graph_meta`) so authoritative
    /// `load_all` recovers the graph under its real name/type. Carries a completion
    /// oneshot (commit-before-ack semantics).
    RegisterGraph {
        graph: String,
        name: String,
        graph_type: GraphType,
        owner: Option<String>,
        /// The incarnation another store records for the graph; the row takes it.
        incarnation: Option<String>,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Restore one graph's rows from the object root and install the graph
    /// version the root records for them: the row pages of a version-zero
    /// snapshot or a graph copy, replacing the graph's local rows in ONE
    /// durable maintenance group (MEDULLA-OBJECT-STORAGE-BACKEND-R002).
    RestoreGraphRows {
        graph: String,
        nodes: Vec<(String, Vec<u8>)>,
        edges: Vec<(String, String, Vec<u8>)>,
        tables: Vec<medulla_storage_recovery::tables::TableRows>,
        graph_version: u64,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Replay one published drain: the methods one graph member applied in a
    /// coalesced `commit_ops` group, committed as ONE group so the graph
    /// version moves by exactly one (MEDULLA-OBJECT-STORAGE-BACKEND-R003).
    ReplayDrain {
        graph: String,
        /// The batch id of the drain in the root.
        published: String,
        methods: Vec<Method>,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Replay one published maintenance version bump: one maintenance group
    /// over the graph that moves its version by exactly one.
    ReplayVersionBump {
        graph: String,
        /// The batch id of the version bump in the root.
        published: String,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Drop EVERY durable row for one graph — nodes/edges/ledger/semantic AND the
    /// `graph_meta` identity row — in one durable transaction (CONCEPT:MEDULLA-KG.backend.tenant-delete-recreate-same).
    /// Issued when a tenant is DELETED so a recreate of the SAME name starts from a
    /// clean durable slate: without this the stale rows survive (same `graph_fname`
    /// key) and leak into the recreated tenant via the read-through / `load_all`.
    /// Carries a completion oneshot (commit-before-ack: the delete is acked only
    /// after the purge is on disk).
    PurgeGraph {
        graph: String,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Read ONE graph's durable rows back as an owned dump (CONCEPT:MEDULLA-KG.storage.100m-tenant — tenant
    /// rehydration). Goes through the owner thread (exclusive file lock) and flushes
    /// pending writes first so the rehydrated dump reflects the latest durable state.
    ReadGraphDump {
        graph: String,
        reply: std::sync::mpsc::SyncSender<Result<Option<GraphDump>, String>>,
    },
    /// Read ONE graph's rows of every graph-scoped table except `nodes` and
    /// `edges`, as the row pages that follow its node and edge pages in a
    /// snapshot or a graph copy.
    ReadGraphTableRows {
        graph: String,
        reply: std::sync::mpsc::SyncSender<Result<Vec<medulla_storage_recovery::tables::TableRows>, String>>,
    },
    /// Read ONE BOUNDED page of one graph's durable rows (CONCEPT:MEDULLA-KG.sharding.paged-lazy-open, L38
    /// "paged adjacency") — the memory-bounded sibling of `ReadGraphDump` a paged
    /// lazy-open/page-in call uses so a 10M+-node graph never has its full node/edge
    /// set collected into one `Vec` at the SOURCE. Goes through the owner thread
    /// (exclusive file lock) and flushes pending writes first, same as
    /// `ReadGraphDump`.
    ReadGraphDumpPage {
        graph: String,
        query: Box<PageQuery>,
        reply: std::sync::mpsc::SyncSender<
            Result<Option<medulla_store_apply::redb_store::dump::GraphDumpPage>, String>,
        >,
    },
    /// Write one piece of the list entries of a graph that opens
    /// (MEDULLA-DURABLE-KERNEL-R028.2.3), read before by
    /// [`medulla_store_apply::redb_store::list_entries::survey`].
    WriteEntryPiece {
        graph: String,
        piece: Box<medulla_store_apply::redb_store::list_entries::EntryPiece>,
        reply: std::sync::mpsc::SyncSender<Result<(), String>>,
    },
    /// Export ONE graph's rows VERBATIM for an online shard move (CONCEPT:MEDULLA-KG.backend.catalog-shard-resolve). Runs
    /// on the SOURCE shard's writer: flush pending first (so the snapshot is complete),
    /// then scan the raw value blobs (encryption + audit chain untouched).
    ExportGraphRaw {
        graph: String,
        reply:
            std::sync::mpsc::SyncSender<Result<medulla_persistence_shardops::online_reshard::RawGraphRows, String>>,
    },
    /// Import ONE graph's verbatim rows on an online shard move (CONCEPT:MEDULLA-KG.backend.catalog-shard-resolve). Runs on
    /// the DESTINATION shard's writer and lands them in ONE commit — the
    /// commit-before-ack point of the move.
    ImportGraphRaw {
        graph: String,
        rows: Box<medulla_persistence_shardops::online_reshard::RawGraphRows>,
        reply: std::sync::mpsc::SyncSender<Result<(), String>>,
    },
    /// Import ONLY the DELTA of an online shard move (CONCEPT:MEDULLA-KG.backend.flush-pending-first, R1 delta-copy). Runs
    /// on the DESTINATION shard's writer under the exclusive routing quiesce; lands the
    /// small set of rows that changed since the bulk pass (upserts + removals) in ONE
    /// commit — the short under-quiesce write that shrinks the pause.
    ImportGraphDelta {
        graph: String,
        delta: Box<medulla_persistence_shardops::online_reshard::RawGraphDelta>,
        reply: std::sync::mpsc::SyncSender<Result<(), String>>,
    },
    /// Verify ONE graph's tamper-evident hash-chained audit log (CONCEPT:MEDULLA-KG.sharding.row-level-security).
    /// Flushes pending first so the walk reflects the latest durable entries, then
    /// scans `(graph, 0..)` and reports OK or the first break.
    #[cfg(feature = "security")]
    AuditVerify {
        graph: String,
        reply: std::sync::mpsc::SyncSender<
            Result<medulla_protocol_types_result_contract::result_contract::security::AuditReport, String>,
        >,
    },
    #[cfg(feature = "security")]
    AuditAppend {
        scope: medulla_store::redb_store::AuditScope,
        event: medulla_store::redb_store::OperationAuditEvent,
        reply: std::sync::mpsc::SyncSender<
            Result<medulla_protocol_types_result_contract::result_contract::security::AuditAppendReceipt, String>,
        >,
    },
    /// Append one observer event to the log scope of its tenant (MEDULLA-IDENTITY-R023.16).
    ObserverAppend {
        tenant: String,
        draft: medulla_protocol_types_result_contract::result_contract::observer::ObserverDraft,
        at_ms: u64,
        retention: usize,
        reply: std::sync::mpsc::SyncSender<Result<u64, String>>,
    },
    /// Record the creator of the graph when it has none (MEDULLA-IDENTITY-R700.7).
    RecordGraphCreator {
        graph: String,
        principal: String,
        reply: std::sync::mpsc::SyncSender<Result<(), String>>,
    },
    /// Set or clear the knowledge-bundle import marker on the graph's durable registry row
    /// (MEDULLA-DURABLE-KERNEL-R877.3).
    SetGraphImporting {
        graph: String,
        importing: Option<String>,
        reply: std::sync::mpsc::SyncSender<Result<(), String>>,
    },
    /// TEST-ONLY tamper of one audit entry (see `test_tamper_audit_entry`).
    #[cfg(all(any(test, feature = "test-support"), feature = "security"))]
    TestTamperAudit {
        graph: String,
        seq: u64,
        reply: std::sync::mpsc::SyncSender<Result<(), String>>,
    },
    /// Provenance anchoring (CONCEPT:MEDULLA-KG.sharding.row-level-security): durably append a Merkle root over an
    /// ALREADY-HASHED `:ToolCall`/`:RunTrace` window into the graph's tamper-evident
    /// audit chain, plus its member leaf-hash side row. `root`/`members` are
    /// computed by the CALLER off this thread (`provenance_leaf_hashes_blocking`,
    /// which reads via the lock-free MVCC snapshot path, not this channel), so this
    /// command's own cost is O(1) in window size — the periodic sweep's write-path
    /// overhead is bounded regardless of how large the window was. `Ok(None)` means
    /// the root was unchanged since the last anchor (skipped, no row written).
    #[cfg(feature = "security")]
    ProvenanceAnchorCommit {
        graph: String,
        root: medulla_kernel::audit::Hash,
        members: Vec<(String, medulla_kernel::audit::Hash)>,
        reply: std::sync::mpsc::SyncSender<Result<Option<u64>, String>>,
    },
    /// Produce + verify a Merkle inclusion proof for one node against a prior
    /// provenance anchor (CONCEPT:MEDULLA-KG.sharding.row-level-security; `Method::AuditProveInclusion`). Routed
    /// through the owner thread (exclusive file lock), which flushes pending first
    /// — mirrors `AuditVerify` so a proof always reflects the latest durable state.
    #[cfg(feature = "security")]
    AuditProveInclusion {
        graph: String,
        node_id: String,
        anchor_seq: Option<u64>,
        reply: std::sync::mpsc::SyncSender<
            Result<medulla_protocol_types_result_contract::result_contract::security::MerkleInclusionReport, String>,
        >,
    },
    /// **Cross-modal ACID commit (CONCEPT:MEDULLA-KG.txn.reader-never-sees-node).** Land a graph, vector, blob-ref,
    /// and property write-set for ONE graph in ONE `WriteTransaction`, all-or-nothing,
    /// awaiting its durable fsync (commit-before-ack). On any error nothing lands: the
    /// dropped transaction discards every modality (no partial cross-modal commit).
    CrossModalCommit {
        /// The multi-modal write-set, BOXED so the (now five-field) cross-modal payload
        /// does not bloat every `Cmd` variant — keeping `Cmd` (and the
        /// `SendError<Cmd>` the writer-channel sends return) small (CONCEPT:MEDULLA-KG.backend.cross-modal-atomic-commit).
        payload: Box<CrossModalPayload>,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Cross-modal public mutation through the universal batch kernel.
    CrossModalBatchCommit {
        payload: Box<CrossModalBatchPayload>,
        done: oneshot::Sender<Result<MutationBatchCommit, String>>,
    },
    /// Universal authoritative commit: graph rows + durable status +
    /// idempotency + transactional outbox in ONE immediate transaction.
    MutationBatchCommit {
        payload: Box<MutationBatchPayload>,
        done: oneshot::Sender<Result<MutationBatchCommit, String>>,
    },
    /// Sealed Raft top-up; the writer owns the old outbox supersession,
    /// replacement parent and policy/budget/park CAS in one fsync.
    #[cfg(feature = "raft")]
    RepositoryEnrichmentTopUp {
        graph: String,
        transition: Box<medulla_store::redb_store::enrichment_top_up::EnrichmentTopUpTransition>,
        committed_at_ms: u64,
        done: oneshot::Sender<Result<MutationBatchCommit, String>>,
    },
    /// Native WorkItem capability mint/verify.  These commands flush pending
    /// graph mutations first and execute the control-row authorization plus
    /// private capability ledger operation in one writer-owned transaction.
    MintWorkItemClaimCapability {
        graph: String,
        request: medulla_result_types::epistemic_operations_ext::WorkItemClaimCapabilityMintRequest,
        authority: medulla_work_store::redb_store::work_item_capability::AuthenticatedAuthority,
        done: oneshot::Sender<
            Result<
                medulla_result_types::epistemic_operations_ext::WorkItemClaimCapabilityResult,
                String,
            >,
        >,
    },
    VerifyWorkItemClaimCapability {
        graph: String,
        request:
            medulla_result_types::epistemic_operations_ext::WorkItemClaimCapabilityVerifyRequest,
        authority: medulla_work_store::redb_store::work_item_capability::AuthenticatedAuthority,
        done: oneshot::Sender<
            Result<
                medulla_result_types::epistemic_operations_ext::WorkItemClaimCapabilityResult,
                String,
            >,
        >,
    },
    /// Native development-lane hold/quota mutation (RMDD-28: Reserve/Renew/
    /// Observe/Finish/Cleanup/UpdateQuota). Flushes pending graph mutations
    /// first, then admits its own group over the native `development_lane_*`
    /// tables in one writer-owned commit, same shape as the claim-capability
    /// commands above.
    CommitDevelopmentLane {
        graph: String,
        method: Box<Method>,
        now_ms: u64,
        done: oneshot::Sender<Result<Vec<u8>, String>>,
    },
    /// Native capacity-cell/lease mutation.  Like the development-lane
    /// authority, this flushes queued graph mutations first and executes the
    /// complete CAS/usage update in one writer-owned immediate transaction.
    CommitCapacityLease {
        graph: String,
        method: Box<Method>,
        done: oneshot::Sender<Result<Vec<u8>, String>>,
    },
    /// Persist a graph-wide enrichment pause before a consumer releases its
    /// unpaid outbox lease. The writer flushes prior mutations first.
    ParkEnrichmentBudget {
        graph: String,
        park: Box<medulla_work_types_orchestration::native_control::EnrichmentBudgetPark>,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Engine-native governed ingest commit. This is deliberately one writer
    /// command so queue pressure can never split graph/material/governance state.
    ChangeEnvelopeCommit {
        payload: Box<ChangeEnvelopePayload>,
        done: oneshot::Sender<Result<ChangeEnvelopeCommit, String>>,
    },
    /// Engine-native governed ingest commit for a BATCH of envelopes targeting one
    /// graph — one writer command, one shard transaction/fsync for the whole page.
    ChangeEnvelopesCommit {
        payload: Box<ChangeEnvelopesPayload>,
        done: oneshot::Sender<Result<Vec<ChangeEnvelopeCommit>, (usize, String)>>,
    },
    /// Durably bind one projection consumer to its outbox topic on the writer
    /// thread. Subscription and claim both use the same shard-owned ledger;
    /// keeping this as a command prevents a read-then-write backend adapter
    /// from bypassing the single-writer authority.
    MutationOutboxSubscribe {
        graph: String,
        consumer: String,
        topic: String,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Lease pending transactional-outbox events on the writer thread so claim
    /// selection and lease installation are one durable transaction.
    MutationOutboxClaim {
        graph: String,
        consumer: String,
        budget: Box<OutboxClaimBudget>,
        done: oneshot::Sender<Result<(OutboxClaimOutcome, OutboxClaimBudget), String>>,
    },
    /// Ack one held lease. The ack IS the projection-cursor advance — the kernel
    /// marks the row delivered and moves the consumer's watermark in ONE
    /// transaction, so there is no separate "advance the cursor" step (and no
    /// crash window between the two) for this command to carry.
    MutationOutboxAck {
        graph: String,
        lease: Box<MutationOutboxLease>,
        now_ms: u64,
        done: oneshot::Sender<Result<MutationProjectionCursor, String>>,
    },
    /// Release the exact held delivery lease without changing the ACK cursor.
    MutationOutboxRelease {
        graph: String,
        lease: Box<MutationOutboxLease>,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// One delivery-side outbox write (a consumer reject or an operator
    /// rewind) on the writer thread, so it is ordered with every claim and ack
    /// of the same shard.
    MutationOutboxWrite {
        graph: String,
        write: Box<medulla_transaction::OutboxWrite>,
        done: oneshot::Sender<Result<medulla_transaction::OutboxWriteReply, String>>,
    },
    /// A write of a request. The writer asks the rights of its caller when the write is its turn
    /// (MEDULLA-IDENTITY-R760.29).
    Held {
        rights: medulla_semantic_index::commit_rights::RightsAtCommit,
        write: Box<Cmd>,
    },
    /// Commit what is buffered and end the writer thread.
    Shutdown,
    // ── Raft log/meta (CONCEPT:MEDULLA-KG.storage.one-fsync-covers-raft) — all on the writer thread because redb
    // holds an EXCLUSIVE per-process file lock, so log + M2 graph data must go
    // through the ONE thread that owns the shard. ─────────────────────────────
    /// Append Raft log entries `(group_id, index) -> blob` and await durable commit.
    /// Buffered into the SAME `Pending` batch as M2 mutations so a log append and a
    /// graph mutation coalesce into ONE group-commit `WriteTransaction` / one fsync
    /// (the spike's key optimization). Commit-before-ack: the writer fires `done`
    /// only after the carrying transaction has durably committed.
    RaftLogAppend {
        group_id: u64,
        entries: Vec<(u64, Vec<u8>)>,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Read a `[lo, hi]` inclusive index range for one group, in order.
    RaftLogRead {
        group_id: u64,
        lo: u64,
        hi: u64,
        reply: std::sync::mpsc::SyncSender<Result<Vec<Vec<u8>>, String>>,
    },
    /// Delete entries with index >= `from` for one group (conflict truncation).
    RaftLogDeleteFrom {
        group_id: u64,
        from: u64,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Delete entries with index <= `upto` for one group (purge/compaction).
    RaftLogPurgeUpto {
        group_id: u64,
        upto: u64,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// (first, last) present log index for one group, for `get_log_state`.
    RaftLogBounds {
        group_id: u64,
        reply: std::sync::mpsc::SyncSender<LogBoundsResult>,
    },
    /// Durably write one Raft metadata key (vote / applied-state / last-purged).
    RaftMetaPut {
        group_id: u64,
        key: String,
        val: Vec<u8>,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Read one Raft metadata key.
    RaftMetaGet {
        group_id: u64,
        key: String,
        reply: std::sync::mpsc::SyncSender<Result<Option<Vec<u8>>, String>>,
    },
    // ── Cross-shard 2PC durable records (CONCEPT:MEDULLA-KG.storage.lane-n-increment) ──────────────────
    /// Durably persist ONE participant group's PREPARE slice for a cross-shard txn
    /// (commit-before-vote: a group votes yes only after this is on disk).
    XshardPreparePut {
        txn_id: String,
        group_id: u64,
        slice: Vec<u8>,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Read one exact participant prepare without scanning unrelated transactions.
    XshardPrepareGet {
        txn_id: String,
        group_id: u64,
        reply: std::sync::mpsc::SyncSender<Result<Option<Vec<u8>>, String>>,
    },
    /// Durably write the coordinator's DECISION for a cross-shard txn (the atomic
    /// commit point), optionally retained until a separate parent is terminal.
    /// `certificate` is the request being decided: the writer thread stamps `decided_ms`
    /// from its own clock, refuses a COMMIT at or after the deadline, and stores the
    /// sealed certificate with the terminal value in one control write. The reply is
    /// the outcome that is durable afterwards (a replay returns the original one).
    XshardDecisionPut {
        txn_id: String,
        commit: bool,
        retain_for_parent: bool,
        certificate: Option<super::xshard_certificate::DecisionCertificate>,
        done: oneshot::Sender<Result<bool, String>>,
    },
    /// Durably mark the start of a parent-recoverable protocol before phase 1, with the
    /// certificate request (`decided_ms = 0`) in the same control write.
    XshardRecoverablePendingPut {
        txn_id: String,
        certificate: Option<super::xshard_certificate::DecisionCertificate>,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Read one transaction's verified decision certificate for `tenant`.
    XshardCertificateGet {
        txn_id: String,
        tenant: String,
        reply: std::sync::mpsc::SyncSender<
            Result<Option<super::xshard_certificate::DecisionCertificate>, String>,
        >,
    },
    /// Clear ONE participant's prepare record after the txn is resolved.
    XshardPrepareClear {
        txn_id: String,
        group_id: u64,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Clear a resolved txn's decision record (after every participant cleared).
    XshardDecisionClear {
        txn_id: String,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Scan ALL in-doubt prepare records (txn_id, group_id, slice) for recovery.
    XshardScanPrepares {
        reply: std::sync::mpsc::SyncSender<XshardPrepareScan>,
    },
    /// Scan digest-only decisions for parent-aware startup cleanup.
    XshardScanDecisions {
        reply: std::sync::mpsc::SyncSender<XshardDecisionScan>,
    },
    /// Read a txn's decision (Some(true)=commit, Some(false)=abort, None=undecided).
    XshardDecisionGet {
        txn_id: String,
        reply: std::sync::mpsc::SyncSender<Result<Option<bool>, String>>,
    },
    /// Is this decision/pending marker retained for a MutationBatch parent?
    XshardDecisionRetainGet {
        txn_id: String,
        reply: std::sync::mpsc::SyncSender<Result<bool, String>>,
    },
    /// Durably upsert a named materialized view's blob (CONCEPT:MEDULLA-KG.storage.feature).
    #[cfg(feature = "compute-dist")]
    MatViewPut {
        name: String,
        blob: Vec<u8>,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Scan every persisted materialized view `(name, blob)` for reload on boot.
    #[cfg(feature = "compute-dist")]
    MatViewScan {
        reply: std::sync::mpsc::SyncSender<MatViewScanResult>,
    },
    /// Durably upsert a PLAN-BACKED matview definition (CONCEPT:MEDULLA-KG.storage.plan-backed-matview).
    #[cfg(feature = "matview")]
    PlanMatViewPut {
        name: String,
        blob: Vec<u8>,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Durably delete a plan-backed matview definition.
    #[cfg(feature = "matview")]
    PlanMatViewDelete {
        name: String,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Scan every persisted plan-backed matview `(name, blob)` for reload on boot.
    #[cfg(feature = "matview")]
    PlanMatViewScan {
        reply: std::sync::mpsc::SyncSender<MatViewScanResult>,
    },
    /// Durably upsert an incremental matview's operator-state snapshot
    /// (MEDULLA-INCREMENTAL-VIEWS-R001).
    #[cfg(feature = "matview")]
    MatViewOperatorStatePut {
        name: String,
        blob: Vec<u8>,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Durably delete an incremental matview's operator-state snapshot.
    #[cfg(feature = "matview")]
    MatViewOperatorStateDelete {
        name: String,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Read one persisted incremental-matview operator-state snapshot.
    #[cfg(feature = "matview")]
    MatViewOperatorStateGet {
        name: String,
        reply: std::sync::mpsc::SyncSender<Result<Option<Vec<u8>>, String>>,
    },
    /// Scan every persisted incremental-matview operator-state snapshot.
    #[cfg(feature = "matview")]
    MatViewOperatorStateScan {
        reply: std::sync::mpsc::SyncSender<MatViewScanResult>,
    },
    /// Durably record the background node-payload scrub's cursor (EH-384) in
    /// its own control-only maintenance write.
    ScrubCursorPut {
        cursor: medulla_store_apply::redb_store::scrub::ScrubCursor,
        done: oneshot::Sender<Result<(), String>>,
    },
    /// Bring the changes of one graph that wait outside their blocks into them
    /// (MEDULLA-FEDERATED-QUERY-R768.7).
    FoldRows {
        graph: String,
        done: std::sync::mpsc::SyncSender<Result<(), String>>,
    },
    /// Build the orders, counts and labels of one graph anew from its rows, in a commit of its
    /// own.
    RebuildRows {
        graph: String,
        done: std::sync::mpsc::SyncSender<Result<(), String>>,
    },
    /// Fold what still waits in the file and take the state to copy in the same turn, so that a
    /// backup holds no value that an earlier write replaced.
    FoldedSnapshot {
        done: std::sync::mpsc::SyncSender<Result<medulla_storage::CopySnapshot, String>>,
    },
}

impl Cmd {
    /// This command with the rights of the running request, when the request stores with it what
    /// its caller sent. The records of the engine about a request and a replicated apply go
    /// without.
    #[track_caller]
    pub(super) fn held(self) -> Self {
        #[cfg(feature = "raft")]
        if medulla_kernel::kernel::dispatch_support::is_replicated_apply() {
            return self;
        }
        let rights = medulla_semantic_index::unreadable::rights_at_commit();
        let sent_by_the_caller = match &self {
            Self::Mutation { .. }
            | Self::RegisterGraph { .. }
            | Self::CrossModalCommit { .. }
            | Self::CrossModalBatchCommit { .. }
            | Self::MutationBatchCommit { .. }
            | Self::ChangeEnvelopeCommit { .. }
            | Self::ChangeEnvelopesCommit { .. }
            | Self::MintWorkItemClaimCapability { .. }
            | Self::VerifyWorkItemClaimCapability { .. }
            | Self::CommitDevelopmentLane { .. }
            | Self::CommitCapacityLease { .. }
            | Self::MutationOutboxSubscribe { .. }
            | Self::MutationOutboxClaim { .. }
            | Self::MutationOutboxAck { .. }
            | Self::MutationOutboxRelease { .. }
            | Self::MutationOutboxWrite { .. } => true,
            #[cfg(feature = "compute-dist")]
            Self::MatViewPut { .. } => true,
            #[cfg(feature = "matview")]
            Self::PlanMatViewPut { .. } | Self::PlanMatViewDelete { .. } => true,
            _ => false,
        };
        if !sent_by_the_caller || rights.is_settled() {
            return self;
        }
        // Asked here too, where a test shows the place that forgot to name its work.
        if rights.is_barred() {
            let _ = self.ask(&rights);
        }
        Self::Held {
            rights,
            write: Box::new(self),
        }
    }

    /// Ask `rights` for this command: to read for the one that stores nothing, else to store.
    #[track_caller]
    pub(super) fn ask(
        &self,
        rights: &medulla_semantic_index::commit_rights::RightsAtCommit,
    ) -> Result<(), String> {
        match self {
            Self::VerifyWorkItemClaimCapability { .. } => rights.ask_to_read(),
            _ => rights.ask(),
        }
    }

    /// Answer a held write with `refusal`. A caller that is gone takes no answer.
    pub(super) fn refuse(self, refusal: String) {
        match self {
            Self::Mutation { done, .. }
            | Self::RegisterGraph { done, .. }
            | Self::CrossModalCommit { done, .. }
            | Self::MutationOutboxSubscribe { done, .. }
            | Self::MutationOutboxRelease { done, .. } => drop(done.send(Err(refusal))),
            #[cfg(feature = "compute-dist")]
            Self::MatViewPut { done, .. } => drop(done.send(Err(refusal))),
            #[cfg(feature = "matview")]
            Self::PlanMatViewPut { done, .. } | Self::PlanMatViewDelete { done, .. } => {
                drop(done.send(Err(refusal)));
            }
            Self::CrossModalBatchCommit { done, .. } | Self::MutationBatchCommit { done, .. } => {
                drop(done.send(Err(refusal)));
            }
            Self::ChangeEnvelopeCommit { done, .. } => drop(done.send(Err(refusal))),
            Self::ChangeEnvelopesCommit { done, .. } => drop(done.send(Err((0, refusal)))),
            Self::MintWorkItemClaimCapability { done, .. }
            | Self::VerifyWorkItemClaimCapability { done, .. } => drop(done.send(Err(refusal))),
            Self::CommitDevelopmentLane { done, .. } | Self::CommitCapacityLease { done, .. } => {
                drop(done.send(Err(refusal)));
            }
            Self::MutationOutboxClaim { done, .. } => drop(done.send(Err(refusal))),
            Self::MutationOutboxAck { done, .. } => drop(done.send(Err(refusal))),
            Self::MutationOutboxWrite { done, .. } => drop(done.send(Err(refusal))),
            // `held` wraps no other command; dropping one answers its waiter with an error.
            other => drop(other),
        }
    }
}
