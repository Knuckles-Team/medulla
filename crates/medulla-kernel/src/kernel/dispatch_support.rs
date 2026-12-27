//! Helpers moved down from the server dispatch layer to their kernel users.

use medulla_mutation_types::governance_record::{RecordWrites, StateWrites};

/// The replicated-apply scope carried by every committed native command.
#[cfg(feature = "raft")]
#[derive(Clone, Copy)]
pub struct ReplicatedApplyScope {
    /// Leader-selected commit time every replica applies.
    pub committed_at_ms: u64,
    /// Placement epoch of the committing authority.
    pub placement_epoch: u64,
    /// Fencing token of the committing authority, when present.
    pub fencing_token: Option<u64>,
    /// Whether this command may bootstrap identity.
    pub identity_bootstrap: bool,
}

#[cfg(feature = "raft")]
tokio::task_local! {
    /// The replicated-apply scope of the command currently being applied.
    pub static REPLICATED_APPLY: ReplicatedApplyScope;
}

tokio::task_local! {
    /// Whether the writer of the request being served may write governance records.
    static RECORD_WRITES: RecordWrites;
}

/// Work of the engine that writes what its caller may not write as such: a row whose markings the
/// caller lacks (MEDULLA-IDENTITY-R944), or the owner of a row (MEDULLA-IDENTITY-R760.4). It is
/// always named: a write outside such a scope is judged by what the request holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkedRowWork {
    /// A promoted classification claim adds its markings to its asset.
    ClaimStamp,
    /// The synchronization of a source writes the records it owns.
    SourceSync,
    /// The assignment of the owner role over an asset names the new owner on it.
    OwnerAssignment,
    /// An operation of the server registry writes the record of somebody else, after its own
    /// check: a discovery, or the registration of a server (MEDULLA-TYPED-PACKS-R072).
    RegistryRecord,
    /// An operation of the fleet catalog writes a record of its own caller under the id kept for
    /// it, an override or an observation under a grant. It opens no row of somebody else.
    CatalogRecord,
    /// An operation on participants writes the rows the engine keeps for them, after its own
    /// check (MEDULLA-DECISION-ENGINE-R617.10).
    ParticipantRecord,
    /// An operation of the development lifecycle writes a delivery, the landing policy of a branch
    /// or the verdict of a gate, after its own check (MEDULLA-IDENTITY-R760.24).
    LandingRecord,
    /// An operation of the stewardship opens a change request or moves one, or one of the glossary
    /// writes a term and its history, after its own check (MEDULLA-TYPED-PACKS-R802.10, R801.9).
    ReviewRecord,
    /// As [`Self::ReviewRecord`], after the operation found its caller among the owners and
    /// stewards who govern the target. It changes the open row of somebody else
    /// (MEDULLA-IDENTITY-R760.45).
    ReviewDecision,
    /// An operation changes a record whose stored grants or review role name its caller: a
    /// dashboard or a classification claim (MEDULLA-IDENTITY-R760.45). It opens no other row.
    JudgedRecord,
    /// The engine files the defect of a failed run: it counts up a defect that somebody else's run
    /// opened (MEDULLA-SDLC-R003.3).
    FailedRun,
    /// As [`Self::LandingRecord`], for the failed verdict of a gate and the defect it files.
    FailedGate,
    /// As [`Self::LandingRecord`], for a proposal and the links from the records it cites. Such a
    /// link starts at a record of somebody else and leaves it as it is.
    CitedEvidence,
    /// A requirement arrived and releases one changeset that waited for it, after the rights of
    /// who submitted that changeset were asked again (MEDULLA-SDLC-R001.3).
    ReleasedChangeset,
    /// A method of stored queries writes a version, the head of its name or a kept result
    /// (MEDULLA-IDENTITY-R760.47).
    StoredQuery,
    /// The projection of a connector writes what describes it to its tenant: the catalog and the
    /// graph of its pack. No reader owns such a row, so one that it creates is shared with the
    /// tenant (MEDULLA-TYPED-PACKS-R106.29). Nothing a connector reads from its system is one.
    ConnectorCatalog,
}

tokio::task_local! {
    static MARKED_ROW_WORK: MarkedRowWork;
}

/// Run `future` as the named `work` on marked rows.
pub async fn with_marked_row_work<F: std::future::Future>(
    work: MarkedRowWork,
    future: F,
) -> F::Output {
    MARKED_ROW_WORK.scope(work, future).await
}

/// [`with_marked_row_work`] for a judgement that waits for nothing.
pub fn judged_as_marked_row_work<T>(work: MarkedRowWork, judge: impl FnOnce() -> T) -> T {
    MARKED_ROW_WORK.sync_scope(work, judge)
}

/// Whether the current task runs an operation of the stewardship or of the glossary.
pub fn is_review_work() -> bool {
    matches!(
        marked_row_work(),
        Some(MarkedRowWork::ReviewRecord | MarkedRowWork::ReviewDecision)
    )
}

/// Whether the current task runs an operation of the development lifecycle.
pub fn is_landing_work() -> bool {
    matches!(
        marked_row_work(),
        Some(
            MarkedRowWork::LandingRecord | MarkedRowWork::FailedGate | MarkedRowWork::CitedEvidence
        )
    )
}

/// The named work on marked rows the current task runs, if any.
pub fn marked_row_work() -> Option<MarkedRowWork> {
    MARKED_ROW_WORK.try_with(|work| *work).ok()
}

/// The one dashboard whose rows the running operation keeps, after it judged its caller by the
/// grants of the dashboard (MEDULLA-IDENTITY-R963).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgedDashboard {
    /// The node of the dashboard.
    pub asset_node: String,
    /// The start of the ids of its revisions, which end with a number.
    pub revision_prefix: String,
    /// The person every one of its rows belongs to.
    pub owner: String,
}

impl JudgedDashboard {
    /// Whether `id` is the id of a lineage node of the dashboard.
    pub fn names_lineage(&self, id: &str) -> bool {
        id.starts_with("lineage_edge:")
            && id
                .strip_suffix(self.asset_node.as_str())
                .is_some_and(|start| start.ends_with('>'))
    }

    /// Whether `id` is the id of a row of the dashboard: itself, a revision or a lineage node.
    pub fn names(&self, id: &str) -> bool {
        let is_revision = id
            .strip_prefix(self.revision_prefix.as_str())
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|byte| byte.is_ascii_digit()));
        id == self.asset_node || is_revision || self.names_lineage(id)
    }
}

/// The answer of a judged write whose record changed after it was read. Nothing was written.
pub const JUDGED_RECORD_CHANGED: &str = "INVALID_ARGUMENT: the record changed since it was read";

tokio::task_local! {
    static JUDGED_DASHBOARD: JudgedDashboard;
}

/// Run `future`, a write of rows of `dashboard` alone, after the caller was judged by its grants.
pub async fn with_judged_dashboard<F: std::future::Future>(
    dashboard: JudgedDashboard,
    future: F,
) -> F::Output {
    JUDGED_DASHBOARD.scope(dashboard, future).await
}

/// Ask `question` about the dashboard whose rows the running operation keeps; `false` for none.
pub fn asks_judged_dashboard(question: impl FnOnce(&JudgedDashboard) -> bool) -> bool {
    JUDGED_DASHBOARD.try_with(question).unwrap_or(false)
}

tokio::task_local! {
    static FINISHING_ADMITTED_WRITE: ();
}

/// Run `future`, in which the engine finishes one write it has admitted and sealed before
/// (MEDULLA-DURABLE-KERNEL-R034.2). The rights of the caller were judged when the write was
/// sealed, so [`finishing_admitted_write`] answers `true` inside and they are not judged again.
/// `future` runs nothing but the sealed write.
pub async fn finish_admitted_write<F: std::future::Future>(future: F) -> F::Output {
    FINISHING_ADMITTED_WRITE.scope((), future).await
}

/// Whether the current task finishes a write that was admitted before.
pub fn finishing_admitted_write() -> bool {
    FINISHING_ADMITTED_WRITE.try_with(|()| ()).is_ok()
}

tokio::task_local! {
    static DELETED_AT_VERSION: u64;
}

/// Run `deletion`, which removes a graph only while it stands at `version`: what somebody else has
/// written since is not removed with it (MEDULLA-FEDERATED-QUERY-R749.4).
pub async fn deleting_at_version<F: std::future::Future>(version: u64, deletion: F) -> F::Output {
    DELETED_AT_VERSION.scope(version, deletion).await
}

/// The version the deletion of the current task was decided at, if it names one.
pub fn deleted_at_version() -> Option<u64> {
    DELETED_AT_VERSION.try_with(|version| *version).ok()
}

/// Serve `future` for a writer that may, or may not, write governance records
/// (MEDULLA-IDENTITY-R760.8). The dispatcher sets it once from the verified identity of the
/// request, and the replicated apply sets it from the entry the leader judged.
pub async fn with_record_writes<F: std::future::Future>(
    records: RecordWrites,
    future: F,
) -> F::Output {
    RECORD_WRITES.scope(records, future).await
}

/// Run `work` (the compile of one commit) for a writer that may, or may not, write governance
/// records: the commit gateway knows the writer of the row it commits, also where no request
/// scope is visible.
pub fn as_record_writer<T>(records: RecordWrites, work: impl FnOnce() -> T) -> T {
    RECORD_WRITES.sync_scope(records, work)
}

/// What the writer now served may write. Outside a scope nothing is known about the writer, so
/// it writes no governance record. An operation of the development lifecycle has applied an event
/// to the machine of the record it writes.
pub fn record_writes() -> RecordWrites {
    let records = RECORD_WRITES
        .try_with(|records| *records)
        .unwrap_or_default();
    match (records.states(), is_landing_work()) {
        (StateWrites::Judged, true) => records.with_states(StateWrites::ByMachine),
        _ => records,
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    /// Milliseconds a served test has moved the engine clock forward for the task it scopes.
    static ENGINE_CLOCK_OFFSET_MS: u64;
    /// The wall-clock millisecond a served test has stopped the engine clock at for the task it
    /// scopes.
    static ENGINE_CLOCK_FROZEN_MS: u64;
}

/// Run `future` with the engine clock `offset_ms` ahead of the wall clock, so a served test
/// reads a note's age without sleeping. Only the scoped task sees the offset; it exists only
/// in test builds.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_engine_clock_offset<F: std::future::Future>(
    offset_ms: u64,
    future: F,
) -> F::Output {
    ENGINE_CLOCK_OFFSET_MS.scope(offset_ms, future).await
}

/// Run `future` with the engine clock stopped at `now_ms`, so a served test holds a lease at one
/// instant and moves the clock past its expiry by choosing the next instant, however long the
/// host takes between the calls. Only the scoped task sees the clock; it exists only in test
/// builds.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_engine_clock_frozen_at<F: std::future::Future>(
    now_ms: u64,
    future: F,
) -> F::Output {
    ENGINE_CLOCK_FROZEN_MS.scope(now_ms, future).await
}

/// Carry the engine clock of the task that calls this into `work`, which runs on a blocking
/// thread where no task-local is visible: the work reads the same [`authoritative_now_ms`] the
/// serving task reads, so a replicated apply and a test clock offset hold on the compute thread
/// too.
pub fn carry_engine_clock<T: Send>(work: impl FnOnce() -> T + Send) -> impl FnOnce() -> T + Send {
    // The note of a read of unreadable vectors (MEDULLA-DURABLE-KERNEL-R895.1) goes with it.
    let work = medulla_semantic_index::unreadable::carry(work);
    let finishing = finishing_admitted_write();
    #[cfg(feature = "raft")]
    let replicated = REPLICATED_APPLY.try_with(|scope| *scope).ok();
    #[cfg(any(test, feature = "test-support"))]
    let offset_ms = ENGINE_CLOCK_OFFSET_MS.try_with(|offset| *offset).ok();
    #[cfg(any(test, feature = "test-support"))]
    let frozen_ms = ENGINE_CLOCK_FROZEN_MS.try_with(|frozen| *frozen).ok();
    move || {
        #[cfg(any(test, feature = "test-support"))]
        let work = move || match offset_ms {
            Some(offset) => ENGINE_CLOCK_OFFSET_MS.sync_scope(offset, work),
            None => work(),
        };
        #[cfg(any(test, feature = "test-support"))]
        let work = move || match frozen_ms {
            Some(frozen) => ENGINE_CLOCK_FROZEN_MS.sync_scope(frozen, work),
            None => work(),
        };
        #[cfg(feature = "raft")]
        let work = move || match replicated {
            Some(scope) => REPLICATED_APPLY.sync_scope(scope, work),
            None => work(),
        };
        match finishing {
            true => FINISHING_ADMITTED_WRITE.sync_scope((), work),
            false => work(),
        }
    }
}

/// Run blocking `work` of the running request or engine task off the reactor. What it stores is
/// held to the rights of that request, and it reads the clock of the task that started it
/// (MEDULLA-IDENTITY-R760.29).
pub fn spawn_blocking<T>(work: impl FnOnce() -> T + Send + 'static) -> tokio::task::JoinHandle<T>
where
    T: Send + 'static,
{
    tokio::task::spawn_blocking(carry_engine_clock(work))
}

/// Carry the engine clock of the task that calls this into `future`, which a caller spawns as a
/// task of its own where no task-local is visible. The future reads the same
/// [`authoritative_now_ms`] the spawning task reads.
pub fn carry_engine_clock_future<F>(
    future: F,
) -> impl std::future::Future<Output = F::Output> + Send + 'static
where
    F: std::future::Future + Send + 'static,
{
    let finishing = finishing_admitted_write();
    let future = async move {
        match finishing {
            true => finish_admitted_write(future).await,
            false => future.await,
        }
    };
    #[cfg(feature = "raft")]
    let replicated = REPLICATED_APPLY.try_with(|scope| *scope).ok();
    #[cfg(any(test, feature = "test-support"))]
    let offset_ms = ENGINE_CLOCK_OFFSET_MS.try_with(|offset| *offset).ok();
    #[cfg(any(test, feature = "test-support"))]
    let frozen_ms = ENGINE_CLOCK_FROZEN_MS.try_with(|frozen| *frozen).ok();
    // The task-locals above are read when the caller is still the serving task; the scopes are
    // built here and applied when the returned future is polled inside the task the caller
    // spawns. An `async fn` would defer the reads to the first poll, in the spawned task, where
    // no task-local is visible — the clock would not carry. Each boxed arm gives a scoped future
    // and the plain future one type; where no engine-clock task-local exists the future is
    // returned as it is.
    #[cfg(any(test, feature = "test-support"))]
    let future: std::pin::Pin<Box<dyn std::future::Future<Output = F::Output> + Send>> =
        match offset_ms {
            Some(offset) => Box::pin(ENGINE_CLOCK_OFFSET_MS.scope(offset, future)),
            None => Box::pin(future),
        };
    #[cfg(any(test, feature = "test-support"))]
    let future: std::pin::Pin<Box<dyn std::future::Future<Output = F::Output> + Send>> =
        match frozen_ms {
            Some(frozen) => Box::pin(ENGINE_CLOCK_FROZEN_MS.scope(frozen, future)),
            None => future,
        };
    #[cfg(feature = "raft")]
    let future: std::pin::Pin<Box<dyn std::future::Future<Output = F::Output> + Send>> =
        match replicated {
            Some(scope) => Box::pin(REPLICATED_APPLY.scope(scope, future)),
            None => Box::pin(future),
        };
    future
}

/// One authoritative clock for a replicated native command. Followers must not
/// sample their local wall clocks while applying the same committed entry.
pub fn authoritative_now_ms() -> u64 {
    #[cfg(feature = "raft")]
    if let Ok(value) = REPLICATED_APPLY.try_with(|scope| scope.committed_at_ms) {
        return value;
    }
    #[cfg(any(test, feature = "test-support"))]
    if let Ok(frozen) = ENGINE_CLOCK_FROZEN_MS.try_with(|frozen| *frozen) {
        return frozen;
    }
    #[cfg(any(test, feature = "test-support"))]
    let offset_ms = ENGINE_CLOCK_OFFSET_MS
        .try_with(|offset| *offset)
        .unwrap_or(0);
    #[cfg(not(any(test, feature = "test-support")))]
    let offset_ms = 0;
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
        .saturating_add(offset_ms)
}

/// The engine clock: the authoritative time of the command being served or
/// applied, as one [`medulla_types::clock::Clock`].
#[derive(Clone, Copy, Debug, Default)]
pub struct EngineClock;

impl medulla_types::clock::Clock for EngineClock {
    fn now_ms(&self) -> u64 {
        authoritative_now_ms()
    }
}

/// [`authoritative_now_ms`] in whole seconds.
pub fn authoritative_now_secs() -> u64 {
    authoritative_now_ms() / 1_000
}

/// True while applying a committed replicated command.
#[cfg(feature = "raft")]
pub fn is_replicated_apply() -> bool {
    REPLICATED_APPLY.try_with(|_| ()).is_ok()
}

/// Placement epoch and fencing token of the command being applied, if any.
#[cfg(feature = "raft")]
pub fn replicated_placement_authority() -> Option<(u64, Option<u64>)> {
    REPLICATED_APPLY
        .try_with(|scope| (scope.placement_epoch, scope.fencing_token))
        .ok()
}

/// Without raft there is never a replicated apply.
#[cfg(not(feature = "raft"))]
pub fn is_replicated_apply() -> bool {
    false
}

/// Without raft there is never a placement authority.
#[cfg(not(feature = "raft"))]
pub fn replicated_placement_authority() -> Option<(u64, Option<u64>)> {
    None
}
