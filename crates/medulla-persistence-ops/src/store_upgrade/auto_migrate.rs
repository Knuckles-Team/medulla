//! Automatic migration of an older but supported store when the engine opens
//! its data directory (`MEDULLA-DURABLE-KERNEL-R070.1`).
//!
//! The engine runs the same registered upgrades as `store-upgrade apply`,
//! through the same per-store inspection and single-commit transition. It
//! adds these things around them:
//!
//! * a [`PersistDirLock`] parameter, so only the holder of the engine's
//!   exclusive lock can call it;
//! * a crash-safe journal, written before the first upgrade and updated after
//!   each one, so an interrupted run is detected and resumed at the next open;
//! * one log line and one metric sample per step;
//! * typed refusals for a store that is too old or too new to migrate.
//!
//! Every store is checked before the first one is upgraded ([`check_stores`]).
//! While one store has a problem and another waits for an upgrade, the start is
//! refused with all problems, and no store is changed.
//!
//! Every upgrade is one atomic commit, and an interrupted upgrade leaves the
//! file in its previous layout. A resumed run therefore classifies every store
//! again and continues; a store that an earlier run upgraded is current and is
//! not written again. A store that an earlier run checked is not checked with
//! the others again ([`Remembered`]), so every restart makes progress.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use medulla_core_lifecycle::persist_lock::PersistDirLock;
use medulla_storage::{
    classify_owner_store_format, classify_recovered_owner_store_format, graph_shard_holds_nodes,
    InspectedStoreUpgrade, OfflineStoreUpgrade, OwnerLayout, OwnerStoreFormat, UnreadStore,
};
use medulla_storage_recovery::physical::format_mark::{
    STORE_FORMAT_DAMAGED, STORE_FORMAT_TOO_NEW, STORE_FORMAT_TOO_OLD,
};
use serde::{Deserialize, Serialize};

use super::check::{
    check_free_space, check_receipts, check_store, classify_stores, Finding, Format,
};
use super::discover::{discover, StoreFile};
use super::progress::told;
use super::remembered::Remembered;
use super::{
    admit, apply_upgrade, existing_directory, ApplyOptions, Staging, StoreReport, StoreStatus,
};
use super::{DEFAULT_STAGING_DIRECTORY, STAGING_SCRATCH_DIRECTORY};

/// The switch. Unset or `true` turns automatic migration on.
pub const AUTO_MIGRATE_ENV: &str = "MEDULLA_STORE_AUTO_MIGRATE";
/// Private local staging directory of an automatic migration. It has the same
/// rules as `store-upgrade apply --staging-dir`.
pub const AUTO_MIGRATE_STAGING_ENV: &str = "MEDULLA_STORE_UPGRADE_STAGING_DIR";
/// The journal file, inside the private staging directory.
const JOURNAL_FILE: &str = "auto-migrate.journal.json";
const JOURNAL_VERSION: u32 = 1;

/// Why the engine did not migrate, or could not finish migrating, a store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoMigrationError {
    /// A declared predecessor that no registered upgrade starts from.
    TooOld { file: String, detail: String },
    /// A layout outside this build's lineage: a newer build wrote it, or it is
    /// corrupt. The engine never guesses which.
    TooNew { file: String, layout: &'static str },
    /// The store has the format of another release. The text is the refusal of its format number.
    OtherFormat { file: String, refusal: String },
    /// An admitted upgrade was refused, or the journal could not be written.
    /// The store keeps its previous layout and the journal stays in place.
    Failed { file: String, detail: String },
    /// The check before the first write found problems in this store.
    Refused { file: String, detail: String },
    /// A store file that opens as no store, before or after its recovery, or whose format number is
    /// damaged.
    Damaged { path: PathBuf, detail: String },
    /// The check before the first write found more than one problem.
    Several(Vec<AutoMigrationError>),
    /// The switch has a value that is neither on nor off.
    InvalidSwitch(String),
}

impl AutoMigrationError {
    /// The stable error code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TooOld { .. } => STORE_FORMAT_TOO_OLD,
            Self::TooNew { .. } => STORE_FORMAT_TOO_NEW,
            Self::OtherFormat { refusal, .. } if refusal.starts_with(STORE_FORMAT_TOO_NEW) => {
                STORE_FORMAT_TOO_NEW
            }
            Self::OtherFormat { .. } => STORE_FORMAT_TOO_OLD,
            Self::Failed { .. } => "STORE_AUTO_MIGRATE_FAILED",
            Self::Refused { .. } | Self::Several(_) => "STORE_UPGRADE_REFUSED",
            Self::Damaged { detail, .. } if detail.starts_with(STORE_FORMAT_DAMAGED) => {
                STORE_FORMAT_DAMAGED
            }
            Self::Damaged { .. } => "STORE_RECOVERY_FAILED",
            Self::InvalidSwitch(_) => "STORE_AUTO_MIGRATE_INVALID_SWITCH",
        }
    }
}

impl std::fmt::Display for AutoMigrationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let code = self.code();
        match self {
            Self::TooOld { file, detail } => write!(
                formatter,
                "{code}: {file} is in a format this build cannot migrate: {detail}"
            ),
            Self::TooNew { file, layout } => write!(
                formatter,
                "{code}: the {layout} store {file} has a layout that is not in this build's \
                 lineage; a newer build wrote it or it is corrupt, and it is left untouched"
            ),
            Self::OtherFormat { file, refusal } => write!(formatter, "{refusal}. Store: {file}"),
            Self::Failed { file, detail } => write!(
                formatter,
                "{code}: {file}: {detail}. The store keeps its previous layout; the next start \
                 resumes the migration, or set {AUTO_MIGRATE_ENV}=false and run the \
                 store-upgrade command"
            ),
            Self::Refused { file, detail } => {
                write!(formatter, "{code}: {file} can not be upgraded: {detail}")
            }
            Self::Several(refusals) => {
                write!(formatter, "{code}: {} problems", refusals.len())?;
                refusals
                    .iter()
                    .try_for_each(|refusal| write!(formatter, "\n  {refusal}"))
            }
            Self::Damaged { path, detail } if code == STORE_FORMAT_DAMAGED => write!(
                formatter,
                "{detail}. It is left as it is: {}",
                path.display()
            ),
            Self::Damaged { path, detail } => write!(
                formatter,
                "{code}: the store file {} can not be recovered: {detail}. It is left as it is \
                 and no new store takes its place; restore it from a backup",
                path.display()
            ),
            Self::InvalidSwitch(value) => write!(
                formatter,
                "{code}: {AUTO_MIGRATE_ENV}={value:?} is not one of true, false, 1, 0, on, off"
            ),
        }
    }
}

/// What one automatic migration did.
#[derive(Debug, Default)]
pub struct AutoMigration {
    /// The journal of an interrupted earlier run was found and resumed.
    pub resumed: bool,
    /// One line per store the run upgraded, or found current after a resume.
    pub stores: Vec<StoreReport>,
    /// Stores the run refused to migrate. The engine's ordinary open of each
    /// refuses it again with its named format error.
    pub refused: Vec<Refused>,
}

/// One store the run refused to migrate.
#[derive(Debug)]
pub struct Refused {
    pub error: AutoMigrationError,
    /// The refusal stops startup: the store is a graph shard, which the engine
    /// opens eagerly, or a damaged file, or one of another store format, or another store waits for
    /// an upgrade.
    /// Any other store keeps the local refusal of its lazy open.
    pub blocks_startup: bool,
}

impl AutoMigration {
    /// Record one refused store.
    pub(super) fn refuse(&mut self, store: &StoreFile, error: AutoMigrationError) {
        tracing::error!(code = error.code(), "store migration: {error}");
        medulla_kernel::metrics::process().store_migration_step("store", error.code());
        let blocks_startup = store.served_layout == Some(OwnerLayout::GraphShard)
            || matches!(
                error,
                AutoMigrationError::Damaged { .. } | AutoMigrationError::OtherFormat { .. }
            );
        self.refused.push(Refused {
            error,
            blocks_startup,
        });
    }

    /// Record a refusal of the whole run, for a reason that is of no single store.
    pub(super) fn refuse_run(&mut self, error: AutoMigrationError) {
        tracing::error!(code = error.code(), "store migration: {error}");
        medulla_kernel::metrics::process().store_migration_step("run", error.code());
        self.refused.push(Refused {
            error,
            blocks_startup: true,
        });
    }

    /// What the refused start left behind, for the operator.
    pub fn unchanged_note(&self) -> &'static str {
        if self.resumed {
            "This start upgraded no store. An earlier start upgraded some of them; solve the \
             problems and start again to finish. A store file that is moved aside lets the \
             others be upgraded; its data is missing until the file is restored"
        } else {
            "No store was upgraded: the release that wrote this data directory still opens it. \
             `medulla-server store-upgrade inspect <data-dir>` runs the same check. A store file \
             that is moved aside lets the others be upgraded; its data is missing until the file \
             is restored"
        }
    }

    /// The refusal of this start, as one error; none when every refused store may keep its lazy
    /// open. It names the problem of every store, also of one that would not stop the start alone.
    /// This run upgraded no store then.
    pub fn startup_refusal(&self) -> Option<AutoMigrationError> {
        if !self.refused.iter().any(|refused| refused.blocks_startup) {
            return None;
        }
        let mut problems: Vec<_> = self
            .refused
            .iter()
            .map(|refused| refused.error.clone())
            .collect();
        match problems.len() {
            1 => problems.pop(),
            _ => Some(AutoMigrationError::Several(problems)),
        }
    }
}

/// Whether the switch turns automatic migration on. Unset means on.
pub fn auto_migrate_enabled() -> Result<bool, AutoMigrationError> {
    parse_switch(std::env::var(AUTO_MIGRATE_ENV).ok().as_deref())
}

pub(super) fn parse_switch(value: Option<&str>) -> Result<bool, AutoMigrationError> {
    let Some(value) = value else {
        return Ok(true);
    };
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "1" | "true" | "on" | "yes" => Ok(true),
        "0" | "false" | "off" | "no" => Ok(false),
        _ => Err(AutoMigrationError::InvalidSwitch(value.to_string())),
    }
}

/// Migrate every older but supported store under `data_dir` before the engine
/// opens it. The caller proves it holds the engine's exclusive lock.
pub fn migrate_on_open(
    data_dir: &Path,
    lock: &PersistDirLock,
) -> Result<AutoMigration, AutoMigrationError> {
    migrate_with(data_dir, lock, staging_options(), |_| {
        ControlFlow::Continue(())
    })
}

/// A point of the run after which a stopped process leaves its files as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// A store that was not closed cleanly is recovered.
    Recovered,
    /// One store that waits for an upgrade passed its check.
    CheckedOne,
    /// Every store is checked and none has a problem; none is upgraded.
    Checked,
    /// The journal names every pending store.
    Planned,
    /// One store is upgraded; the journal does not say so yet.
    Upgraded,
    /// The journal says that the store is upgraded.
    Journaled,
    /// Every store is current; the journal still exists.
    Finished,
}

fn staging_options() -> ApplyOptions {
    ApplyOptions {
        confirm: true,
        staging_dir: std::env::var_os(AUTO_MIGRATE_STAGING_ENV)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from),
        ..ApplyOptions::default()
    }
}

/// The run, with a hook after each [`Step`]. A test stops the run there to
/// leave exactly the state a crash at that point leaves.
pub(super) fn migrate_with(
    data_dir: &Path,
    _lock: &PersistDirLock,
    options: ApplyOptions,
    mut after: impl FnMut(Step) -> ControlFlow<()>,
) -> Result<AutoMigration, AutoMigrationError> {
    let failed = |detail: String| AutoMigrationError::Failed {
        file: data_dir.display().to_string(),
        detail,
    };
    let data_dir = existing_directory(data_dir).map_err(failed)?;
    let journal_path = journal_path(&data_dir).map_err(failed)?;
    let mut migration = AutoMigration {
        resumed: journal_path.exists(),
        ..AutoMigration::default()
    };
    if migration.resumed {
        tracing::warn!(
            journal = %journal_path.display(),
            "store migration: resuming an interrupted migration"
        );
        medulla_kernel::metrics::process().store_migration_step("resume", "found");
    }
    let stores = discover(&data_dir).map_err(failed)?;
    let staging = Staging::new(&data_dir, &options);
    let mut remembered = Remembered::read(&data_dir.join(DEFAULT_STAGING_DIRECTORY));
    let checked = check_stores(
        &stores,
        &staging,
        &mut migration,
        &mut remembered,
        &mut after,
    );
    let ControlFlow::Continue(checked) = checked else {
        return Ok(migration);
    };
    let waits = checked.iter().any(|(_, finding)| finding.waits());
    if !migration.refused.is_empty() && waits {
        // Nothing is written while one store has a problem: the release that wrote the
        // directory still opens all of it (MEDULLA-DURABLE-KERNEL-R070.1).
        for refused in &mut migration.refused {
            refused.blocks_startup = true;
        }
        drop(checked);
        remembered.forget();
        staging.remove_if_empty();
        finish(&migration);
        return Ok(migration);
    }
    if after(Step::Checked).is_break() {
        return Ok(migration);
    }
    let pending: Vec<_> = checked
        .into_iter()
        .filter_map(|(store, finding)| match finding {
            Finding::Admitted(upgrade, inspected) => Some((store, upgrade, Some(inspected))),
            Finding::Remembered(upgrade) => Some((store, upgrade, None)),
            _ => None,
        })
        .collect();
    if pending.is_empty() {
        // MEDULLA-IDENTITY-R765.6: even with no layout upgrade pending, a
        // current store may predate the recorded ownership: the owner-record
        // content step runs over every current graph shard.
        content_upgrade_stores(&stores)?;
        clear_journal(&journal_path).map_err(failed)?;
        finish(&migration);
        return Ok(migration);
    }
    create_journal_directory(&data_dir).map_err(failed)?;
    let mut journal = Journal::planned(pending.iter().map(|(store, ..)| *store));
    journal.write(&journal_path).map_err(failed)?;
    medulla_kernel::metrics::process().store_migration_step("journal", "written");
    if after(Step::Planned).is_break() {
        return Ok(migration);
    }
    tracing::info!(
        stores = pending.len(),
        journal = %journal_path.display(),
        "store migration: journal written; migrating stores"
    );
    for (index, (store, upgrade, inspected)) in pending.into_iter().enumerate() {
        let inspected = match inspected {
            Some(inspected) => inspected,
            None => told("checking", store, staging.progress, || {
                admit(store, upgrade, &staging)
            })
            .map_err(|detail| AutoMigrationError::Failed {
                file: store.name.clone(),
                detail,
            })?,
        };
        let report = migrate_store(store, upgrade, inspected, &staging)?;
        remembered.passed(store);
        migration.stores.push(report);
        if after(Step::Upgraded).is_break() {
            return Ok(migration);
        }
        // The upgraded store replaces its journal row whole: a journal entry is
        // a record written once per fact, never a field mutated in place.
        let upgraded = JournalEntry {
            file: journal.stores[index].file.clone(),
            state: JournalState::Upgraded,
        };
        journal.stores[index] = upgraded;
        journal.write(&journal_path).map_err(failed)?;
        if after(Step::Journaled).is_break() {
            return Ok(migration);
        }
    }
    // MEDULLA-IDENTITY-R765.6: after the layout upgrades, every current
    // graph shard gets the owner-record content step — including the ones
    // this run just brought current.
    content_upgrade_stores(&stores)?;
    if after(Step::Finished).is_break() {
        return Ok(migration);
    }
    clear_journal(&journal_path).map_err(failed)?;
    remembered.forget();
    medulla_kernel::metrics::process().store_migration_step("journal", "cleared");
    finish(&migration);
    Ok(migration)
}

/// Check every store once, recovering first the ones that were not closed cleanly, which is what
/// their ordinary open begins with. Refusals are recorded. Nothing else is written.
pub(super) fn check_stores<'a>(
    stores: &'a [StoreFile],
    staging: &Staging,
    migration: &mut AutoMigration,
    remembered: &mut Remembered,
    after: &mut impl FnMut(Step) -> ControlFlow<()>,
) -> ControlFlow<(), Vec<(&'a StoreFile, Finding)>> {
    let mut lost = Vec::new();
    for store in stores {
        let recovered = match classify_recovered_owner_store_format(&store.path) {
            Ok(found) => found.recovered,
            Err(UnreadStore::Damaged(detail)) => {
                lost.push((&store.path, detail));
                false
            }
            Err(UnreadStore::Empty | UnreadStore::Undeclared(_)) => false,
        };
        if recovered {
            tracing::info!(store = %store.name, "store migration: recovered a store that was not closed cleanly");
            medulla_kernel::metrics::process().store_migration_step("store", "recovered");
            after(Step::Recovered)?;
        }
    }
    let mut found = classify_stores(stores, migration);
    for (store, format) in &mut found {
        // Its recovery failed.
        if let Some((_, detail)) = lost.iter().find(|(path, _)| **path == store.path) {
            *format = Format::Damaged(detail.clone());
        }
    }
    check_free_space(&found, staging, migration);
    let mut checked = Vec::with_capacity(found.len());
    for (store, format) in found {
        let finding = match format {
            Format::Declared(OwnerStoreFormat::UpgradeAvailable(upgrade))
                if remembered.holds(store) =>
            {
                Finding::Remembered(upgrade)
            }
            format => check_store(store, format, staging),
        };
        if matches!(finding, Finding::Admitted(..)) {
            remembered.passed(store);
            after(Step::CheckedOne)?;
        }
        checked.push((store, finding));
    }
    let waits = checked.iter().any(|(_, finding)| finding.waits());
    for (store, finding) in &mut checked {
        // The receipts of a store with an admitted upgrade are read already, and the ordinary open
        // of a current store reads them. Beside a waiting upgrade that would be too late.
        if waits && matches!(finding, Finding::Current(..)) && !remembered.holds(store) {
            match check_receipts(store, finding, staging) {
                Ok(_) => remembered.passed(store),
                Err(refusal) => *finding = refusal,
            }
        }
        if let Finding::Refused(refusal) = finding {
            migration.refuse(store, refusal.1.clone());
        }
    }
    ControlFlow::Continue(checked)
}

/// A file without bytes is what an interrupted creation leaves, and its ordinary
/// open completes it. In a directory whose graphs hold nodes, an empty store of
/// record is damage: a new store in its place would hide the loss.
pub(super) fn refuse_emptied(
    stores: &[StoreFile],
    empty: &[&StoreFile],
    migration: &mut AutoMigration,
) {
    let of_record = |store: &&&StoreFile| {
        matches!(
            store.served_layout,
            Some(
                OwnerLayout::GraphShard
                    | OwnerLayout::Kv
                    | OwnerLayout::Sql
                    | OwnerLayout::TenantCatalog
                    | OwnerLayout::AgentLibrary
                    | OwnerLayout::Rbac
            )
        )
    };
    let mut emptied = empty.iter().filter(of_record).peekable();
    let holds_nodes = |store: &StoreFile| {
        store.served_layout == Some(OwnerLayout::GraphShard)
            && graph_shard_holds_nodes(&store.path).unwrap_or(false)
    };
    if emptied.peek().is_none() || !stores.iter().any(holds_nodes) {
        return;
    }
    for store in emptied {
        let path = store.path.clone();
        let detail = "the file is empty and the graphs of this directory hold nodes".to_string();
        migration.refuse(store, AutoMigrationError::Damaged { path, detail });
    }
}

fn migrate_store(
    store: &StoreFile,
    upgrade: &OfflineStoreUpgrade,
    inspected: InspectedStoreUpgrade,
    staging: &Staging,
) -> Result<StoreReport, AutoMigrationError> {
    tracing::info!(store = %store.name, "store migration: upgrading store");
    let report = apply_upgrade(store, upgrade, inspected, staging);
    if report.outcome == StoreStatus::Upgraded {
        tracing::info!(store = %store.name, "store migration: {}", report.detail);
        medulla_kernel::metrics::process().store_migration_step("store", "upgraded");
        return Ok(report);
    }
    medulla_kernel::metrics::process().store_migration_step("store", "failed");
    let refusal = AutoMigrationError::Failed {
        file: store.name.clone(),
        detail: report.detail,
    };
    tracing::error!(code = refusal.code(), "store migration: {refusal}");
    Err(refusal)
}

/// MEDULLA-IDENTITY-R765.6: the owner-record content step after the layout
/// phase. Every graph shard current at this point gets its existing tenant
/// graphs' owning tenants recorded from their canonical names — the one name
/// read for ownership in the engine, and the hard cutover of the owner
/// decision 2026-12-15. Refused and uninspectable stores keep their records
/// (their ordinary open refuses them by name). A refused step refuses the
/// open: the records stay as they were, and the next open resumes and
/// completes them.
fn content_upgrade_stores(stores: &[StoreFile]) -> Result<(), AutoMigrationError> {
    for store in stores {
        if store.served_layout != Some(OwnerLayout::GraphShard) {
            continue;
        }
        if !matches!(
            classify_owner_store_format(&store.path),
            Ok(OwnerStoreFormat::Current(_))
        ) {
            continue;
        }
        match super::owner_record::record_tenant_graph_owners(&store.path) {
            Ok(done) => {
                if done.recorded > 0 {
                    tracing::info!(
                        store = %store.name,
                        recorded = done.recorded,
                        "store migration: recorded the owning tenant of existing tenant graphs"
                    );
                    medulla_kernel::metrics::process()
                        .store_migration_step("owner_record", "recorded");
                }
                if let Some(note) = done.without_owner_note() {
                    tracing::info!(store = %store.name, "store migration: {note}");
                }
            }
            Err(error) => {
                let refusal = AutoMigrationError::Failed {
                    file: store.name.clone(),
                    detail: format!("the tenant owner upgrade was refused: {error}"),
                };
                tracing::error!(code = refusal.code(), "store migration: {refusal}");
                medulla_kernel::metrics::process().store_migration_step("store", "failed");
                return Err(refusal);
            }
        }
    }
    Ok(())
}

pub fn finish(migration: &AutoMigration) {
    let outcome = match (migration.stores.is_empty(), migration.refused.is_empty()) {
        (_, false) => "refused",
        (true, true) => "nothing_to_do",
        (false, true) => "migrated",
    };
    tracing::info!(
        upgraded = migration.stores.len(),
        refused = migration.refused.len(),
        resumed = migration.resumed,
        outcome,
        "store migration: finished"
    );
    medulla_kernel::metrics::process().store_migration_step("run", outcome);
}

/// The journal lives in the same private directory as the default staging
/// root, which this module creates with mode 0700.
///
/// Naming the path creates nothing: a fresh or current data directory must
/// stay exactly as it was, because an empty directory is how a new store is
/// recognised. The private directory is created only before a journal write.
fn journal_path(data_dir: &Path) -> Result<PathBuf, String> {
    Ok(data_dir.join(DEFAULT_STAGING_DIRECTORY).join(JOURNAL_FILE))
}

/// Create the private directory the journal and the default staging root
/// live in, with mode 0700.
fn create_journal_directory(data_dir: &Path) -> Result<(), String> {
    let scratch = super::default_staging_root(data_dir)?;
    debug_assert!(scratch.ends_with(STAGING_SCRATCH_DIRECTORY));
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum JournalState {
    Pending,
    Upgraded,
}

#[derive(Debug, Serialize, Deserialize)]
struct JournalEntry {
    file: String,
    state: JournalState,
}

/// What a run planned and how far it got. It is evidence for the operator and
/// the resume signal for the next open; the stores' own manifests stay the
/// authority on their format.
#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    version: u32,
    engine_version: String,
    stores: Vec<JournalEntry>,
}

impl Journal {
    fn planned<'a>(stores: impl Iterator<Item = &'a StoreFile>) -> Self {
        Self {
            version: JOURNAL_VERSION,
            engine_version: medulla_version::VERSION.to_string(),
            stores: stores
                .map(|store| JournalEntry {
                    file: store.name.clone(),
                    state: JournalState::Pending,
                })
                .collect(),
        }
    }

    /// Replace the journal atomically: write a sibling, flush it, rename it
    /// over the journal and flush the directory.
    fn write(&self, path: &Path) -> Result<(), String> {
        use std::io::Write;

        let bytes = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        let partial = path.with_extension("json.partial");
        let mut file = std::fs::File::create(&partial)
            .map_err(|error| format!("write migration journal: {error}"))?;
        file.write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|error| format!("write migration journal: {error}"))?;
        std::fs::rename(&partial, path)
            .map_err(|error| format!("publish migration journal: {error}"))?;
        sync_parent(path)
    }
}

fn clear_journal(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => sync_parent(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("remove migration journal: {error}")),
    }
}

fn sync_parent(path: &Path) -> Result<(), String> {
    let parent = path.parent().unwrap_or(Path::new("."));
    medulla_direct_state::durable_directory::sync_directory(parent)
        .map_err(|error| format!("flush migration journal directory: {error}"))
}

#[cfg(test)]
pub(super) fn read_journal_states(data_dir: &Path) -> Option<Vec<(String, &'static str)>> {
    let path = journal_path(&existing_directory(data_dir).ok()?).ok()?;
    let journal: Journal = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    Some(
        journal
            .stores
            .into_iter()
            .map(|entry| {
                let state = match entry.state {
                    JournalState::Pending => "pending",
                    JournalState::Upgraded => "upgraded",
                };
                (entry.file, state)
            })
            .collect(),
    )
}
