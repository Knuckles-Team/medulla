use super::commands::SHARD_CLOSE_PROGRESS;
use super::*;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;

// ── Sharded K-way durable writer (CONCEPT:MEDULLA-KG.backend.sharded-k-way-durable) ────────────────────────────
//
// redb is single-writer-PER-FILE: one authoritative shard + one writer thread
// serializes EVERY tenant's durable commits onto ONE core — a 64-core box writes
// on 1 core. MEDULLA-026 shards by graph into K independent redb files, each with its
// OWN writer thread / channel / `Pending` (incl. the MEDULLA-024 micro-linger + the
// MEDULLA-025 audit tail cache), so K cores commit in parallel. A graph ALWAYS routes
// to the same shard (`shard_index(graph_fname) % K`), so its data + audit chain +
// group-commit stay co-located and single-writer-correct PER SHARD — every
// durability invariant (commit-before-ack, group-commit, backpressure-not-drop)
// holds unchanged inside each shard.
//
// K = clamp(effective-cgroup-cpu/2, 1, 8), overridable via `MEDULLA_REDB_SHARDS`. Every K uses
// the same canonical `graph-<n>.redb` naming contract, including `graph-0.redb` for
// K=1. K is FIXED per persist-dir once created: `reconcile_shard_layout` validates
// and honors the current on-disk layout (changing K needs an offline migration).

/// Run one blocking closure PER shard CONCURRENTLY on the blocking pool and collect
/// their results in shard order (CONCEPT:AU-KG.backend.roadmap-f-parallel-cross, roadmap F — parallel cross-shard read
/// fan-out). EVERY task is spawned BEFORE any is awaited, which is the property that
/// makes a K-shard fan-out overlap instead of serialize (a spawn-then-await-each loop is
/// serial). The closures run off each shard's `begin_read()` MVCC snapshot (CONCEPT:MEDULLA-KG.storage.snapshot-read-off-writer),
/// so the fan-out never routes through a writer thread. The first error short-circuits.
pub async fn join_blocking_in_order<T, F>(tasks: Vec<F>) -> Result<Vec<T>, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    let handles: Vec<_> = tasks.into_iter().map(tokio::task::spawn_blocking).collect();
    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        out.push(
            h.await
                .map_err(|e| format!("shard read join error: {e}"))??,
        );
    }
    Ok(out)
}

/// Parse the `MEDULLA_REDB_SHARDS` override text: a count clamped to `1..=MAX_SHARD_COUNT`, or
/// `None` when it is not a number (the auto-sizing then decides). Split from the environment
/// read so a test supplies the text instead of mutating the process environment.
pub fn parse_shard_count_override(raw: &str) -> Option<usize> {
    raw.trim()
        .parse::<usize>()
        .ok()
        .map(|n| n.clamp(1, medulla_store::redb_layout::MAX_SHARD_COUNT))
}

/// Resolve the shard count K (CONCEPT:MEDULLA-KG.backend.sharded-k-way-durable).
///   * Under the `raft` feature AND a configured Raft node (ADR-2 / W1.2,
///     `reports/wave1/ADR-scale-trio.md` §ADR-2): K == N raft groups — raft group `g`
///     owns redb shard `g`, so HA no longer forces K=1. The count follows the group
///     count (`MEDULLA_RAFT_GROUPS`, default cores-derived up to `MAX_SHARD_COUNT`);
///     `MEDULLA_REDB_SHARDS` does NOT apply under raft (K is pinned to N so the
///     group↔shard alignment is exact). An existing K=1 store on disk stays K=1 until the
///     offline `migrate-shards` tool rewrites its layout (the detected layout wins at open).
///   * `MEDULLA_REDB_SHARDS` overrides the non-raft count (clamped 1..=64).
///   * In `cfg(test)` or with the `test-support` feature (the moved persistence tests
///     live in another crate, where `cfg(test)` is false) default to 1 so the existing single-writer durability/audit/
///     group-commit tests run the byte-for-byte K=1 path unless they opt in via the env.
///   * Otherwise K = clamp(effective-cgroup-cpu/2, 1, 8) — mirrors the shared
///     `medulla_kernel::autosize::detect_capacity()` seam.
pub fn resolve_shard_count() -> usize {
    // Raft active ⇒ K == N groups (ADR-2 / W1.2), NOT the forced K=1 of the M2 spike.
    #[cfg(feature = "raft")]
    if std::env::var("MEDULLA_RAFT_NODE_ID").is_ok() {
        if std::env::var("MEDULLA_REDB_SHARDS").is_ok() {
            tracing::warn!(
                "MEDULLA_REDB_SHARDS is ignored under an active Raft node; the durable \
                 shard count follows MEDULLA_RAFT_GROUPS (K == N groups, group g owns \
                 shard g)"
            );
        }
        let groups = medulla_server_api::api::persistence::raft_group_count();
        tracing::info!(
            shards = groups,
            "raft active: opening K == N durable shards (ADR-2 W1.2 — raft group g owns redb \
             shard g; N parallel durable writers per node)"
        );
        return groups as usize;
    }
    if let Some(n) = std::env::var("MEDULLA_REDB_SHARDS")
        .ok()
        .as_deref()
        .and_then(parse_shard_count_override)
    {
        return n;
    }
    #[cfg(any(test, feature = "test-support"))]
    {
        1
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        let cpus = medulla_resource::detect_capacity().reserved_cpus();
        (cpus / 2).clamp(1, 8)
    }
}

/// Resolve the per-shard early-flush op threshold (CONCEPT:AU-KG.backend.b-auto-sizeb — auto-size the
/// previously HARDCODED `4096`). The writer flushes a `Pending` batch early once it
/// holds this many ops, bounding writer memory before the bounded channel saturates.
///   * `MEDULLA_REDB_FLUSH_THRESHOLD` may lower the automatic bound,
///     but is capped by it after the hard 64..=1_048_576 validation window.
///   * Else ~half the authoritative writer queue depth (`capacity`, itself
///     hardware-auto-sized via `Capacity::writer_queue()`), clamped 256..=16384.
pub fn resolve_flush_threshold(capacity: usize) -> usize {
    let automatic = (capacity / 2).clamp(256, 16_384);
    if let Ok(v) = std::env::var("MEDULLA_REDB_FLUSH_THRESHOLD") {
        if let Ok(n) = v.trim().parse::<usize>() {
            if n > 0 {
                return n.clamp(64, 1_048_576).min(automatic);
            }
        }
    }
    automatic
}

/// The WRITER of one durable shard (CONCEPT:MEDULLA-KG.backend.sharded-k-way-durable): the off-reactor
/// group-commit thread that owns one shard file, its bounded channel, its `Pending`
/// (incl. the MEDULLA-024 linger + MEDULLA-025 audit tail cache) and its commit counters.
/// Single-writer-per-FILE, so K writers commit in parallel on K cores.
///
/// It is NOT the store: the store is [`crate::redb_store::shard::Shard`], the
/// kernel-owned `OwnerLayout::GraphShard` file this writer commits into and every
/// off-writer snapshot read is issued from. This type is the thread and the queue
/// in front of it, which is what its name says.
pub struct ShardWriter {
    pub(super) db_path: String,
    /// `Weak` handle to THIS shard's kernel-owned store (CONCEPT:MEDULLA-KG.storage.snapshot-read-off-writer —
    /// snapshot reads off the writer). redb 4.1 is MVCC: a kernel-issued `ScopedRead`
    /// runs CONCURRENTLY with the single writer, so the point-read / read-through
    /// path `upgrade()`s this `Weak` and serves an evicted node DIRECTLY off
    /// `shard.read(&shard.graph(g)?)` without touching the writer's channel and
    /// without forcing a group-commit. `Weak`, not a strong clone, is deliberate:
    /// the writer thread owns the SOLE STRONG `Arc`, so the exclusive per-process
    /// file lock releases EXACTLY when that thread exits on `shutdown` — a reopen of
    /// the persist dir then succeeds, and a read after shutdown fails fast
    /// (upgrade ⇒ `None`) instead of pinning the lock. The `Shard` (not a raw
    /// database) is what is shared because it carries the bound-handle cache, so a
    /// warm graph never re-binds.
    pub(super) shard: Weak<Shard>,
    pub tx: SyncSender<Cmd>,
    /// Longest a durable write waits for room in `tx` before it is refused with
    /// `COMMIT_QUEUE_FULL` (MEDULLA-ENGINE-PARITY-R001.1); resolved once at open.
    pub(super) enqueue_timeout: Duration,
    /// Group-commit batch-size / linger counters (CONCEPT:MEDULLA-KG.backend.adaptive-linger-coalesce), per shard.
    pub stats: Arc<RedbCommitStats>,
    /// Value-blob cipher for snapshot reads off the writer (CONCEPT:MEDULLA-KG.storage.snapshot-read-off-writer). The same
    /// cipher the writer thread owns; resolved ONCE at open. `None` ⇒ encryption off ⇒
    /// the read path is byte-for-byte the plaintext path.
    #[cfg(feature = "security")]
    pub(super) cipher: Option<medulla_kernel::crypto::ValueCipher>,
    /// Transaction-recovery-plan cipher (D-ORC-50, CONCEPT:MEDULLA-KG.txn.multi-op-occ-acid) —
    /// DELIBERATELY SEPARATE from `cipher` above. Resolved from
    /// `MEDULLA_TXN_RECOVERY_KEY` (falling back to the shared data key when that
    /// alone is set — see `crypto::resolve_txn_recovery_key`), so an operator can
    /// unblock multi-op OCC `Commit` durability WITHOUT enabling at-rest encryption of
    /// ordinary node/edge/property values. Turning this on never changes `cipher`, so it
    /// never changes the durable value format existing rows were written in — no
    /// read-path migration is implied. `None` ⇒ multi-op transaction commits that stage
    /// more than one op (e.g. a compare-and-set touching a node property + an ANN
    /// vector) fail durability with a "configure a key" error, same as before this seam.
    #[cfg(feature = "security")]
    pub(super) txn_recovery_cipher: Option<medulla_kernel::crypto::ValueCipher>,
    pub(super) handle: parking_lot::Mutex<Option<JoinHandle<()>>>,
}

/// One shard file opened and DECIDED, with nothing written yet.
///
/// The second half of the two-phase open (see [`CanaryPlan`]): the persist dir's
/// refusal is collective, so every shard is planned before any shard is changed.
pub struct PreparedShard {
    db_path: String,
    shard: Arc<Shard>,
    #[cfg(feature = "security")]
    cipher: Option<medulla_kernel::crypto::ValueCipher>,
    #[cfg(feature = "security")]
    canary: Option<CanaryPlan>,
    #[cfg(feature = "security")]
    txn_recovery_cipher: Option<medulla_kernel::crypto::ValueCipher>,
}

#[cfg(feature = "security")]
impl PreparedShard {
    /// Whether the shard holds no graph yet and has no data key.
    pub(super) fn starts_without_a_data_key(&self) -> Result<bool, String> {
        Ok(self.cipher.is_none() && !shard_holds_durable_rows(&self.shard)?)
    }
}

impl ShardWriter {
    /// Open (or create) `db_path` as a kernel-owned store and DECIDE its
    /// encryption posture, writing nothing.
    ///
    /// Every fallible, refusing step lives here and every durable one lives in
    /// [`Self::spawn`], so a persist dir whose open is refused is byte-identical
    /// to what it was before the call — see [`CanaryPlan`] for the bricking this
    /// separation prevents.
    pub fn prepare(
        db_path: String,
        options: medulla_storage::StoreOpenOptions,
        crypto: &medulla_kernel::crypto::AtRestConfig,
    ) -> Result<PreparedShard, String> {
        // ONE shared `Shard` per file (CONCEPT:MEDULLA-KG.storage.snapshot-read-off-writer): the writer thread and
        // the snapshot-read path both hold a clone of this `Arc`, and redb's exclusive
        // per-file lock is why reads share it rather than re-opening.
        //
        // No schema bootstrap runs here any more. `StorageKernel::create_owner`
        // materializes the WHOLE declared `OwnerLayout::GraphShard` census — the 41
        // scope-prefixed tables, the 13 file-wide ones (`raft_meta`,
        // `encryption_canary` and `storage_scrub_cursor` among them) and the ledger — and re-validates it on
        // every open, so the hand-written `initialize_canonical_tables` bootstrap
        // that used to run here is deleted: beside `create_owner` it would be a
        // second physical authority over the same file.
        let shard = Arc::new(Shard::open_with(std::path::Path::new(&db_path), options)?);
        #[cfg(not(feature = "security"))]
        let _ = crypto;
        // Encryption-at-rest (CONCEPT:MEDULLA-KG.sharding.row-level-security): resolve the value-blob cipher ONCE at
        // open from the composed `AtRestConfig` (declared config or the secret store; the store reads no environment). `None` ⇒ encryption
        // OFF ⇒ the durable format + write/read paths are byte-for-byte unchanged.
        #[cfg(feature = "security")]
        let cipher = crypto.data_cipher();
        // GOC-16: encryption-at-rest readiness posture (MEDULLA_ENCRYPTION_
        // REQUIRED). Previously the `None` branch here logged NOTHING at all — a
        // production deployment could run fully unencrypted with zero signal to the
        // operator. `Warn` (the shipped default) fixes the silence without changing
        // startup behavior; `On` fails closed BEFORE the writer thread spawns or any
        // listener binds, by returning the same `Result<Self, String>` every other
        // fallible step in this function already uses (`RedbBackend::open`
        // propagates it to `main.rs`'s existing `eprintln!` + `exit(1)` refusal).
        #[cfg(feature = "security")]
        let mut canary_plan: Option<CanaryPlan> = None;
        #[cfg(feature = "security")]
        match &cipher {
            Some(c) => {
                // GOC-16 / BUG-248: fail closed BEFORE the writer thread spawns or any
                // listener binds if the configured key does not match the key that
                // sealed this store's existing data — see `plan_encryption_canary`'s
                // doc for exactly what this does and does not cover.
                //
                // DECIDE only. The plan is applied in `spawn`, after every shard in
                // this persist dir has agreed — see `CanaryPlan`'s doc for why a
                // per-shard write here bricked a multi-shard dir on a refusal.
                canary_plan = Some(plan_encryption_canary(&shard, c)?);
            }
            None => {
                // BUG-PE-055: the no-key path never looked at the canary, so a store
                // whose values are SEALED opened cleanly with no key and then failed
                // one read at a time ("encrypted durable value requires configured key
                // material"). This is the symmetric partner of the wrong-key refusal
                // above, and it holds regardless of the required-mode posture — a
                // missing key for an encrypted store is not a posture choice.
                if shard_carries_encryption_metadata(&shard)? {
                    return Err(format!(
                        "refusing to open the durable graph store: this store carries \
                         encryption-at-rest metadata (its value blobs are sealed) but {} \
                         is not set, so every read of an existing value would fail. \
                         Configure the key reference and material that encrypted this \
                         store.",
                        medulla_kernel::crypto::ENCRYPTION_KEY_ENV,
                    ));
                }
                match crypto.required() {
                    medulla_kernel::crypto::EncryptionRequiredMode::Off => {}
                    medulla_kernel::crypto::EncryptionRequiredMode::Warn => {
                        tracing::warn!(
                            "redb encryption-at-rest is OFF ({} is not set) — value blobs are \
                         stored in PLAINTEXT. Set {}=on to refuse to start instead of \
                         warning.",
                            medulla_kernel::crypto::ENCRYPTION_KEY_ENV,
                            medulla_kernel::crypto::ENCRYPTION_REQUIRED_ENV,
                        );
                    }
                    medulla_kernel::crypto::EncryptionRequiredMode::On => {
                        return Err(format!(
                            "refusing to open the durable graph store: at-rest encryption is \
                         REQUIRED ({}=on) but {} is not set",
                            medulla_kernel::crypto::ENCRYPTION_REQUIRED_ENV,
                            medulla_kernel::crypto::ENCRYPTION_KEY_ENV,
                        ));
                    }
                }
            }
        }
        // Transaction-recovery-plan cipher (D-ORC-50) — resolved SEPARATELY from the
        // data-at-rest cipher above so enabling multi-op OCC transaction durability never
        // implies (and never requires) enabling at-rest encryption of existing plaintext
        // values. See `crypto::TXN_RECOVERY_KEY_ENV` for the full rationale.
        #[cfg(feature = "security")]
        let txn_recovery_cipher = crypto.txn_recovery_cipher();
        #[cfg(feature = "security")]
        if txn_recovery_cipher.is_some() && cipher.is_none() {
            tracing::info!(
                "redb transaction-recovery-plan sealing ENABLED via a dedicated key \
                 (MEDULLA_TXN_RECOVERY_KEY) — data-at-rest encryption remains OFF"
            );
        }
        Ok(PreparedShard {
            db_path,
            shard,
            #[cfg(feature = "security")]
            cipher,
            #[cfg(feature = "security")]
            canary: canary_plan,
            #[cfg(feature = "security")]
            txn_recovery_cipher,
        })
    }

    /// Commit this shard's decided encryption plan and spawn its group-commit
    /// writer thread. Called only after EVERY shard in the persist dir prepared
    /// successfully, so this is the first point at which anything is written.
    pub(super) fn spawn(
        prepared: PreparedShard,
        thread_name: String,
        capacity: usize,
        flush_threshold: usize,
        group_commit: RedbGroupCommitConfig,
    ) -> Result<Self, String> {
        let PreparedShard {
            db_path,
            shard,
            #[cfg(feature = "security")]
            cipher,
            #[cfg(feature = "security")]
            canary,
            #[cfg(feature = "security")]
            txn_recovery_cipher,
        } = prepared;
        // BUG-PE-055: log AFTER the decision, and say which of the three things
        // actually happened. The old unconditional "ENABLED" line was emitted
        // before the check ran, so it appeared even on a store that was about to
        // be refused — and, worse, it read identically whether the key was the
        // store's existing key or a brand-new one being imposed on it.
        #[cfg(feature = "security")]
        if let Some(plan) = canary {
            match apply_encryption_canary(&shard, plan)? {
                CanaryOutcome::Verified => tracing::info!(
                    "redb encryption-at-rest ENABLED (values of the graph tables sealed \
                     with ChaCha20-Poly1305); the configured key matches this store's \
                     existing key binding"
                ),
                CanaryOutcome::UpgradedLegacy => tracing::info!(
                    "redb encryption-at-rest ENABLED (values of the graph tables sealed \
                     with ChaCha20-Poly1305); this store's pre-key-lifecycle canary was \
                     verified and upgraded to a bound key reference"
                ),
                CanaryOutcome::Established => tracing::warn!(
                    "redb encryption-at-rest ENABLED (values of the graph tables sealed \
                     with ChaCha20-Poly1305) and a NEW key binding was established: this \
                     store had no encryption canary and no durable rows, so {} is \
                     being used for the FIRST time here. If you expected this store \
                     to already hold data, it is not the store you meant — check the \
                     persist dir before writing to it.",
                    medulla_kernel::crypto::ENCRYPTION_KEY_ENV,
                ),
            }
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(
                    "{}: {}",
                    medulla_kernel::crypto::ENCRYPTION_KEY_ENV,
                    medulla_storage::NOT_COVERED_AT_REST
                );
            });
        }
        let (tx, rx) = sync_channel::<Cmd>(capacity.max(1));
        let enqueue_timeout = group_commit.enqueue_timeout;
        // Adaptive group-commit micro-linger config + observability (CONCEPT:MEDULLA-KG.backend.adaptive-linger-coalesce).
        // Resolved once by the backend open path (Configuration discipline); the
        // writer thread owns the supplied config and a clone of the stats Arc so
        // callers can read batch-size/throughput live.
        let stats = Arc::new(RedbCommitStats::default());
        let stats_writer = stats.clone();
        // Keep a clone of the cipher for the snapshot-read path (CONCEPT:MEDULLA-KG.storage.snapshot-read-off-writer); the
        // writer thread takes ownership of the original below.
        #[cfg(feature = "security")]
        let cipher_for_reads = cipher.clone();
        // A `Weak` for the off-writer snapshot-read path (CONCEPT:MEDULLA-KG.storage.snapshot-read-off-writer). The writer
        // thread below takes the SOLE STRONG `Arc`, so the redb file lock releases
        // exactly when that thread exits on shutdown — matching the pre-MEDULLA-027 lifetime
        // (a reopen after shutdown succeeds; a read after shutdown upgrades to `None`).
        let shard_weak = Arc::downgrade(&shard);
        let handle = std::thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                run(
                    rx,
                    shard,
                    group_commit,
                    stats_writer,
                    flush_threshold,
                    #[cfg(feature = "security")]
                    cipher,
                )
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            db_path,
            shard: shard_weak,
            tx,
            enqueue_timeout,
            stats,
            #[cfg(feature = "security")]
            cipher: cipher_for_reads,
            #[cfg(feature = "security")]
            txn_recovery_cipher,
            handle: parking_lot::Mutex::new(Some(handle)),
        })
    }

    /// Tell this shard's writer thread to stop, without waiting for it. The thread then commits
    /// what it still holds, closes its file and scans the closed rows for the clean marker. A
    /// backend tells every shard before it waits for one, so a long scan delays no closing commit.
    pub(super) fn begin_shutdown(&self) {
        if self.handle.lock().is_some() {
            // An error means that the thread has ended already.
            let _ = self.tx.send(Cmd::Shutdown);
        }
    }

    /// Stop this shard's writer thread and wait until its file is closed, however long the scan
    /// takes (MEDULLA-DURABLE-KERNEL-R006.9). The operator can still end the process, and every
    /// answered write is durable before. Idempotent.
    pub(super) fn shutdown(&self) {
        self.begin_shutdown();
        let handle = self.handle.lock().take();
        if let Some(handle) = handle {
            let waited = medulla_kernel::bounded_join::join_reporting(
                handle,
                "the redb shard writer thread",
                SHARD_CLOSE_PROGRESS,
                |elapsed| {
                    tracing::info!(
                        store = %self.db_path,
                        waited_s = elapsed.as_secs(),
                        "still closing a store: its rows are read once before it is marked clean"
                    );
                },
            );
            if let Err(error) = waited {
                tracing::error!(
                    store = %self.db_path,
                    "a store did not close cleanly: {error}"
                );
            }
        }
    }
}

impl Drop for ShardWriter {
    fn drop(&mut self) {
        // A backend may be released through its last `Arc` without an explicit
        // shutdown (test states and startup-error paths do this). Join the writer
        // here so its sole strong `Shard` handle and redb file lock are released
        // before the next in-process open, rather than detaching a resource-owning
        // thread until the scheduler happens to observe channel disconnect.
        self.shutdown();
    }
}

/// The routing read guard a caller may carry into a blocking shard task, so an
/// online reshard cannot flip the shard it resolved while the task waits.
pub(super) type RoutingHold = Option<tokio::sync::OwnedRwLockReadGuard<()>>;

impl ShardWriter {
    /// Run one typed MVCC read of THIS shard on Tokio's blocking pool, off the
    /// writer thread, with the shard's value cipher. `hold` is kept alive until
    /// the read has run.
    pub(super) async fn read_off_writer<T, F>(
        &self,
        hold: RoutingHold,
        read: F,
    ) -> Result<T, String>
    where
        T: Send + 'static,
        F: for<'a> FnOnce(
                &'a Shard,
                medulla_store::redb_store::DurableCrypto<'a>,
            ) -> Result<T, String>
            + Send
            + 'static,
    {
        let shard = self
            .shard
            .upgrade()
            .ok_or_else(|| "redb writer thread is gone".to_string())?;
        #[cfg(feature = "security")]
        let cipher = self.cipher.clone();
        tokio::task::spawn_blocking(move || {
            let _hold = hold;
            #[cfg(feature = "security")]
            let crypto = medulla_store::redb_store::DurableCrypto::new(cipher.as_ref());
            #[cfg(not(feature = "security"))]
            let crypto = medulla_store::redb_store::DurableCrypto::none();
            read(shard.as_ref(), crypto)
        })
        .await
        .map_err(|error| format!("redb snapshot read join error: {error}"))?
    }

    /// A clonable handle for a bounded blocking send into this shard's writer
    /// channel (MEDULLA-ENGINE-PARITY-R001.2). It carries the shard's enqueue
    /// timeout and its stats so a send that waits too long is counted and refused.
    pub(super) fn deadline_sender(&self) -> DeadlineSender {
        DeadlineSender {
            tx: self.tx.clone(),
            timeout: self.enqueue_timeout,
            stats: self.stats.clone(),
        }
    }

    /// Enqueue one writer command with a bounded blocking send on Tokio's
    /// blocking pool: a saturated writer propagates backpressure for at most
    /// `enqueue_timeout`, then refuses with `COMMIT_QUEUE_FULL` and enqueues
    /// nothing. An enqueued command is never dropped.
    pub(super) async fn send_off_reactor(
        &self,
        hold: RoutingHold,
        cmd: Cmd,
        what: &str,
    ) -> Result<(), String> {
        let sender = self.deadline_sender();
        tokio::task::spawn_blocking(move || {
            let _hold = hold;
            sender.send(cmd)
        })
        .await
        .map_err(|error| format!("{what} join error: {error}"))?
    }
}

/// Why [`send_with_deadline`] did not enqueue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DeadlineSendError {
    /// The channel stayed full for the whole timeout.
    Full,
    /// The writer thread is gone.
    Gone,
}

/// Enqueue `cmd` into the bounded writer channel, waiting at most `timeout` for
/// room. On `Full` nothing was enqueued. Must run on the blocking pool.
pub(super) fn send_with_deadline(
    tx: &SyncSender<Cmd>,
    cmd: Cmd,
    timeout: Duration,
) -> Result<(), DeadlineSendError> {
    use std::sync::mpsc::TrySendError;
    let deadline = std::time::Instant::now() + timeout;
    let mut pending = cmd;
    let mut backoff = Duration::from_micros(20);
    loop {
        match tx.try_send(pending) {
            Ok(()) => return Ok(()),
            Err(TrySendError::Disconnected(_)) => return Err(DeadlineSendError::Gone),
            Err(TrySendError::Full(back)) => {
                let now = std::time::Instant::now();
                if now >= deadline {
                    return Err(DeadlineSendError::Full);
                }
                pending = back;
                std::thread::sleep(backoff.min(deadline - now));
                backoff = (backoff * 2).min(Duration::from_millis(2));
            }
        }
    }
}

/// A shard's writer channel plus its enqueue timeout and counters.
pub(super) struct DeadlineSender {
    tx: SyncSender<Cmd>,
    timeout: Duration,
    stats: Arc<RedbCommitStats>,
}

impl DeadlineSender {
    /// Bounded blocking send; maps a full queue to `COMMIT_QUEUE_FULL` and counts
    /// it in `refused_full`.
    pub(super) fn send(&self, cmd: Cmd) -> Result<(), String> {
        send_with_deadline(&self.tx, cmd, self.timeout).map_err(|error| match error {
            DeadlineSendError::Full => {
                self.stats.record_refused_full();
                format!(
                    "{}: redb commit queue stayed full for {} ms; nothing was enqueued, retry with backoff",
                    medulla_types_contract::contract::ServerErrorCode::CommitQueueFull.as_str(),
                    self.timeout.as_millis()
                )
            }
            DeadlineSendError::Gone => "redb writer thread is gone".to_string(),
        })
    }
}
