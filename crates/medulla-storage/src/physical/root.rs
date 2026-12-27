use crate::kernel::StoreOpenOptions;
use crate::owner::{validate_declared_tables_write, validate_manifest_write};
use crate::physical::clean_marker::CleanMarker;
use crate::physical::fault_latch::StorageFaultLatch;
use crate::physical::kept_bindings::KeptBindings;
use crate::physical::manifest::OwnerManifest;
use medulla_direct_state::ephemeral::UnnamedFile;
use medulla_storage_recovery::codec::encode_bounded;
use medulla_storage_recovery::physical::incarnation::{
    persisted_root, require_persisted_root, StoreIncarnation, STORE_ROOT_KEY,
};
use medulla_storage_recovery::physical::integrity::{authenticate_with, PrivatePayloadIntegrity};
use medulla_storage_recovery::physical::write_authority::WriteValidationCounters;
use medulla_storage_recovery::tables::{open_declared_ledger_tables, STORE_ROOT};
use redb::{Database, ReadTransaction, ReadableDatabase, TableHandle, WriteTransaction};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// A panic while holding a store handle lock may have left the handle half-updated;
/// refuse to continue with it rather than recover silently (clippy.toml forbids
/// `PoisonError::into_inner`).
pub(super) const STORE_LOCK_POISONED: &str =
    "store handle lock poisoned: a panic occurred while it was held";

// NOTE: bare `mutation_batches`/`mutation_idempotency`/`mutation_outbox` are
// DELIBERATELY NOT listed here. Those exact names are still the live,
// currently-written table names of `medulla`'s own pre-`medulla-mutation-store`
// per-graph-shard mutation bookkeeping (`src/redb_store.rs`'s `MUTATION_BATCHES` /
// `MUTATION_IDEMPOTENCY` / `MUTATION_OUTBOX` consts) -- an unrelated, currently
// in-service subsystem, not a retired prototype of this crate. A graph shard file
// is intentionally multi-owner (e.g. `medulla_tsdb::store::SeriesStore::open` binds an
// `medulla-mutation-store` scope directly onto a shard path so a measurement lands in
// the SAME `WriteTransaction` as the graph rows -- see
// `medulla_server::persistence::redb_backend::tests::five_modality_atomic_commit`),
// so any table `reject_prototype_names` treats as disqualifying must be a name
// ONLY a genuinely-retired `medulla-mutation-store` schema would ever have produced.
// Listing a name some OTHER live subsystem's table can also legitimately hold
// turns this guard into a false positive on every physical file they share.
const RETIRED_PROTOTYPE_TABLES: &[&str] = &[
    "mutation_versions",
    "mutation_fences",
    "mutation_private_payloads",
    "mutation_store_root_v3",
    "mutation_scope_bindings_v3",
    "mutation_batches_v3",
    "mutation_idempotency_v3",
    "mutation_versions_v3",
    "mutation_fences_v3",
    "mutation_outbox_v3",
    "mutation_private_payloads_v3",
    // The SQL `TableStore`'s private mutation ledger, retired onto
    // `MutationKernel`'s by RF-RULING-006. Unlike the bare
    // `mutation_batches`/`mutation_idempotency`/`mutation_outbox` names above,
    // these five are unambiguous: no live subsystem writes a `__sql_mutation_*__`
    // table, and only `medulla-query`'s retired second ledger ever did. A file still
    // carrying one is quarantined rather than served -- greenfield, so there is
    // no reader for those rows anywhere.
    "__sql_mutation_batches__",
    "__sql_mutation_idempotency__",
    "__sql_mutation_version__",
    "__sql_mutation_fence__",
    "__sql_mutation_outbox__",
];

/// The durability of every write transaction this kernel opens.
///
/// A constant, not an option: `begin_write` is the one path every mutation
/// commit takes, and a weaker level would let redb roll a committed ledger back
/// on crash — un-consuming an acknowledged replay nonce and re-enabling the
/// double apply `record_replay_in` exists to prevent. No caller can select
/// anything else, because there is nothing else to select.
pub const WRITE_DURABILITY: redb::Durability = redb::Durability::Immediate;

/// A redb write transaction whose store authority -- persisted root, owner
/// manifest, declared table census -- [`PhysicalStore::begin_write`] proved
/// inside it (EH-390).
///
/// Only `begin_write` can construct one: the field is private to this module
/// and there is no other constructor. The scope-binding check and every write
/// capability take a `ValidatedWrite`, so code holding a raw
/// `redb::WriteTransaction` cannot reach them at all; skipping the census is a
/// compile error, not a convention. It dereferences to the transaction for
/// row access, which is one-way: a raw transaction never becomes a token.
pub struct ValidatedWrite {
    transaction: WriteTransaction,
    /// The store's clean-shutdown marker (R006.3), removed durably inside
    /// [`Self::commit`] before redb's commit. Declared after `transaction` so
    /// the transaction drops first.
    marker: Option<Arc<CleanMarker>>,
    /// The latch of the store: an I/O error of the commit sets it (R884.1).
    fault: Arc<StorageFaultLatch>,
}

impl ValidatedWrite {
    /// Commit at [`WRITE_DURABILITY`].
    ///
    /// The one place a kernel write transaction ends durably, so the
    /// `redb_commit` phase span (EH-290: the `Durability::Immediate` fsync plus
    /// redb's own page flush) is measured identically for a sole writer and
    /// for a scope group.
    ///
    /// The clean-shutdown marker is removed, and its directory fsynced, BEFORE
    /// redb's commit starts, so no commit can become durable while a marker
    /// exists (MEDULLA-DURABLE-KERNEL-R006.3). An aborted write never reaches this,
    /// so it leaves the marker in place and still valid.
    pub fn commit(self) -> Result<(), String> {
        // A step before this one can have met the I/O error; the database panics on such a commit.
        self.fault.check()?;
        if let Some(marker) = &self.marker {
            // No latch here: redb has not failed. The transaction is dropped, and the next write
            // tries the removal again.
            marker.clear_before_commit()?;
        }
        let _phase = tracing::debug_span!("commit_phase", phase = "redb_commit").entered();
        let fault = self.fault;
        self.transaction
            .commit()
            .map_err(|error| fault.of_commit(&error))
    }

    /// Discard the transaction. When an I/O error ended it, the answer is the refusal of the
    /// latched store, so the caller reports that and not the step that met the error.
    pub fn abort(self) -> Result<(), String> {
        // The database panics when it takes back a transaction after an I/O error; dropping the
        // transaction only closes it, and the next open recovers the file.
        self.fault.check()?;
        let ended = self.transaction.abort();
        self.fault.check()?;
        ended.map_err(|error| error.to_string())
    }
}

impl std::ops::Deref for ValidatedWrite {
    type Target = WriteTransaction;

    fn deref(&self) -> &WriteTransaction {
        &self.transaction
    }
}

/// Non-serializable proof that a store root was derived from and matched the
/// exact physical database.
#[derive(Debug, Clone)]
pub struct StoreHandle {
    pub(crate) incarnation: StoreIncarnation,
}

/// One open physical owner file: its database, its non-forgeable root, its
/// declared owner manifest, and the integrity authority for sealed payloads.
///
/// This is the whole physical authority. It is never handed to a consumer; the
/// kernel issues scoped read, snapshot and write capabilities over it instead.
pub struct PhysicalStore {
    /// `None` once [`Self::close`] released the file; every later open of a
    /// transaction is refused as [`STORE_CLOSED`].
    database: std::sync::RwLock<Option<Database>>,
    /// A second handle of the file, when the file has no name ([`StoreOpenOptions::unnamed`]).
    unnamed: Option<UnnamedFile>,
    pub handle: StoreHandle,
    physical_path: PathBuf,
    private_integrity: Option<Arc<dyn PrivatePayloadIntegrity>>,
    owner_manifest: OwnerManifest,
    /// How this handle was opened — page cache and write authority.
    /// Never part of the store's identity: no digest, manifest or incarnation
    /// check reads it, so the same file opened with different options is the
    /// same store.
    options: StoreOpenOptions,
    /// How often each write-authority check has run on this handle (EH-390).
    validations: WriteValidationCounters,
    /// How this open validated and phase timings (R006.2 diagnosability).
    open_report: OpenReport,
    /// The stored manifest bytes a scoped read last decoded, validated and
    /// found equal to `owner_manifest`. A later read whose single manifest row
    /// holds these exact bytes decodes to the same validated manifest, so it
    /// skips the decode and lineage validation (MEDULLA-DURABLE-KERNEL-R086.9).
    validated_manifest_bytes: std::sync::OnceLock<Vec<u8>>,
    /// Whether a scoped read of this open proved the declared table census and
    /// the persisted root ([`Self::table_authority_is_proven`]).
    table_authority_proven: AtomicBool,
    /// Set once [`Self::database`] handed out the raw database.
    raw_handle_issued: AtomicBool,
    /// Set by the first I/O error of a write and never cleared
    /// (MEDULLA-DURABLE-KERNEL-R884.1).
    fault: Arc<StorageFaultLatch>,
    kept_bindings: KeptBindings,
    /// Clean-shutdown marker (R006.3). MUST stay the last field: its `Drop`
    /// has to run after `database` has been dropped. A live `ValidatedWrite`
    /// holds a second handle, which can only delay that `Drop`, never run it
    /// before the database drops. [`Self::close`] releases it right after the
    /// database for the same reason.
    marker: std::sync::Mutex<Option<Arc<CleanMarker>>>,
}

/// Refusal for a transaction begun on a store [`PhysicalStore::close`] released.
pub const STORE_CLOSED: &str = "the owner store was closed at shutdown";

/// A borrowed open database: the read guard over [`PhysicalStore`]'s handle,
/// held only while a transaction is begun on it.
pub struct OpenDatabase<'a>(std::sync::RwLockReadGuard<'a, Option<Database>>);

impl std::ops::Deref for OpenDatabase<'_> {
    type Target = Database;

    fn deref(&self) -> &Database {
        self.0
            .as_ref()
            .expect("an OpenDatabase is only built over an open handle")
    }
}

/// Where one physical open spent its time, and whether it skipped the O(data)
/// recovery scan because a valid clean-shutdown marker was present.
#[derive(Debug, Clone, Copy, Default)]
pub struct OpenReport {
    pub file_open: std::time::Duration,
    pub table_validation: std::time::Duration,
    pub recovery: std::time::Duration,
    pub recovery_scan_skipped: bool,
}

impl PhysicalStore {
    pub(crate) fn with_marker(mut self, marker: CleanMarker, report: OpenReport) -> Self {
        self.open_report = OpenReport {
            recovery_scan_skipped: marker.skipped_scan(),
            ..report
        };
        self.marker = std::sync::Mutex::new(Some(Arc::new(marker)));
        self
    }

    /// Release the redb handle so the file closes cleanly now, not at process
    /// exit: redb clears its recovery flag on drop, and the clean-shutdown
    /// marker is written once the last marker handle drops after it. A store
    /// still shared through an `Arc` that is never dropped (a served backend's
    /// side stores) would otherwise leave the file flagged for repair.
    /// Idempotent; a transaction begun later is refused as [`STORE_CLOSED`].
    pub fn close(&self) {
        let database = self.database.write().expect(STORE_LOCK_POISONED).take();
        drop(database);
        let marker = self.marker.lock().expect(STORE_LOCK_POISONED).take();
        drop(marker);
    }

    pub(crate) fn physical_path(&self) -> &Path {
        &self.physical_path
    }

    /// Whether [`Self::close`] has not released the file.
    pub(crate) fn is_open(&self) -> bool {
        self.database.read().expect(STORE_LOCK_POISONED).is_some()
    }

    pub(crate) fn validated_manifest_bytes(&self) -> &std::sync::OnceLock<Vec<u8>> {
        &self.validated_manifest_bytes
    }

    pub fn open_report(&self) -> OpenReport {
        self.open_report
    }

    /// The raw database. A transaction begun on it bypasses every authority
    /// check, so this store proves its table authority on each later read.
    pub fn database(&self) -> Result<OpenDatabase<'_>, String> {
        self.raw_handle_issued.store(true, Ordering::SeqCst);
        self.open_database()
    }

    /// Whether an earlier scoped read's proof of the declared table census and
    /// the persisted root still holds, so a read does not repeat it.
    ///
    /// redb locks the file to this one open handle, so only this handle's own
    /// write transactions can change either. [`Self::begin_write`] proves both
    /// inside every such transaction, and a write capability can open neither
    /// an identity table nor an undeclared table. The one other writer is a
    /// raw transaction on [`Self::database`]; once that was handed out, no
    /// proof is kept.
    pub fn table_authority_is_proven(&self) -> bool {
        self.table_authority_proven.load(Ordering::SeqCst)
            && !self.raw_handle_issued.load(Ordering::SeqCst)
    }

    pub(crate) fn table_authority_proved(&self) {
        self.table_authority_proven.store(true, Ordering::SeqCst);
    }

    fn open_database(&self) -> Result<OpenDatabase<'_>, String> {
        let guard = self.database.read().expect(STORE_LOCK_POISONED);
        if guard.is_none() {
            return Err(STORE_CLOSED.to_string());
        }
        Ok(OpenDatabase(guard))
    }

    pub fn incarnation(&self) -> &StoreIncarnation {
        &self.handle.incarnation
    }

    pub fn manifest(&self) -> &OwnerManifest {
        &self.owner_manifest
    }

    /// Begin the one physical write transaction, revalidating physical root,
    /// persisted root, manifest authority and the declared table census first.
    pub fn begin_write(&self) -> Result<ValidatedWrite, String> {
        // The read-only refusal is here as well as in the kernel's withheld
        // mutation authority: one bound is on the token, this one is on the
        // physical file, so neither a leaked token nor a crate-internal caller
        // can write a store that was opened read-only.
        if self.options.is_read_only() {
            return Err("store was opened read-only".to_string());
        }
        self.fault.check()?;
        tracing::debug_span!("commit_phase", phase = "root_validation")
            .in_scope(|| self.validate_physical_root())?;
        let transaction = self.begin_durable_write()?;
        tracing::debug_span!("commit_phase", phase = "write_authority_validation")
            .in_scope(|| self.validate_write_authority(&transaction))?;
        Ok(ValidatedWrite {
            transaction,
            marker: self.marker.lock().expect(STORE_LOCK_POISONED).clone(),
            fault: self.fault.clone(),
        })
    }

    pub(super) fn kept_bindings(&self) -> &KeptBindings {
        &self.kept_bindings
    }

    /// Revalidate the persisted root, the owner manifest and the declared
    /// table census INSIDE a freshly opened write transaction.
    ///
    /// This is the transaction's ONE store-authority check (EH-390): a
    /// capability's later scope proofs rely on it rather than repeating it.
    /// See [`medulla_storage_recovery::physical::write_authority`] for why nothing inside or
    /// outside the transaction can invalidate it before commit.
    fn validate_write_authority(&self, transaction: &WriteTransaction) -> Result<(), String> {
        self.validations.store_authority_checked();
        validate_handle_write(&self.handle, transaction)?;
        let manifest = &self.owner_manifest;
        let persisted =
            validate_manifest_write(transaction, &manifest.physical_identity, manifest.layout)?;
        if persisted != *manifest {
            return Err("cached owner manifest differs from persisted write authority".to_string());
        }
        validate_declared_tables_write(transaction, manifest.layout)
    }

    /// Take redb's single write lock and pin the transaction's durability.
    /// Its own `redb_begin_write` phase is the lock wait EH-290 separates from
    /// the authority checks around it.
    fn begin_durable_write(&self) -> Result<WriteTransaction, String> {
        let _phase = tracing::debug_span!("commit_phase", phase = "redb_begin_write").entered();
        let mut transaction = self
            .open_database()?
            .begin_write()
            .map_err(|error| self.fault.of_begin(&error))?;
        transaction
            .set_durability(WRITE_DURABILITY)
            .map_err(|error| error.to_string())?;
        Ok(transaction)
    }

    pub fn begin_read(&self) -> Result<ReadTransaction, String> {
        self.open_database()?
            .begin_read()
            .map_err(|error| self.fault.of_begin(&error))
    }

    /// [`Self::validate_physical_root`] for a read, which happens for every look at a store. As
    /// long as the path names the file that was opened, through no link, one look proves it.
    /// Anything else gets the full check and its refusal.
    pub(crate) fn validate_physical_root_for_read(&self) -> Result<(), String> {
        if self.handle.incarnation.is_still_at(&self.physical_path) {
            return Ok(());
        }
        self.validate_physical_root()
    }

    pub(crate) fn without_name(mut self, file: UnnamedFile) -> Self {
        self.unnamed = Some(file);
        self
    }

    pub(crate) fn unnamed(&self) -> Option<&UnnamedFile> {
        self.unnamed.as_ref()
    }

    pub(crate) fn is_unnamed(&self) -> bool {
        self.unnamed.is_some()
    }

    /// Refuse a store whose path leads to another file by now. A file without a name can not be
    /// exchanged.
    pub(crate) fn validate_physical_root(&self) -> Result<(), String> {
        self.validations.path_resolved();
        if self.is_unnamed() {
            return Ok(());
        }
        let (derived, canonical) = StoreIncarnation::derive(&self.physical_path)?;
        if derived != self.handle.incarnation || canonical != self.physical_path {
            return Err("mutation store physical root identity changed".to_string());
        }
        Ok(())
    }

    pub(crate) fn authenticate_private(&self, sealed: &[u8], digest: &str) -> Result<(), String> {
        authenticate_with(self.private_integrity.as_deref(), sealed, digest)
    }

    pub(crate) fn private_integrity(&self) -> Option<Arc<dyn PrivatePayloadIntegrity>> {
        self.private_integrity.clone()
    }

    pub(crate) fn from_parts(
        database: Database,
        handle: StoreHandle,
        physical_path: PathBuf,
        private_integrity: Option<Arc<dyn PrivatePayloadIntegrity>>,
        owner_manifest: OwnerManifest,
    ) -> Self {
        Self {
            fault: Arc::new(StorageFaultLatch::new(physical_path.clone())),
            kept_bindings: KeptBindings::default(),
            database: std::sync::RwLock::new(Some(database)),
            unnamed: None,
            handle,
            physical_path,
            private_integrity,
            owner_manifest,
            options: StoreOpenOptions::default(),
            validations: WriteValidationCounters::default(),
            open_report: OpenReport::default(),
            validated_manifest_bytes: std::sync::OnceLock::new(),
            table_authority_proven: AtomicBool::new(false),
            raw_handle_issued: AtomicBool::new(false),
            marker: std::sync::Mutex::new(None),
        }
    }

    /// The latch that the file of `database` sets.
    pub(crate) fn with_fault(mut self, fault: Arc<StorageFaultLatch>) -> Self {
        self.fault = fault;
        self
    }

    /// Apply the open options this handle was created under. Separate from
    /// [`Self::from_parts`] so every existing physical path keeps the default —
    /// which is exactly the behaviour that predates options.
    pub(crate) fn with_options(mut self, options: StoreOpenOptions) -> Self {
        self.options = options;
        self
    }

    pub fn options(&self) -> StoreOpenOptions {
        self.options
    }

    pub(crate) fn validations(&self) -> &WriteValidationCounters {
        &self.validations
    }
}

/// The refusal of a store file that was copied or replaced, with the way out.
const NOT_ITS_OWN_FILE: &str = "mutation store root incarnation mismatch: this file is a copy of \
     the store and is not bound to its new place; stop the engine and run `medulla-server \
     store-upgrade rebind <directory of the file> --confirm`";

/// The refusal of a database without the root of a store. A creation never leaves one, so rows may
/// be lost here and nothing is created in its place.
const NO_ROOT: &str = "the file is a database without the root of a store: it is damaged or was \
     not written by this engine; put it back from a backup, or move it away if nothing in it is \
     needed";

/// Transactional initialization seam for owner bootstrap rows.
pub(crate) fn initialize_in(
    wtx: &WriteTransaction,
    expected: &StoreIncarnation,
) -> Result<StoreHandle, String> {
    expected.validate_digest()?;
    reject_prototype_names(
        wtx.list_tables()
            .map_err(|error| error.to_string())?
            .map(|table| table.name().to_string()),
    )?;
    open_declared_ledger_tables(wtx)?;
    let mut table = wtx
        .open_table(STORE_ROOT)
        .map_err(|error| error.to_string())?;
    match persisted_root(&table)? {
        Some(stored) => {
            if stored != *expected {
                return Err(NOT_ITS_OWN_FILE.to_string());
            }
        }
        None => {
            let bytes = encode_bounded(expected, "mutation store root")?;
            table
                .insert(STORE_ROOT_KEY, bytes.as_slice())
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(StoreHandle {
        incarnation: expected.clone(),
    })
}

pub(crate) fn initialize_strict_in(
    wtx: &WriteTransaction,
    expected: &StoreIncarnation,
    manifest: &OwnerManifest,
) -> Result<StoreHandle, String> {
    manifest.validate()?;
    initialize_in(wtx, expected)
}

pub fn store_handle(incarnation: StoreIncarnation) -> StoreHandle {
    StoreHandle { incarnation }
}

pub(crate) fn validate_incarnation_read(
    rtx: &ReadTransaction,
    expected: &StoreIncarnation,
) -> Result<(), String> {
    reject_prototype_names(
        rtx.list_tables()
            .map_err(|error| error.to_string())?
            .map(|table| table.name().to_string()),
    )?;
    let root = rtx.open_table(STORE_ROOT).map_err(|error| match error {
        redb::TableError::TableDoesNotExist(_) => NO_ROOT.to_string(),
        error => error.to_string(),
    })?;
    if require_persisted_root(&root)? != *expected {
        return Err(NOT_ITS_OWN_FILE.to_string());
    }
    Ok(())
}

pub(crate) fn validate_handle_write(
    handle: &StoreHandle,
    wtx: &WriteTransaction,
) -> Result<(), String> {
    reject_prototype_names(
        wtx.list_tables()
            .map_err(|error| error.to_string())?
            .map(|table| table.name().to_string()),
    )?;
    let table = wtx
        .open_table(STORE_ROOT)
        .map_err(|error| error.to_string())?;
    let stored = require_persisted_root(&table)?;
    if stored != handle.incarnation {
        return Err("mutation store handle does not match persisted root".to_string());
    }
    Ok(())
}

pub(crate) fn reject_prototype_names(
    mut names: impl Iterator<Item = String>,
) -> Result<(), String> {
    if names.any(|name| is_retired_prototype_table(&name)) {
        return Err(
            "incompatible prototype mutation tables require quarantine before serving".to_string(),
        );
    }
    Ok(())
}

pub fn is_retired_prototype_table(name: &str) -> bool {
    RETIRED_PROTOTYPE_TABLES.contains(&name)
}

#[cfg(any(test, feature = "test-support"))]
pub fn retired_prototype_table_names() -> &'static [&'static str] {
    RETIRED_PROTOTYPE_TABLES
}
