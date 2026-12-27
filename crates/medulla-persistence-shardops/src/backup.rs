//! Online consistent BACKUP + RESTORE + PITR foundation (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore).
//!
//! ## What it solves
//!
//! MEDULLA-030 (`shard_migrate`) can copy a durable store verbatim, but only OFFLINE — the
//! engine must be stopped because it opens each authoritative shard exclusively. A
//! disaster-recovery story needs a **consistent backup taken while the engine RUNS**,
//! and a matching restore. This is that.
//!
//! ## Online consistent backup — no stop-the-world, and no table list
//!
//! `RedbBackend::backup` calls
//! `write_bundle_shard` once per shard, which is one call to
//! [`medulla_storage::backup_recovery_store`] on that shard file's `StorageKernel`.
//! The kernel takes its own MVCC snapshot (CONCEPT:MEDULLA-KG.storage.snapshot-read-off-writer) of the LIVE writer's
//! store — redb 4.1 is MVCC, so it sees the shard's LATEST COMMITTED state and runs
//! CONCURRENTLY with the single writer (no writer involvement, no group-commit, no
//! quiesce) — and copies, into a fresh bundle file:
//!
//! * every table of the DECLARED `OwnerLayout::GraphShard` census
//!   (`copy_declared_owner_tables`), and
//! * every ledger table of the authoritative list (`visit_ledger_content_tables!`),
//!   rebinding each logical scope to the destination's own physical root.
//!
//! That census is the whole point. Unlike `shard_migrate`/`online_reshard`, which route
//! rows by graph, **nothing here is graph-filtered — the whole shard moves as one unit**,
//! which is exactly the operation the kernel already owns. WD5-BUG-04 (and the
//! BUG-CX-016/BUG-CX-054 class before it) was a hand-maintained copy list that silently
//! omitted 30 tables; a list nobody maintains cannot omit anything, so "no table is
//! silently missed" stopped being a property this module asserts and became one it
//! cannot violate. The same census carries, for free and without a line of code here:
//!
//! * value blobs byte-for-byte (no decode/unseal), so encryption-at-rest survives
//!   WITHOUT the key and the tamper-evident hash-chained `audit_chain`
//!   (CONCEPT:MEDULLA-KG.sharding.row-level-security) stays verifiable;
//! * `encryption_canary` — a declared FileWide owner table — so a restore retains the
//!   original key identity/version boundary and cannot silently establish a new canary
//!   under a different key;
//! * the file-wide Raft log/meta, the cross-shard 2PC records and the matview key
//!   spaces, so the shard-0-only special case is gone as well;
//! * the MutationKernel ledger (receipts, idempotency, versions, fences, outbox,
//!   deliveries, cursors, replay evidence, classes) — the shard's own retired private
//!   `mutation_*` tables no longer exist, and the ledger that replaced them is copied by
//!   the same authoritative list rather than by eight more hand-written copies.
//!
//! `backup_recovery_store` validates the destination before returning, so a bundle shard
//! is a proven-recoverable owner file, and its [`RecoveryStoreCounts`] census is what the
//! manifest records per shard.
//!
//! **Cross-shard consistency** rides the commit-before-ack guarantee (CONCEPT:MEDULLA-KG.backend.authoritative-dispatch):
//! any ACKED write is already durably committed, so each per-shard snapshot — opened
//! independently — sees a self-consistent committed prefix of the durable history. The
//! backup brackets those copies with cryptographic change tokens for both the admin
//! saga ledger ([`medulla_storage::recovery_store_fingerprint`]) and the shard's cross-shard
//! prepare/decision records (`xshard_recovery_boundary`). If either recovery boundary
//! changes, no manifest is published and the caller retries. A stable prepared parent
//! is safe because its authenticated recovery plan remains available for idempotent
//! startup replay.
//!
//! ## Bundle format — a portable shard set + manifest
//!
//! A backup bundle is a directory holding:
//!
//! * `graph-<n>.redb` — one verbatim kernel owner file per shard for every K,
//!   using the MEDULLA-026 `shard_filename` names, so
//!   the bundle IS a valid durable shard set on its own.
//! * `admin-mutations.redb` — the portable local projection of placement-group
//!   consensus: admin coordinator receipts, fences, child outbox rows and
//!   authenticated encrypted plans for prepared parents.
//! * the NON-SHARD durable stores a restore is incomplete without — `rbac.redb`
//!   (roles, grants, registered identities, bootstrap lifecycle), `kv.redb`,
//!   `node_info.redb` and `catalog.redb`. See [`super::durable_stores`].
//! * every other store with original records: files and their S3 index, time series, statecharts
//!   and the scheduler policy.
//! * `MANIFEST.json` — [`BackupManifest`]: format version, state of the bundle, engine version, shard count K,
//!   caller-supplied timestamp, opaque label reference, the per-shard recovery census,
//!   exact portable-file digests, the `bundled_stores` inventory, and the
//!   `excluded_stores` map naming every durable store this bundle deliberately does NOT
//!   carry, WITH ITS REASON.
//!
//! ## Scope is declared, never implied (BUG-PE-054)
//!
//! Before this the bundle held graph shards + `admin-mutations.redb` and NOTHING else,
//! while the manifest described only what it had captured. A restore therefore came up
//! with no RBAC/identity state at all — a backup that silently cannot restore identity
//! is worse than no backup, because it is trusted. redb's exclusive per-file lock means
//! this module can never simply open a sibling store, so the two halves of the fix are:
//! the caller hands in the live handles it owns ([`medulla_server_api::api::persistence::BundledStoreSource`]),
//! and everything still left out is NAMED IN THE MANIFEST with the reason it was left
//! out. `durable_stores`' `registry_covers_every_redb_store` test is what stops a future
//! `.redb` from being silently forgotten again.
//!
//! ## Restore — verbatim import, re-shard-on-restore
//!
//! [`restore_bundle`] validates the manifest — including re-deriving every bundle
//! shard's census from the FILE and comparing it to what the manifest claims — then
//! rebuilds a persist-dir from the bundle by DELEGATING to MEDULLA-030's
//! [`shard_migrate::migrate_shards`]: the bundle's shard files are exactly the canonical
//! `graph-<n>.redb` set that tool consumes. Restoring at the manifest's own K is a 1:1
//! verbatim row import; restoring at a DIFFERENT K re-shards on restore (each graph
//! re-routed by the SAME MEDULLA-026 `FNV-1a % K`). No decode/re-derive — the audit chain and
//! at-rest ciphertext survive the round trip.
//!
//! ## Point-in-time recovery (PITR)
//!
//! The bundle plus the durable ledger/WAL tail are the low-RPO/RTO DR primitives:
//! restore the latest bundle, then replay the durable ledger tail forward to a target
//! instant. The replay-to-timestamp mechanism is documented in `docs/deployment.md`
//! ("Point-in-time recovery"); this module builds the backup + restore halves it rides.

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use medulla_protocol_types_result_contract::storage_wire::{
    RecoveryStoreCounts, StoreEntry, StoreState,
};
use medulla_types_contract::backup_bundle_machine::{
    BackupBundleEvent, BackupBundleState, BACKUP_BUNDLE_MACHINE,
};
use medulla_types_contract::transition_refused::MachineState as _;
use redb::ReadableTable;
use sha2::{Digest, Sha256};

use crate::bundle_references::ReferenceCheck;
use crate::durable_stores::{states_of_older_bundle, store_notices};
use crate::refused_check::{Refusal, RefusedCheck};
use crate::restore_run::{RestoreRun, RESTORE_STAGING_DIR};
use crate::shard_migrate;
use crate::store_copy_upgrade::upgrade_verified_copy;
use medulla_store::redb_store::shard::Shard;
use medulla_store::redb_store::XSHARD_DECISION;
use medulla_store::redb_store::XSHARD_DECISION_CERTIFICATE;
use medulla_store::redb_store::XSHARD_PREPARE;

/// The bundle manifest file name.
pub const MANIFEST_FILE: &str = "MANIFEST.json";

/// The backup bundle on-disk format version. Bumped only on an incompatible layout
/// change; `restore_bundle` refuses a newer format than it understands.
///
/// Version 5 is the kernel-census manifest: the hand-counted row dimensions
/// (`nodes`/`edges`/`ledger`/`semantic`/`audit`/`auxiliary`/`global`/
/// `capability_and_resource`) are replaced by [`BackupManifest::shard_counts`], the
/// per-shard [`RecoveryStoreCounts`] the kernel derives from the declared census. A
/// version-4 bundle cannot be read as one, and must not be: its counters described a
/// copy list that no longer exists.
///
/// Version 6 names the state of every store ([`BackupManifest::stores`],
/// MEDULLA-DURABLE-KERNEL-R862.18) and holds the files, time series, statecharts and the scheduler
/// policy.
pub const BUNDLE_FORMAT_VERSION: u32 = 6;

/// The form before [`BUNDLE_FORMAT_VERSION`], which a restore still opens. It names no states;
/// [`read_manifest`] derives them and says what the bundle lacks.
pub const FORMAT_WITHOUT_STATES: u32 = 5;

/// Separate coordinator store file captured with every portable bundle.
pub const ADMIN_MUTATIONS_FILE: &str = "admin-mutations.redb";
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
const MAX_BACKUP_SHARDS: usize = 64;

/// The cross-shard recovery boundary of ONE shard file: a cryptographic change token
/// over the in-doubt participant records and retained coordinator decisions, plus the
/// count of each.
///
/// A backup compares the whole boundary before and after its per-shard copies. Any
/// prepare/decision transition makes the in-progress bundle unpublished, rather than
/// presenting a fuzzy cross-shard cut as a recovery point. The counts ride along
/// because they are read from the same two tables in the same pass — the operator
/// receipt reports "how many in-doubt records is this bundle carrying", and reading
/// them twice would be a second census of the same rows.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct XshardRecoveryBoundary {
    pub(crate) fingerprint: [u8; 32],
    /// In-doubt cross-shard participant prepare records.
    pub(crate) prepares: u64,
    /// Retained cross-shard coordinator decisions.
    pub(crate) decisions: u64,
    /// Sealed coordinator-decision certificates.
    pub(crate) certificates: u64,
}

/// Read one shard file's cross-shard recovery boundary.
///
/// `xshard_prepare` and `xshard_decision` are FileWide (`TableScope::StorePrivate`)
/// tables, so this is a control-scope read: the boundary belongs to the file, not to
/// any one graph. This stays hand-written — deliberately — because it must be NARROW.
/// `recovery_store_fingerprint` over the shard's whole ledger would also change on
/// every ordinary committed write, which would make an online backup of a serving
/// shard unpublishable by construction; the boundary that invalidates a bundle is a
/// 2PC transition, not any write at all.
pub(crate) fn xshard_recovery_boundary(shard: &Shard) -> Result<XshardRecoveryBoundary, String> {
    fn field(hasher: &mut Sha256, value: &[u8]) {
        hasher.update((value.len() as u64).to_be_bytes());
        hasher.update(value);
    }

    let read = shard.control_read()?;
    let mut hasher = Sha256::new();
    let mut prepares = 0u64;
    let mut decisions = 0u64;
    field(&mut hasher, b"prepare");
    let prepare = read.open_owner_table(XSHARD_PREPARE)?;
    for row in prepare.iter().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let (transaction_id, group_id) = key.value();
        field(&mut hasher, transaction_id.as_bytes());
        field(&mut hasher, &group_id.to_be_bytes());
        field(&mut hasher, value.value());
        prepares = prepares.saturating_add(1);
    }
    drop(prepare);
    field(&mut hasher, b"decision");
    let decision = read.open_owner_table(XSHARD_DECISION)?;
    for row in decision.iter().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        field(&mut hasher, key.value().as_bytes());
        field(&mut hasher, &[value.value()]);
        decisions = decisions.saturating_add(1);
    }
    drop(decision);
    let mut certificates = 0u64;
    field(&mut hasher, b"certificate");
    let certificate = read.open_owner_table(XSHARD_DECISION_CERTIFICATE)?;
    for row in certificate.iter().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        field(&mut hasher, key.value().as_bytes());
        field(&mut hasher, value.value());
        certificates = certificates.saturating_add(1);
    }
    drop(certificate);
    Ok(XshardRecoveryBoundary {
        fingerprint: hasher.finalize().into(),
        prepares,
        decisions,
        certificates,
    })
}

/// Stable digest-only view used by the online-backup bracket.  Keep the
/// prepare/decision census in [`xshard_recovery_boundary`] as the single read
/// implementation; callers that only need the change token must not duplicate
/// its table walk.
pub fn xshard_recovery_fingerprint(shard: &Shard) -> Result<[u8; 32], String> {
    Ok(xshard_recovery_boundary(shard)?.fingerprint)
}

/// Outcome of a backup run (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore) — the shard count + the census the kernel
/// derived for every file the bundle carries.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BackupReport {
    /// Number of shard files written into the bundle (= K).
    pub shards: usize,
    /// Per-shard recovery census, in shard order, exactly as
    /// [`medulla_storage::backup_recovery_store`] validated each bundle file.
    ///
    /// This is the ONE counter. The dimensions the hand-written copy loops used to
    /// increment (`nodes`, `edges`, `audit`, `capability_and_resource`, …) were a
    /// second census of the same rows, maintained by the same list that WD5-BUG-04
    /// found 30 tables missing from; a backup's completeness is now read back from the
    /// file it wrote instead of reported by the loop that wrote it.
    pub shard_counts: Vec<RecoveryStoreCounts>,
    /// In-doubt cross-shard participant prepare records the bundle carries.
    pub xshard_prepares: u64,
    /// Retained cross-shard coordinator decisions the bundle carries.
    pub xshard_decisions: u64,
    /// Integrity totals for the separate admin coordinator ledger.
    pub admin_mutations: RecoveryStoreCounts,
    /// Non-shard durable stores copied into the bundle, as `file name → rows copied`
    /// (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore).
    pub bundled_stores: BTreeMap<String, u64>,
    /// The state of every store, by its path in the data directory.
    pub stores: BTreeMap<String, StoreEntry>,
    /// What the check of the references to files found.
    pub references: ReferenceCheck,
    /// Stable, non-secret encryption key identity captured from the live store.
    /// Material is never included in a report or bundle manifest.
    pub encryption_key_id: Option<String>,
    /// Version of the encryption key identity; never key material.
    pub encryption_key_version: Option<String>,
}

impl BackupReport {
    /// Fold one shard's census into the report, in shard order.
    pub fn add_shard(&mut self, counts: RecoveryStoreCounts) {
        self.shard_counts.push(counts);
    }

    /// Distinct graph scopes captured across every shard.
    pub fn graph_scopes(&self) -> u64 {
        graph_scopes(&self.shard_counts)
    }

    /// What a person has to know about the bundle, one sentence each.
    pub fn notices(&self) -> Vec<String> {
        let mut notices = store_notices(&self.stores);
        notices.extend(self.references.notices());
        notices
    }
}

/// Distinct graph scopes a shard set carries.
///
/// Every shard file binds exactly one reserved control scope at open — that is what
/// lets the boot scan read the catalog before any graph is known — and one serving
/// scope per graph it hosts. So the graph count IS the census: total scope bindings
/// minus one control scope per file. Unlike a row total it is invariant across a
/// re-shard, because re-sharding moves a graph's scope between files without creating
/// or destroying one.
pub fn graph_scopes(counts: &[RecoveryStoreCounts]) -> u64 {
    counts.iter().fold(0u64, |total, shard| {
        total.saturating_add(shard.scope_bindings.saturating_sub(1))
    })
}

/// The bundle manifest (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore) — serialized to `MANIFEST.json` at backup and
/// validated at restore. All non-derived fields (timestamp, label reference, engine version) are
/// CALLER-SUPPLIED — this module never calls `Date::now` (no wall-clock / randomness in
/// library code).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupManifest {
    /// On-disk bundle format version ([`BUNDLE_FORMAT_VERSION`]).
    pub format_version: u32,
    /// The state of the bundle ([`BACKUP_BUNDLE_MACHINE`]); a restore opens only a sealed one. A
    /// manifest of [`FORMAT_WITHOUT_STATES`] has none and was written last.
    #[serde(default = "sealed")]
    pub state: BackupBundleState,
    /// Engine version that produced the bundle (caller-supplied, e.g. `CARGO_PKG_VERSION`).
    pub engine_version: String,
    /// Shard count K — the number of `graph*.redb` files in the bundle.
    pub shard_count: usize,
    /// Caller-supplied Unix-seconds timestamp of the backup.
    pub timestamp: u64,
    /// Opaque SHA-256 reference to the caller-supplied label (including empty).
    pub label_ref: String,
    /// Per-shard recovery census, in shard order. [`read_manifest`] re-derives this
    /// from the bundle files themselves and refuses a manifest that disagrees, so the
    /// declaration is checkable rather than merely recorded.
    #[serde(deserialize_with = "read_shard_counts")]
    pub shard_counts: Vec<RecoveryStoreCounts>,
    /// Retained in-doubt participant records needed by recovery.
    pub xshard_prepares: u64,
    /// Retained coordinator decisions needed to resolve prepared participants.
    pub xshard_decisions: u64,
    /// Integrity totals for the separate admin coordinator ledger.
    #[serde(deserialize_with = "read_counts")]
    pub admin_mutations: RecoveryStoreCounts,
    /// Stable, non-secret encryption key identity required to open this bundle.
    /// `None` means the source store used plaintext values; no key material is ever
    /// written to the manifest.
    #[serde(default)]
    pub encryption_key_id: Option<String>,
    /// Version of the encryption key identity; never key material.
    #[serde(default)]
    pub encryption_key_version: Option<String>,
    /// Non-shard durable stores captured in this bundle, as `file name → rows copied`.
    #[serde(default)]
    pub bundled_stores: BTreeMap<String, u64>,
    /// Durable stores this bundle deliberately does NOT capture, as
    /// `file name → reason` (from
    /// [`durable_stores::DURABLE_STORES`](super::durable_stores::DURABLE_STORES)).
    /// A bundle that documents its own scope cannot silently mislead an operator into
    /// trusting a restore it was never able to perform.
    #[serde(default)]
    pub excluded_stores: BTreeMap<String, String>,
    /// The state of every store, by its path in the data directory
    /// (MEDULLA-DURABLE-KERNEL-R862.18). A manifest of [`FORMAT_WITHOUT_STATES`] has none.
    #[serde(default)]
    pub stores: BTreeMap<String, StoreEntry>,
    /// Exact SHA-256 for every portable graph shard and coordinator store.
    /// Keys are bundle-local generic file names, never host paths.
    pub file_digests: BTreeMap<String, String>,
}

fn sealed() -> BackupBundleState {
    BackupBundleState::Sealed
}

/// A count that format 5 manifests of version 3.3.5 and earlier carry. It counts batches in a
/// state no version ever recorded, so it is always 0 and says nothing about the bundle.
const RETIRED_COUNT: &str = "aborted";

/// The counts of one store file as a manifest declares them (MEDULLA-DURABLE-KERNEL-R862.1).
/// [`RETIRED_COUNT`] is dropped; every other unknown field is refused.
fn declared_counts(
    mut fields: serde_json::Map<String, serde_json::Value>,
) -> Result<RecoveryStoreCounts, String> {
    if fields.remove(RETIRED_COUNT).is_some_and(|count| count != 0) {
        return Err(format!("the retired count `{RETIRED_COUNT}` is not 0"));
    }
    serde_json::from_value(fields.into()).map_err(|error| error.to_string())
}

fn read_counts<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<RecoveryStoreCounts, D::Error> {
    let fields = serde::Deserialize::deserialize(deserializer)?;
    declared_counts(fields).map_err(serde::de::Error::custom)
}

fn read_shard_counts<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<RecoveryStoreCounts>, D::Error> {
    let shards: Vec<_> = serde::Deserialize::deserialize(deserializer)?;
    let counts: Result<_, _> = shards.into_iter().map(declared_counts).collect();
    counts.map_err(serde::de::Error::custom)
}

impl BackupManifest {
    /// Distinct graph scopes this bundle carries: total scope bindings minus one
    /// reserved control scope per shard file, which is invariant across a re-shard.
    pub fn graph_scopes(&self) -> u64 {
        graph_scopes(&self.shard_counts)
    }

    fn from_report(
        report: &BackupReport,
        engine_version: &str,
        timestamp: u64,
        label: &str,
        file_digests: BTreeMap<String, String>,
        state: BackupBundleState,
    ) -> Self {
        Self {
            format_version: BUNDLE_FORMAT_VERSION,
            state,
            engine_version: engine_version.to_string(),
            shard_count: report.shards,
            timestamp,
            label_ref: opaque_text_ref(label),
            shard_counts: report.shard_counts.clone(),
            xshard_prepares: report.xshard_prepares,
            xshard_decisions: report.xshard_decisions,
            admin_mutations: report.admin_mutations,
            encryption_key_id: report.encryption_key_id.clone(),
            encryption_key_version: report.encryption_key_version.clone(),
            bundled_stores: report.bundled_stores.clone(),
            excluded_stores: left_out(&report.stores),
            stores: report.stores.clone(),
            file_digests,
        }
    }
}

/// Derive the replay bounds an offline restore may order a point-in-time
/// target against, from the ONE manifest `restore_bundle` already re-derives
/// (``read_manifest``): the captured bundle records exactly the ledger state
/// its census declared, so the ceiling of retained xshard coordinator
/// decisions IS the last replayable sequence of that archive, and the
/// caller-supplied backup timestamp converts to the fixed-width RFC3339 UTC
/// form the target ordering compares. Derived, never invented: every field
/// comes from data the validation pass above already checked.
pub fn archive_bounds_from_manifest(
    manifest: &BackupManifest,
) -> Result<medulla_storage_recovery::recovery::archive::ArchiveBounds, String> {
    Ok(medulla_storage_recovery::recovery::archive::ArchiveBounds {
        begin_sequence: 0,
        end_sequence: manifest.xshard_decisions,
        end_time: rfc3339_from_timestamp(manifest.timestamp),
    })
}

/// RFC3339 UTC from a caller-supplied Unix-seconds timestamp (fixed-width
/// `YYYY-MM-DDTHH:MM:SSZ`, civil-from-days). No clock dependency: the instant
/// is caller-supplied, the library never reads a wall clock, and the fixed
/// `Z`-suffixed width keeps the lexicographic ordering
/// [`medulla_storage_recovery::recovery::archive::replay_to`] uses on `Time` targets total.
pub fn rfc3339_from_timestamp(unix_seconds: u64) -> String {
    let days = (unix_seconds / 86_400) as i64;
    let secs_of_day = unix_seconds % 86_400;
    // Howard Hinnant's civil_from_days: days since 1970-01-01 -> (y, m, d).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        secs_of_day / 3600,
        (secs_of_day % 3600) / 60,
        secs_of_day % 60
    )
}

/// An opaque `sha256:<hex>` reference to `value`, so the manifest never carries the text itself.
pub fn opaque_text_ref(value: &str) -> String {
    use std::fmt::Write as _;

    let digest = Sha256::digest(value.as_bytes());
    let mut encoded = String::with_capacity(64);
    for byte in digest {
        let _ = write!(encoded, "{byte:02x}");
    }
    format!("sha256:{encoded}")
}

fn is_sha256_ref(value: &str) -> bool {
    value.len() == 71
        && value.starts_with("sha256:")
        && value[7..]
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn valid_key_metadata_component(value: &str, max_bytes: usize) -> bool {
    !value.is_empty() && value.len() <= max_bytes && !value.chars().any(char::is_control)
}

/// The `sha256:<hex>` digest of the file at `path`, streamed.
pub fn file_sha256(path: &Path) -> Result<String, String> {
    let mut stream = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let count = stream
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(format!("sha256:{}", hex::encode(hasher.finalize())))
}

fn portable_file_digests(
    dir: &Path,
    shard_files: &[PathBuf],
    bundled_stores: &BTreeMap<String, u64>,
) -> Result<BTreeMap<String, String>, String> {
    let mut files = Vec::with_capacity(shard_files.len() + 1 + bundled_stores.len());
    for path in shard_files {
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| "backup contains a non-portable file name".to_string())?;
        files.push((name.to_string(), path.clone()));
    }
    for name in
        std::iter::once(ADMIN_MUTATIONS_FILE).chain(bundled_stores.keys().map(String::as_str))
    {
        files.push((name.to_string(), dir.join(name)));
    }
    let mut digests = BTreeMap::new();
    for (name, path) in files {
        // A file in a folder of the bundle is not in the bundle when that folder is a link.
        let folders = Path::new(&name).ancestors().skip(1);
        let mut folders = folders.filter(|folder| *folder != Path::new(""));
        let unavailable = |_| "backup contains an unavailable portable file".to_string();
        let inside = folders.try_fold(true, |inside, folder| {
            std::fs::symlink_metadata(dir.join(folder)).map(|found| inside && found.is_dir())
        });
        let metadata = std::fs::symlink_metadata(&path).map_err(unavailable)?;
        if !inside.map_err(unavailable)? || !metadata.is_file() {
            return Err("backup portable files must be regular files".to_string());
        }
        if digests.insert(name, file_sha256(&path)?).is_some() {
            return Err("backup contains a duplicate portable file name".to_string());
        }
    }
    Ok(digests)
}

/// Re-derive the recovery census of a shard set from the FILES, in shard order.
///
/// Opened READ-ONLY, exactly as the coordinator store is: a bundle's bytes are what
/// [`portable_file_digests`] hashes, so validating one may never open a write
/// transaction against it. `open_read_only` derives the store's physical identity from
/// `(dev, ino)` only, so a bundle staged under a different path still validates.
fn shard_census(shard_files: &[PathBuf]) -> Result<Vec<RecoveryStoreCounts>, String> {
    let mut census = Vec::with_capacity(shard_files.len());
    for path in shard_files {
        let store = medulla_storage_recovery::physical::read_only::open_read_only(path, None)
            .map_err(|error| {
                format!(
                    "shard {} is not a readable owner file: {error}",
                    path.display()
                )
            })?;
        census.push(medulla_storage::validate_recovery_store_read_only(&store)?);
    }
    Ok(census)
}

/// The census of a bundle's shard files, by content under the root each carries. A bundle may
/// have been copied to new inodes, which [`shard_census`]'s physical-root check refuses; a
/// bundle is proven by content and by the manifest's file digests instead
/// (MEDULLA-DURABLE-KERNEL-R862.1).
fn bundle_shard_census(shard_files: &[PathBuf]) -> Result<Vec<RecoveryStoreCounts>, String> {
    shard_files
        .iter()
        .map(|path| {
            medulla_storage::validate_bundle_file_read_only(path, None).map_err(|error| {
                format!(
                    "shard {} is not a readable owner file: {error}",
                    path.display()
                )
            })
        })
        .collect()
}

/// Copy ONE shard file into `dst_path` (a fresh bundle file) and return the census the
/// kernel validated on it (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore). Called once per shard by
/// `RedbBackend::backup`.
///
/// The whole shard moves as one unit — no `is_shard0` special case, because the
/// file-wide Raft, 2PC and matview tables are declared owner tables of the same census
/// as the per-graph ones, and a census does not need to be told which file it is
/// looking at.
///
/// `snapshot` is the state to copy, taken when no change of a row waited outside its block.
pub fn write_bundle_shard(
    source: &Shard,
    snapshot: &medulla_storage::CopySnapshot,
    dst_path: &Path,
) -> Result<RecoveryStoreCounts, String> {
    medulla_storage::backup_recovery_snapshot(source.kernel(), snapshot, dst_path)
        .map_err(|error| format!("bundle shard {}: {error}", dst_path.display()))
}

/// The first fields of a manifest: enough to tell whether the rest can be read.
#[derive(serde::Deserialize)]
struct ManifestHeader {
    format_version: u32,
    #[serde(default)]
    state: Option<BackupBundleState>,
}

impl ManifestHeader {
    /// The state of the bundle. The form before the states was written only when the bundle was
    /// complete.
    fn state(&self) -> Result<BackupBundleState, String> {
        match (self.format_version, self.state) {
            (FORMAT_WITHOUT_STATES, None) => Ok(BackupBundleState::Sealed),
            (BUNDLE_FORMAT_VERSION, Some(state)) => Ok(state),
            (BUNDLE_FORMAT_VERSION, None) => {
                Err("the bundle manifest does not name the state of the bundle".to_string())
            }
            _ => Err(format!(
                "bundle format version {} is not the portable coordinator-aware format ({})",
                self.format_version, BUNDLE_FORMAT_VERSION
            )),
        }
    }
}

/// One backup that is being written. Its state is a field of the manifest from the start on, so a
/// bundle that was cut off says that it is incomplete (MEDULLA-DURABLE-KERNEL-R862.18).
#[derive(Debug)]
pub struct OpenBundle {
    dir: PathBuf,
    state: BackupBundleState,
}

impl OpenBundle {
    /// Begin a bundle in `dir`. What an unfinished backup left there is removed; a sealed bundle
    /// is refused.
    pub fn begin(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        let state = if dir.join(MANIFEST_FILE).exists() {
            let state = manifest_header(&manifest_bytes(dir)?)?
                .state()?
                .apply(BackupBundleEvent::Restart)
                .map_err(|refused| format!("the directory holds a backup: {refused}"))?;
            clear_directory(dir).map_err(|error| error.to_string())?;
            state
        } else {
            BACKUP_BUNDLE_MACHINE.initial
        };
        let bundle = Self {
            dir: dir.to_path_buf(),
            state,
        };
        bundle.write_state()?;
        Ok(bundle)
    }

    fn write_state(&self) -> Result<(), String> {
        let header = serde_json::json!({
            "format_version": BUNDLE_FORMAT_VERSION,
            "state": self.state,
        });
        replace_manifest(&self.dir, &header)
    }

    fn advance(&mut self, event: BackupBundleEvent) -> Result<(), String> {
        self.state = self
            .state
            .apply(event)
            .map_err(|refused| refused.to_string())?;
        Ok(())
    }

    /// Every store is copied and checked: write the whole manifest, which seals the bundle
    /// (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore).
    pub fn seal(
        mut self,
        report: &BackupReport,
        engine_version: &str,
        timestamp: u64,
        label: &str,
    ) -> Result<BackupManifest, String> {
        let shard_files = medulla_store::redb_layout::discover_current_shards(&self.dir)?;
        if shard_files.len() != report.shards || report.shard_counts.len() != report.shards {
            return Err("backup shard-file count changed before publication".to_string());
        }
        let file_digests = portable_file_digests(&self.dir, &shard_files, &report.bundled_stores)?;
        self.advance(BackupBundleEvent::Seal)?;
        let manifest = BackupManifest::from_report(
            report,
            engine_version,
            timestamp,
            label,
            file_digests,
            self.state,
        );
        replace_manifest(&self.dir, &manifest)?;
        Ok(manifest)
    }
}

/// The backup in `dir` was refused: its bundle says so, when it still can be written.
pub fn fail_bundle(dir: &Path) {
    let failed = manifest_bytes(dir)
        .and_then(|bytes| manifest_header(&bytes)?.state())
        .and_then(|state| {
            let mut bundle = OpenBundle {
                dir: dir.to_path_buf(),
                state,
            };
            bundle.advance(BackupBundleEvent::Fail)?;
            bundle.write_state()
        });
    if let Err(error) = failed {
        tracing::warn!("the refused backup is not marked as failed: {error}");
    }
}

fn clear_directory(dir: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Put `content` in the place of the manifest in one step, durably.
fn replace_manifest(dir: &Path, content: &impl serde::Serialize) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(content).map_err(|e| e.to_string())?;
    if json.len() as u64 > MAX_MANIFEST_BYTES {
        return Err("the backup manifest exceeds the size a restore reads".to_string());
    }
    let temporary_path = dir.join(".MANIFEST.json.tmp");
    let written = std::fs::File::create(&temporary_path)
        .and_then(|mut file| file.write_all(&json).and_then(|()| file.sync_all()))
        .and_then(|()| std::fs::rename(&temporary_path, dir.join(MANIFEST_FILE)))
        .and_then(|()| medulla_direct_state::durable_directory::sync_directory(dir));
    written.map_err(|error| {
        let _ = std::fs::remove_file(&temporary_path);
        error.to_string()
    })
}

fn manifest_header(bytes: &[u8]) -> Result<ManifestHeader, String> {
    serde_json::from_slice(bytes).map_err(|error| format!("parse bundle manifest failed: {error}"))
}

fn manifest_bytes(dir: &Path) -> Result<Vec<u8>, String> {
    let path = dir.join(MANIFEST_FILE);
    let metadata =
        std::fs::symlink_metadata(&path).map_err(|_| "read bundle manifest failed".to_string())?;
    if metadata.file_type().is_symlink()
        || !metadata.is_file()
        || metadata.len() > MAX_MANIFEST_BYTES
    {
        return Err("backup manifest must be a bounded regular file".to_string());
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    std::fs::File::open(&path)
        .and_then(|file| file.take(MAX_MANIFEST_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|_| "read bundle manifest failed".to_string())?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err("backup manifest exceeds the size limit".to_string());
    }
    Ok(bytes)
}

/// The manifest of a sealed bundle.
fn read_manifest_file(dir: &Path) -> Result<BackupManifest, String> {
    let bytes = manifest_bytes(dir)?;
    let state = manifest_header(&bytes)?.state()?;
    if state != BackupBundleState::Sealed {
        return Err(format!(
            "BUNDLE_INCOMPLETE: the backup did not finish, its bundle is `{}`; make the backup \
             again",
            state.stored()
        ));
    }
    serde_json::from_slice(&bytes).map_err(|error| format!("parse bundle manifest failed: {error}"))
}

/// The stores a bundle leaves out, with their reasons.
pub fn left_out(stores: &BTreeMap<String, StoreEntry>) -> BTreeMap<String, String> {
    stores
        .iter()
        .filter(|(_, entry)| {
            matches!(
                entry.state,
                StoreState::Derived | StoreState::Missing | StoreState::Foreign
            )
        })
        .map(|(name, entry)| (name.clone(), entry.reason.clone().unwrap_or_default()))
        .collect()
}

fn validate_manifest_header(manifest: &BackupManifest) -> Result<(), String> {
    if !is_sha256_ref(&manifest.label_ref) {
        return Err("backup label reference is not an opaque digest".to_string());
    }
    if manifest.shard_count == 0 || manifest.shard_count > MAX_BACKUP_SHARDS {
        return Err("backup manifest shard count is outside the supported range".to_string());
    }
    if manifest.engine_version.is_empty()
        || manifest.engine_version.len() > 128
        || manifest.engine_version.chars().any(char::is_control)
    {
        return Err("backup manifest engine version is invalid".to_string());
    }
    Ok(())
}

fn validate_manifest_security(manifest: &BackupManifest) -> Result<(), String> {
    match (
        manifest.encryption_key_id.as_deref(),
        manifest.encryption_key_version.as_deref(),
    ) {
        (Some(id), Some(version))
            if valid_key_metadata_component(id, 128)
                && valid_key_metadata_component(version, 64) => {}
        (None, None) => {}
        _ => return Err("backup manifest encryption key reference is invalid".to_string()),
    }
    Ok(())
}

fn validate_manifest_digest_inventory(manifest: &BackupManifest) -> Result<(), String> {
    if manifest.file_digests.len() != manifest.shard_count + 1 + manifest.bundled_stores.len()
        || manifest
            .file_digests
            .values()
            .any(|digest| !is_sha256_ref(digest))
    {
        return Err("backup manifest file digest inventory is invalid".to_string());
    }
    Ok(())
}

fn validate_bundled_store_declarations(manifest: &BackupManifest) -> Result<(), String> {
    // Every declared bundled store must be a KNOWN durable store, and must not also be
    // declared excluded — otherwise the manifest describes a scope it does not have.
    for name in manifest.bundled_stores.keys() {
        if !super::durable_stores::is_bundled(name) {
            return Err("backup manifest declares a store this build does not bundle".to_string());
        }
        if manifest.excluded_stores.contains_key(name) {
            return Err("backup manifest declares a store both bundled and excluded".to_string());
        }
        if manifest.format_version != FORMAT_WITHOUT_STATES
            && manifest.stores.get(name).map(|entry| entry.state) != Some(StoreState::Contained)
        {
            return Err(format!(
                "backup manifest names no state for the store {name}"
            ));
        }
    }
    let copied = |name: &String| {
        manifest.bundled_stores.contains_key(name) || manifest.file_digests.contains_key(name)
    };
    if let Some((name, _)) = manifest
        .stores
        .iter()
        .find(|(name, entry)| entry.state == StoreState::Contained && !copied(name))
    {
        return Err(format!(
            "the bundle does not hold the store {name} it declares"
        ));
    }
    Ok(())
}

fn validate_manifest_shards(dir: &Path, manifest: &BackupManifest) -> Result<Vec<PathBuf>, String> {
    let shard_files = medulla_store::redb_layout::discover_current_shards(dir)?;
    if shard_files.len() != manifest.shard_count
        || manifest.shard_counts.len() != manifest.shard_count
    {
        return Err("backup shard-file count does not match the manifest".to_string());
    }
    // The bundle's own completeness, re-derived from the shard FILES rather than
    // trusted from the manifest: every declared owner table present, every ledger row
    // resolving its scope binding, and the same census the backup recorded. This is
    // where the row-dimension cross-check that used to live in the restore path went —
    // measured from the artifact instead of self-reported by the copy that produced it.
    if bundle_shard_census(&shard_files)? != manifest.shard_counts {
        return Err("bundle shard totals do not match the manifest".to_string());
    }
    Ok(shard_files)
}

fn validate_manifest_admin_store(dir: &Path, manifest: &BackupManifest) -> Result<(), String> {
    let admin_path = dir.join(ADMIN_MUTATIONS_FILE);
    let admin_metadata = std::fs::symlink_metadata(&admin_path)
        .map_err(|_| "backup bundle omits the admin mutation coordinator store".to_string())?;
    if admin_metadata.file_type().is_symlink() || !admin_metadata.is_file() {
        return Err("backup bundle omits the admin mutation coordinator store".to_string());
    }
    // SEC-FINDING-V1-INCARNATION-BREAKS-RESTORE-20260903, resolved: this bundle
    // may have been renamed here from a different private staging path than the
    // one it was written at, and it must be validated WITHOUT mutating it —
    // its bytes are exactly what the `portable_file_digests` check in
    // `validate_manifest_file_digests` re-hashes and compares against the
    // manifest. The bundle may also be a copy on new inodes, whose persisted root no longer
    // describes the file, so it is validated by content under the root it carries and never
    // through a write transaction, which cannot perturb the digest check that follows.
    let counts = medulla_storage::validate_bundle_file_read_only(
        &admin_path,
        crate::admin_integrity::admin_mutations_private_integrity(),
    )?;
    if counts != manifest.admin_mutations {
        return Err("admin mutation coordinator totals do not match the manifest".to_string());
    }
    Ok(())
}

fn validate_manifest_file_digests(
    dir: &Path,
    shard_files: &[PathBuf],
    manifest: &BackupManifest,
) -> Result<(), String> {
    let actual_digests = portable_file_digests(dir, shard_files, &manifest.bundled_stores)?;
    if actual_digests != manifest.file_digests {
        // Name the first file whose digest differs from, or is missing in, the
        // manifest (MEDULLA-DURABLE-KERNEL-R862.1).
        let differing = manifest
            .file_digests
            .iter()
            .find(|(name, digest)| actual_digests.get(*name) != Some(*digest))
            .map(|(name, _)| name.as_str())
            .or_else(|| {
                actual_digests
                    .keys()
                    .find(|name| !manifest.file_digests.contains_key(*name))
                    .map(String::as_str)
            })
            .unwrap_or("unknown");
        return Err(archive_digest_mismatch(differing));
    }
    Ok(())
}

/// Check each bundle shard file against its manifest digest before any shard is
/// opened, so a damaged shard is refused as `ARCHIVE_DIGEST_MISMATCH` naming the
/// file rather than as a read failure of its pages.
fn validate_shard_file_digests(dir: &Path, manifest: &BackupManifest) -> Result<(), String> {
    for path in medulla_store::redb_layout::discover_current_shards(dir)? {
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| "backup contains a non-portable file name".to_string())?;
        if manifest.file_digests.get(name) != Some(&file_sha256(&path)?) {
            return Err(archive_digest_mismatch(name));
        }
    }
    Ok(())
}

/// The refusal for a bundle file, or its staged copy, whose digest differs from
/// the manifest. It names the file.
fn archive_digest_mismatch(file_name: &str) -> String {
    format!(
        "{}: {file_name} does not match its manifest digest",
        medulla_types_contract::contract::ServerErrorCode::ArchiveDigestMismatch.as_str()
    )
}

/// Read + validate a bundle manifest from `<dir>/MANIFEST.json` (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore).
pub fn read_manifest(dir: &Path) -> Result<BackupManifest, String> {
    let mut manifest = read_manifest_file(dir)?;
    validate_manifest_header(&manifest)?;
    validate_manifest_security(&manifest)?;
    validate_manifest_digest_inventory(&manifest)?;
    validate_bundled_store_declarations(&manifest)?;
    validate_shard_file_digests(dir, &manifest)?;
    let shard_files = validate_manifest_shards(dir, &manifest)?;
    validate_manifest_admin_store(dir, &manifest)?;
    validate_manifest_file_digests(dir, &shard_files, &manifest)?;
    if manifest.format_version == FORMAT_WITHOUT_STATES {
        manifest.stores =
            states_of_older_bundle(&manifest.bundled_stores, &manifest.excluded_stores);
    }
    Ok(manifest)
}

/// Outcome of a restore (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore) — the validated manifest + the verbatim import
/// totals produced by the MEDULLA-030 migration engine.
#[derive(Debug, Clone)]
pub struct RestoreReport {
    /// The bundle's validated manifest.
    pub manifest: BackupManifest,
    /// Explicit shard count the persist-dir was rebuilt at.
    pub restored_shards: usize,
    /// Verbatim row-import totals (MEDULLA-030 `MigrationReport`).
    pub migration: shard_migrate::MigrationReport,
    /// Recovery census re-derived from the RESTORED shard files, in shard order.
    pub restored_counts: Vec<RecoveryStoreCounts>,
    /// Validated coordinator receipts and encrypted staged recovery plans.
    pub admin_mutations: RecoveryStoreCounts,
    /// Non-shard durable store files copied back into the persist dir.
    pub restored_stores: Vec<String>,
    /// What the check of the references to files found.
    pub references: ReferenceCheck,
}

impl RestoreReport {
    /// What a person has to know about the restored engine, one sentence each.
    pub fn notices(&self) -> Vec<String> {
        let mut notices = store_notices(&self.manifest.stores);
        notices.push(rights_notice(self.manifest.timestamp));
        notices.extend(self.references.notices());
        notices
    }
}

/// What a person has to check before the release: a restore brings withdrawn rights back.
fn rights_notice(timestamp: u64) -> String {
    format!(
        "Rights and approvals are those of {}: whoever lost a right since has it again. Check them \
         before you release the engine.",
        rfc3339_from_timestamp(timestamp)
    )
}

/// What a restore does with a bundle whose records name files that it does not hold
/// (MEDULLA-DURABLE-KERNEL-R862.19).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DanglingReferences {
    /// Refuse the bundle before anything is written.
    #[default]
    Refuse,
    /// Restore it, and count them in the report.
    Count,
}

/// Check the references of `bundle_dir`. A bundle of [`FORMAT_WITHOUT_STATES`] holds no files by
/// its form, so its dangling references are counted and never refused.
fn check_bundle_references(
    bundle_dir: &Path,
    manifest: &BackupManifest,
    dangling: DanglingReferences,
) -> Result<ReferenceCheck, String> {
    let cipher = crate::store_copy_upgrade::store_cipher()?;
    let foreign = manifest
        .stores
        .values()
        .any(|entry| entry.state == StoreState::Foreign);
    let check =
        crate::bundle_references::check_references(bundle_dir, foreign, cipher.as_crypto())?;
    if check.dangling > 0
        && dangling == DanglingReferences::Refuse
        && manifest.format_version != FORMAT_WITHOUT_STATES
    {
        return Err(format!(
            "{} references name files that the bundle does not hold; restore it with dangling \
             references allowed to go on without these files",
            check.dangling
        ));
    }
    Ok(check)
}

#[cfg(feature = "security")]
fn validate_restore_key(manifest: &BackupManifest) -> Result<(), String> {
    if let Some(configured) = medulla_kernel::crypto::resolve_key_config()? {
        match (
            manifest.encryption_key_id.as_deref(),
            manifest.encryption_key_version.as_deref(),
        ) {
            (Some(id), Some(version))
                if id == configured.key_ref().id.as_str()
                    && version == configured.key_ref().version.as_str() => {}
            (Some(_), Some(_)) => {
                return Err(
                    "restore key reference does not match the backup; configure the original \
                     key identity/version or complete an explicit offline re-encryption \
                     rotation before restore"
                        .to_string(),
                );
            }
            (None, None) => {
                return Err(
                    "restore bundle has no encryption key reference but the current \
                     deployment supplied an encryption key; refuse ambiguous restore"
                        .to_string(),
                );
            }
            _ => return Err("restore bundle encryption key reference is incomplete".to_string()),
        }
    }
    Ok(())
}

/// Copy each bundle graph shard into `staging`, hash the staged copy against the
/// manifest, bring it to the layout of this build, then adopt it through the one relocation entry point
/// (`inspect_staged_mutation_store` then `adopt_staged_mutation_store`). The
/// bundle directory is only read.
fn stage_bundle_shards(
    bundle_dir: &Path,
    persist_dir: &Path,
    staging: &Path,
    manifest: &BackupManifest,
) -> Result<(), String> {
    for source in medulla_store::redb_layout::discover_current_shards(bundle_dir)? {
        let name = source
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| "backup contains a non-portable file name".to_string())?
            .to_string();
        let staged = staging.join(&name);
        std::fs::copy(&source, &staged).map_err(|error| error.to_string())?;
        if manifest.file_digests.get(&name) != Some(&file_sha256(&staged)?) {
            return Err(archive_digest_mismatch(&name));
        }
        upgrade_verified_copy(
            &staged,
            medulla_store::redb_store::shard::SHARD_PHYSICAL_STORE,
            medulla_storage::OwnerLayout::GraphShard,
            None,
            persist_dir,
        )?;
        let validated = medulla_storage::inspect_staged_mutation_store(
            &staged,
            medulla_storage::PhysicalStoreIdentity::new(
                medulla_store::redb_store::shard::SHARD_PHYSICAL_STORE,
            )?,
            medulla_storage::OwnerLayout::GraphShard,
            None,
        )?;
        medulla_storage::adopt_staged_mutation_store(validated)?;
    }
    Ok(())
}

fn restore_graph_shards(
    bundle_dir: &Path,
    persist_dir: &Path,
    manifest: &BackupManifest,
    target_shards: usize,
) -> Result<(shard_migrate::MigrationReport, Vec<RecoveryStoreCounts>), String> {
    // The bundle's graph shards are staged beside the destination, adopted onto
    // their new files, and moved out by MEDULLA-030's migration. The move graft
    // retires each scope in the staged copy only, so no bundle byte changes. The
    // staging directory this call created is removed on success and on every error.
    let staging = persist_dir.join(RESTORE_STAGING_DIR);
    std::fs::create_dir(&staging).map_err(|error| error.to_string())?;
    let staged = stage_bundle_shards(bundle_dir, persist_dir, &staging, manifest)
        .and_then(|()| shard_migrate::placements_of(persist_dir))
        .and_then(|placements| {
            shard_migrate::migrate_shards(&staging, persist_dir, target_shards, placements.as_ref())
        });
    let removed = std::fs::remove_dir_all(&staging).map_err(|error| error.to_string());
    let migration = staged?;
    removed?;
    if migration.source_shards != manifest.shard_count {
        return Err("restored graph totals do not match the backup manifest".to_string());
    }
    // The restore's own output, measured: every target shard is a recoverable owner
    // file, and it carries exactly the graph scopes the bundle declared. A row total
    // cannot be compared across a re-shard (the routing moves rows between files), but
    // a SCOPE cannot be created or destroyed by re-routing one, so this is the
    // completeness claim that survives a K change — and it is read back from the
    // rebuilt files rather than reported by the migration about itself.
    let restored_counts = shard_census(&medulla_store::redb_layout::discover_current_shards(
        persist_dir,
    )?)?;
    if restored_counts.len() != target_shards
        || graph_scopes(&restored_counts) != manifest.graph_scopes()
    {
        return Err(format!(
            "the restored store has {} graph scopes in {} shard files; the backup manifest names \
             {} graph scopes, and {target_shards} shard files were asked for",
            graph_scopes(&restored_counts),
            restored_counts.len(),
            manifest.graph_scopes()
        ));
    }
    Ok((migration, restored_counts))
}

fn restore_admin_store(
    bundle_dir: &Path,
    persist_dir: &Path,
    manifest: &BackupManifest,
) -> Result<(medulla_storage::StorageKernel, RecoveryStoreCounts), String> {
    let admin_source = bundle_dir.join(ADMIN_MUTATIONS_FILE);
    let admin_target = persist_dir.join(ADMIN_MUTATIONS_FILE);
    std::fs::copy(&admin_source, &admin_target).map_err(|error| error.to_string())?;
    // SEC-FINDING-V1-INCARNATION-BREAKS-RESTORE-20260903: the `std::fs::copy` above
    // always allocates a NEW inode, so the copy's incarnation can never match the one
    // the bundle was stamped with and every ordinary open fails closed. A restore is
    // an INTENDED substitution and needs the kernel's explicit staged adoption, which
    // re-anchors the physical root and every scope binding to the new inode after
    // proving the image is byte-identical to what it validated.
    let restored_admin = adopt_bundled_store(
        &admin_target,
        ADMIN_MUTATIONS_FILE,
        crate::admin_integrity::admin_mutations_private_integrity(),
        persist_dir,
    )?
    .ok_or_else(|| "admin mutation store is not a declared bundled owner".to_string())?;
    let admin_mutations = medulla_storage::validate_recovery_store(&restored_admin)?;
    if admin_mutations != manifest.admin_mutations {
        return Err("restored admin mutation coordinator totals changed".to_string());
    }
    Ok((restored_admin, admin_mutations))
}

fn restore_bundled_stores(
    bundle_dir: &Path,
    persist_dir: &Path,
    manifest: &BackupManifest,
) -> Result<Vec<String>, String> {
    // Restore every non-shard durable store the bundle carried. Without this an engine
    // rebuilt from a bundle comes up with no RBAC/identity state at all — the failure
    // this whole scope declaration exists to make impossible.
    let mut restored_stores = Vec::new();
    for name in manifest.bundled_stores.keys() {
        let target = persist_dir.join(name);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::copy(bundle_dir.join(name), &target).map_err(|error| error.to_string())?;
        // A copied file is a NEW inode, so a kernel-owned bundled store carries an
        // incarnation that no longer describes it and its owner's ordinary `open`
        // fails closed (what BUG-PE-054's reopen assertion caught). Adoption belongs
        // here, at the restore boundary. The expected authority is DECLARED by
        // `durable_stores::bundled_store_authority` — the kernel no longer infers it.
        adopt_bundled_store(&target, name, None, persist_dir)
            .map_err(|error| format!("restore adopt {name}: {error}"))?;
        restored_stores.push(name.clone());
    }
    Ok(restored_stores)
}

/// Rebuild a persist-dir from a backup bundle (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore). Validates the manifest,
/// then verbatim-imports every bundle shard into `persist_dir` by delegating to MEDULLA-030's
/// [`shard_migrate::migrate_shards`] (the bundle IS a valid `graph*.redb` shard set).
///
/// `target_shards` is mandatory. Passing the manifest's own K performs a 1:1 import;
/// passing a different K performs RE-SHARD ON RESTORE through the same MEDULLA-026
/// `FNV-1a % K` routing rule.
///
/// `persist_dir` must not already hold target shard files (the migration refuses to
/// clobber) — restore into a FRESH dir. OFFLINE with respect to the TARGET: nothing may
/// be serving out of `persist_dir` while it is rebuilt. A refused restore leaves no store file; one
/// that was killed can be run again ([`crate::restore_run`]).
pub fn restore_bundle(
    bundle_dir: &Path,
    persist_dir: &Path,
    target_shards: usize,
    target: Option<medulla_storage_recovery::recovery::archive::ReplayTarget>,
) -> Result<RestoreReport, String> {
    let asked = Asked {
        target_shards,
        target,
        ..Asked::default()
    };
    let (report, ()) = restore_bundle_then(bundle_dir, persist_dir, asked, |_| Ok(()))?;
    Ok(report)
}

/// [`restore_bundle`] without a point in time, whose refusal names the check that failed
/// (MEDULLA-DURABLE-KERNEL-R862.11).
pub fn restore_bundle_checked(
    bundle_dir: &Path,
    persist_dir: &Path,
    target_shards: usize,
    dangling: DanglingReferences,
) -> Result<RestoreReport, Refusal> {
    let asked = Asked {
        target_shards,
        target: None,
        command: None,
        dangling,
    };
    let (report, ()) = checked_restore(bundle_dir, persist_dir, asked, |_| Ok(()))?;
    Ok(report)
}

/// What the caller of a restore asks for.
#[derive(Debug, Default)]
pub struct Asked<'a> {
    /// The number of shards to restore to.
    pub target_shards: usize,
    /// The point in time to stop at.
    pub target: Option<medulla_storage_recovery::recovery::archive::ReplayTarget>,
    /// The command that runs the restore again after it was cut off.
    pub command: Option<&'a str>,
    /// What to do about references to files that the bundle does not hold.
    pub dangling: DanglingReferences,
}

/// [`restore_bundle`], and `then` on the restored stores before the restore counts as complete
/// (MEDULLA-DURABLE-KERNEL-R862.13). `then` finds every store closed and leaves every store closed.
/// If it fails, the restore is refused and leaves no store file; if the process is killed in it, the
/// engine does not start on the directory and names `command`, which runs the restore again.
pub fn restore_bundle_then<T>(
    bundle_dir: &Path,
    persist_dir: &Path,
    asked: Asked<'_>,
    then: impl FnOnce(&RestoreReport) -> Result<T, String>,
) -> Result<(RestoreReport, T), String> {
    checked_restore(bundle_dir, persist_dir, asked, then).map_err(String::from)
}

fn checked_restore<T>(
    bundle_dir: &Path,
    persist_dir: &Path,
    asked: Asked<'_>,
    then: impl FnOnce(&RestoreReport) -> Result<T, String>,
) -> Result<(RestoreReport, T), Refusal> {
    let Asked {
        target_shards,
        target,
        command,
        dangling,
    } = asked;
    let manifest = read_manifest(bundle_dir).map_err(RefusedCheck::Manifest.refusal())?;
    // The point-in-time boundary (MEDULLA-DURABLE-KERNEL-R007.1) is checked
    // BEFORE any destination effect: a refused target is typed —
    // [`medulla_storage_recovery::recovery::archive::ArchiveRefusal`] — and because the check happens while
    // the manifest is the only thing held, no shard file has been touched in
    // `persist_dir` yet. Reuses the manifest read above via
    // [`archive_bounds_from_manifest`]; no second manifest read, no second
    // implementation of `replay_to`.
    if let Some(target) = target.as_ref() {
        medulla_storage_recovery::recovery::archive::replay_to(
            target,
            &archive_bounds_from_manifest(&manifest)
                .map_err(RefusedCheck::PointInTime.refusal())?,
        )
        .map_err(|refusal| {
            serde_json::to_string(&refusal).unwrap_or_else(|_| format!("{refusal:?}"))
        })
        .map_err(RefusedCheck::PointInTime.refusal())?;
    }
    #[cfg(feature = "security")]
    validate_restore_key(&manifest).map_err(RefusedCheck::DataKey.refusal())?;
    if !(1..=64).contains(&target_shards) {
        return Err(RefusedCheck::ShardCount.refusal()(
            "restore target shard count is outside bounds".to_string(),
        ));
    }
    let references = check_bundle_references(bundle_dir, &manifest, dangling)
        .map_err(RefusedCheck::References.refusal())?;
    let files = (0..target_shards)
        .map(medulla_store::redb_layout::shard_filename)
        .chain([ADMIN_MUTATIONS_FILE.to_string()])
        .chain(manifest.bundled_stores.keys().cloned())
        .collect();
    let in_folder = RefusedCheck::RestoreFolder.refusal();
    let mut run = RestoreRun::begin(persist_dir, files, command).map_err(&in_folder)?;
    let restored =
        restore_stores(bundle_dir, persist_dir, manifest, target_shards).and_then(|mut report| {
            report.references = references;
            run.release_directory();
            let done = then(&report).map_err(RefusedCheck::PointInTime.refusal())?;
            Ok((report, done))
        });
    match restored {
        Ok(restored) => {
            let reason = format!(
                "its store was restored from a backup of {}, and the engine the backup was made \
                 from can still run",
                rfc3339_from_timestamp(restored.0.manifest.timestamp)
            );
            let made_ms = restored.0.manifest.timestamp.saturating_mul(1_000);
            run.finish(&reason, made_ms)
                .map(|()| restored)
                .map_err(&in_folder)
        }
        Err(error) => {
            run.undo();
            Err(error)
        }
    }
}

/// Create every store file of a started run. All of them are closed when this returns.
fn restore_stores(
    bundle_dir: &Path,
    persist_dir: &Path,
    manifest: BackupManifest,
    k: usize,
) -> Result<RestoreReport, Refusal> {
    // The bundled stores come first: `catalog.redb` says where each graph has to lie.
    let of_others = RefusedCheck::OtherStores.refusal();
    let restored_stores =
        restore_bundled_stores(bundle_dir, persist_dir, &manifest).map_err(&of_others)?;
    let (migration, restored_counts) = restore_graph_shards(bundle_dir, persist_dir, &manifest, k)
        .map_err(RefusedCheck::GraphStores.refusal())?;
    let (_restored_admin, restored_admin_counts) =
        restore_admin_store(bundle_dir, persist_dir, &manifest).map_err(&of_others)?;
    Ok(RestoreReport {
        manifest,
        restored_shards: k,
        migration,
        restored_counts,
        admin_mutations: restored_admin_counts,
        restored_stores,
        references: ReferenceCheck::default(),
    })
}

/// Adopt one restored bundled store into its new inode.
///
/// Returns `None` for a bundled file that declares no kernel owner authority —
/// there is none today, and the `None` arm is what makes a future plain bundled
/// file fail loudly at its own call site rather than being adopted as something
/// it is not.
fn adopt_bundled_store(
    path: &Path,
    file_name: &str,
    private_integrity: Option<
        std::sync::Arc<dyn medulla_storage_recovery::physical::integrity::PrivatePayloadIntegrity>,
    >,
    persist_dir: &Path,
) -> Result<Option<medulla_storage::StorageKernel>, String> {
    let Some((physical_name, layout)) = super::durable_stores::bundled_store_authority(file_name)
    else {
        return Ok(None);
    };
    upgrade_verified_copy(
        path,
        physical_name,
        layout,
        private_integrity.clone(),
        persist_dir,
    )?;
    let staged = medulla_storage::inspect_staged_mutation_store(
        path,
        medulla_storage::PhysicalStoreIdentity::new(physical_name)?,
        layout,
        private_integrity,
    )?;
    medulla_storage::adopt_staged_mutation_store(staged).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unfinished(dir: &Path, state: BackupBundleState) {
        drop(OpenBundle::begin(dir).unwrap());
        std::fs::create_dir_all(dir.join("s3-index")).unwrap();
        for name in ["graph-0.redb", "s3-index/kv.redb"] {
            std::fs::write(dir.join(name), b"half").unwrap();
        }
        if state == BackupBundleState::Failed {
            fail_bundle(dir);
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.18
    #[test]
    fn an_unfinished_bundle_names_its_state_and_begins_again_from_nothing() {
        for state in [BackupBundleState::Collecting, BackupBundleState::Failed] {
            let dir = tempfile::tempdir().unwrap();
            unfinished(dir.path(), state);
            let refused = read_manifest(dir.path()).unwrap_err();
            assert!(refused.starts_with("BUNDLE_INCOMPLETE"), "{refused}");
            assert!(refused.contains(state.stored()), "{refused}");

            let again = OpenBundle::begin(dir.path()).unwrap();
            assert_eq!(again.state, BackupBundleState::Collecting);
            let left: Vec<_> = std::fs::read_dir(dir.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert_eq!(left, [MANIFEST_FILE]);
        }
    }

    /// A folder of a bundle that is a link leads out of the bundle, as a file that is one does.
    // spec: MEDULLA-DURABLE-KERNEL-R862.1
    #[cfg(unix)]
    #[test]
    fn a_linked_folder_is_not_part_of_a_bundle() {
        let (bundle, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let folder = bundle.path().join("s3-index");
        std::fs::create_dir(&folder).unwrap();
        for file in [
            bundle.path().join(ADMIN_MUTATIONS_FILE),
            folder.join("kv.redb"),
            outside.path().join("kv.redb"),
        ] {
            std::fs::write(file, b"content").unwrap();
        }
        let stores = BTreeMap::from([("s3-index/kv.redb".to_string(), 1)]);
        let digests = || portable_file_digests(bundle.path(), &[], &stores);
        assert_eq!(digests().unwrap().len(), 2);
        std::fs::remove_dir_all(&folder).unwrap();
        std::os::unix::fs::symlink(outside.path(), &folder).unwrap();
        assert!(digests().unwrap_err().contains("regular files"));
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.18
    #[test]
    fn a_sealed_bundle_is_never_written_again() {
        let dir = tempfile::tempdir().unwrap();
        for manifest in [
            serde_json::json!({"format_version": BUNDLE_FORMAT_VERSION, "state": "sealed"}),
            serde_json::json!({"format_version": FORMAT_WITHOUT_STATES}),
        ] {
            replace_manifest(dir.path(), &manifest).unwrap();
            let refused = OpenBundle::begin(dir.path()).unwrap_err();
            assert!(refused.contains("holds a backup"), "{refused}");
            fail_bundle(dir.path());
            let kept: serde_json::Value =
                serde_json::from_slice(&manifest_bytes(dir.path()).unwrap()).unwrap();
            assert_eq!(kept, manifest);
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.18
    #[test]
    fn a_manifest_without_a_known_state_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        for state in [serde_json::Value::Null, serde_json::json!("open")] {
            let manifest = serde_json::json!({
                "format_version": BUNDLE_FORMAT_VERSION, "state": state,
            });
            replace_manifest(dir.path(), &manifest).unwrap();
            assert!(read_manifest(dir.path()).is_err());
            assert!(OpenBundle::begin(dir.path()).is_err());
        }
    }
}
