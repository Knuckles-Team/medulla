//! Operator command over the storage kernel's registered offline store
//! upgrades, for one stopped engine's data directory.
//!
//! * [`inspect`] changes no store. It checks each store as an upgrade would and
//!   says whether the store is current, has an upgrade waiting, has a problem
//!   that refuses the upgrade, is in a format this build neither opens nor
//!   upgrades, or could not be read.
//! * [`apply`] holds the engine's own single-writer lock for the whole run, so
//!   it refuses while an engine is running, and runs each applicable upgrade
//!   through the storage kernel's inspected, single-commit transition. It checks
//!   every store first, and upgrades none while one has a problem. A second run
//!   finds nothing to do.
//! * [`migrate_on_open`] runs the same upgrades when the engine opens its data
//!   directory, under the engine's own lock, with a crash-safe journal. It is
//!   on unless `MEDULLA_STORE_AUTO_MIGRATE` turns it off.
//! * [`refuse_upgradable_stores`] is the server's startup check: with automatic
//!   migration off, the engine refuses to start and names the command.
//!
//! Which upgrades exist is decided by the storage kernel's registry
//! (`medulla_storage::OFFLINE_STORE_UPGRADES`); nothing here names a specific one.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use medulla_persistence_shardops::store_copy_upgrade::{row_cipher, scratch_budget};
use medulla_storage::{
    classify_owner_store_format, offline_upgrades_for, InspectedStoreUpgrade, OfflineStoreUpgrade,
    OfflineUpgradeInspectionOptions, OwnerLayout, OwnerStoreFormat, PhysicalStoreIdentity,
    OFFLINE_UPGRADE_APPLY_COMMAND,
};

mod auto_migrate;
mod catalog_rebuild;
mod check;
mod discover;
mod engine_record;
mod format_gate;
#[cfg(feature = "graph-copy")]
pub mod graph_copy;
/// MEDULLA-IDENTITY-R765.6: the one content upgrade step that records the
/// owning tenant of every existing tenant graph from its canonical name.
mod owner_record;
mod progress;
mod rebind;
mod remembered;
mod report;

pub use auto_migrate::{
    auto_migrate_enabled, migrate_on_open, AutoMigration, AutoMigrationError, Refused,
    AUTO_MIGRATE_ENV, AUTO_MIGRATE_STAGING_ENV,
};

pub use catalog_rebuild::{catalog_rebuild, CatalogRebuildOptions};

pub use engine_record::admit_engine;

pub use owner_record::{record_tenant_graph_owners, OwnerRecords};

pub use rebind::{rebind, RebindOptions};

use auto_migrate::check_stores;
use check::{check_free_space, check_receipts, check_store, classify_stores, Finding};
use discover::{discover, discover_complete, store_identity, StoreFile};
pub use report::{
    Closed, Report, StoreReport, StoreStatus, Verdict, EXIT_BLOCKED, EXIT_FAILED,
    EXIT_NOTHING_TO_DO, EXIT_NO_WAY_BACK, EXIT_UNDETERMINED,
};

/// One line per owner-store layout, in registry order:
/// `<snake_case layout name> <pinned layout digest>`
/// (MEDULLA-OBJECT-STORAGE-BACKEND-R002.3). Read-only; touches no file.
pub fn layouts_listing() -> Vec<String> {
    medulla_storage::ALL_LAYOUTS
        .iter()
        .map(|layout| {
            format!(
                "{} {}",
                layout.canonical_name(),
                medulla_storage::pinned_layout_digest(*layout)
            )
        })
        .collect()
}

/// Directory, under the data directory, that holds the private scratch copy an
/// inspection recovers and reads. It is empty between runs.
const DEFAULT_STAGING_DIRECTORY: &str = ".store-upgrade-staging";
/// The staging root itself, inside the private default directory.
const STAGING_SCRATCH_DIRECTORY: &str = "scratch";

/// Answers how many bytes are free at a path.
pub type FreeBytes = fn(&Path) -> Result<u64, String>;

/// What `apply` was asked to do.
#[derive(Debug, Clone, Default)]
pub struct ApplyOptions {
    /// The explicit confirmation. Without it nothing is opened.
    pub confirm: bool,
    /// Private local staging directory (mode 0700, inside a mode 0700
    /// directory); defaults to one this command creates inside the data
    /// directory.
    pub staging_dir: Option<PathBuf>,
    /// Disk budget of one store's scratch copy; defaults to the store's size
    /// plus a quarter and a fixed headroom.
    pub max_store_bytes: Option<u64>,
    /// Where progress lines go; the engine's log without one.
    pub progress: Option<fn(&str)>,
    /// The free bytes at a path; the file system answers without one.
    pub available_bytes: Option<FreeBytes>,
    /// Settings with which the server refuses to start, as `inspect` reports them.
    pub refused_settings: Vec<String>,
}

/// Check every store under `data_dir` as an upgrade run would, and list all problems. No store is
/// written. `options` names the staging directory and budget; nothing needs a confirmation.
pub fn inspect(data_dir: &Path, options: &ApplyOptions) -> Report {
    match inspect_stores(data_dir, options) {
        Ok(report) => report,
        Err(error) => Report::refused("inspect", data_dir, error),
    }
}

/// Run every applicable registered upgrade under `data_dir`, in place.
pub fn apply(data_dir: &Path, options: &ApplyOptions) -> Report {
    match apply_stores(data_dir, options) {
        Ok(report) => report,
        Err(error) => Report::refused("apply", data_dir, error),
    }
}

/// Startup check. A store that a registered offline upgrade applies to is
/// refused by its named error together with the exact command to run. A store
/// whose manifest cannot be read this way is left to its ordinary open.
pub fn refuse_upgradable_stores(data_dir: &Path) -> Result<(), String> {
    let refusals: Vec<String> = discover(data_dir)?
        .iter()
        .filter_map(upgrade_refusal)
        .collect();
    if refusals.is_empty() {
        return Ok(());
    }
    let command =
        OFFLINE_UPGRADE_APPLY_COMMAND.replace("<data-dir>", &data_dir.display().to_string());
    Err(format!("{}\nRun: {command}", refusals.join("\n")))
}

fn upgrade_refusal(store: &StoreFile) -> Option<String> {
    match classify_owner_store_format(&store.path) {
        Ok(OwnerStoreFormat::UpgradeAvailable(upgrade)) => Some(upgrade.refusal(&store.path)),
        _ => None,
    }
}

fn inspect_stores(data_dir: &Path, options: &ApplyOptions) -> Result<Report, String> {
    let data_dir = existing_directory(data_dir)?;
    if medulla_core_lifecycle::persist_lock::is_held(&data_dir)? {
        return Err(
            "an engine is running on this data directory and holds its stores; stop it first"
                .to_string(),
        );
    }
    format_gate::refuse_other_formats(&data_dir)?;
    let staging = Staging::new(&data_dir, options);
    let stores = discover_complete(&data_dir, false)?;
    let mut problems = auto_migrate::AutoMigration::default();
    let found = classify_stores(&stores, &mut problems);
    check_free_space(&found, &staging, &mut problems);
    let mut no_way_back = Vec::new();
    let mut reports = Vec::with_capacity(stores.len());
    for (store, format) in found {
        let closed = format.closed(store);
        let mut finding = check_store(store, format, &staging);
        match check_receipts(store, &finding, &staging) {
            Ok(reasons) => no_way_back.extend(reasons),
            Err(refusal) => finding = refusal,
        }
        if let Some(error) = finding.problem(store) {
            problems.refuse(store, error);
        } else if let Some(detail) = refused_root(store, &finding, closed) {
            // It would refuse the start, however sound its content is.
            problems.refuse(
                store,
                auto_migrate::AutoMigrationError::Refused {
                    file: store.name.clone(),
                    detail,
                },
            );
        }
        let mut report = finding.report(store);
        report.closed = closed;
        reports.push(report);
    }
    staging.remove_if_empty();
    let problems = problems
        .refused
        .iter()
        .map(|refused| refused.error.to_string());
    let problems = problems.chain(options.refused_settings.iter().cloned());
    Ok(Report::checked(
        &data_dir,
        reports,
        problems.collect(),
        no_way_back,
    ))
}

/// Why the open of a checked store would refuse its root. An empty file has none, and the root of
/// one that was not closed cleanly is read after its recovery.
fn refused_root(
    store: &StoreFile,
    finding: &Finding,
    closed: Option<report::Closed>,
) -> Option<String> {
    if matches!(finding, Finding::Empty) || matches!(closed, Some(report::Closed::NotCleanly)) {
        return None;
    }
    match medulla_storage::store_root_is_current(&store.path) {
        Ok(true) => None,
        Ok(false) => {
            Some("STORE_COPY_NOT_BOUND: the file is a copy; run `store-upgrade rebind`".to_string())
        }
        Err(problem) => Some(format!("the root of the store can not be read: {problem}")),
    }
}

fn apply_stores(data_dir: &Path, options: &ApplyOptions) -> Result<Report, String> {
    if !options.confirm {
        return Err(
            "apply upgrades store files in place; pass --confirm to run it (inspect first)"
                .to_string(),
        );
    }
    let data_dir = existing_directory(data_dir)?;
    // The same single-writer lock the engine holds for its whole lifetime: a
    // running engine makes this fail, and no engine can start during the run.
    let _lease = medulla_core_lifecycle::persist_lock::acquire(&data_dir.to_string_lossy())?;
    apply_locked(&data_dir, options)
}

/// [`apply`] for the holder of the lock of `data_dir`.
fn apply_locked(data_dir: &Path, options: &ApplyOptions) -> Result<Report, String> {
    format_gate::refuse_other_formats(data_dir)?;
    let staging = Staging::new(data_dir, options);
    let stores = discover_complete(data_dir, false)?;
    let mut checks = auto_migrate::AutoMigration::default();
    let checked = check_stores(
        &stores,
        &staging,
        &mut checks,
        &mut remembered::Remembered::default(),
        &mut |_| ControlFlow::Continue(()),
    );
    let ControlFlow::Continue(checked) = checked else {
        return Err("the check of the stores did not finish".to_string());
    };
    // MEDULLA-DURABLE-KERNEL-R070.1: while one store has a problem, no store is changed.
    if !checks.refused.is_empty() {
        let reports = checked
            .iter()
            .map(|(store, finding)| finding.report(store))
            .collect();
        drop(checked);
        staging.remove_if_empty();
        let problems = checks
            .refused
            .iter()
            .map(|refused| refused.error.to_string());
        return Ok(Report::unchanged(data_dir, reports, problems.collect()));
    }
    // Before a graph store gets the layout that shows there is a record.
    engine_record::ensure_record(data_dir, || Ok(engine_record::evidence_of(&checked)))?;
    let mut reports = Vec::with_capacity(stores.len());
    for (store, finding) in checked {
        let report = match finding {
            Finding::Admitted(upgrade, inspected) => {
                apply_upgrade(store, upgrade, inspected, &staging)
            }
            // Its owner records are written below, so none waits in this line.
            Finding::Current(layout, _) => {
                StoreReport::classified(&store.name, &Ok(OwnerStoreFormat::Current(layout)))
            }
            unread => unread.report(store),
        };
        // MEDULLA-IDENTITY-R765.6: the owner-record content step runs on
        // every graph shard this run left current. A store whose layout
        // upgrade failed keeps its records.
        let report = owner_record_step(store, report);
        let failed = report.outcome == StoreStatus::Failed;
        reports.push(report);
        if failed {
            break;
        }
    }
    let not_processed = stores.len() - reports.len();
    Ok(Report::finished("apply", data_dir, reports, not_processed))
}

/// The canonical data directory. Canonical because the staging root below it
/// is opened component by component without following links.
fn existing_directory(data_dir: &Path) -> Result<PathBuf, String> {
    let canonical = std::fs::canonicalize(data_dir).map_err(|error| {
        format!(
            "data directory {} is unavailable: {error}",
            data_dir.display()
        )
    })?;
    if !canonical.is_dir() {
        return Err(format!("{} is not a directory", data_dir.display()));
    }
    Ok(canonical)
}

/// Where and how large one inspection's private scratch copy may be.
struct Staging {
    data_dir: PathBuf,
    explicit_root: Option<PathBuf>,
    max_store_bytes: Option<u64>,
    progress: fn(&str),
    available_bytes: FreeBytes,
}

impl Staging {
    pub fn new(data_dir: &Path, options: &ApplyOptions) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            explicit_root: options.staging_dir.clone(),
            max_store_bytes: options.max_store_bytes,
            progress: options.progress.unwrap_or(|line| tracing::info!("{line}")),
            available_bytes: options
                .available_bytes
                .unwrap_or(|path| fs4::available_space(path).map_err(|error| error.to_string())),
        }
    }

    fn budget(&self, store: &Path) -> Result<u64, String> {
        match self.max_store_bytes {
            Some(budget) => Ok(budget),
            None => scratch_budget(store),
        }
    }

    fn options(
        &self,
        store: &Path,
        layout: OwnerLayout,
    ) -> Result<OfflineUpgradeInspectionOptions, String> {
        let root = match &self.explicit_root {
            Some(root) => root.clone(),
            None => default_staging_root(&self.data_dir)?,
        };
        let budget = self.budget(store)?;
        let options = OfflineUpgradeInspectionOptions::new(root, budget)?;
        let options = match layout {
            OwnerLayout::GraphShard => {
                options.with_content_check(owner_record::check_graph_records)
            }
            _ => options,
        };
        // The same at-rest key source the engine uses, so an encrypted shard converts offline
        // like a plain one (MEDULLA-PLACEMENT-R781.4).
        Ok(match row_cipher()? {
            Some(cipher) => options.with_row_cipher(cipher),
            None => options,
        })
    }

    /// Remove the default staging directories a check left empty.
    fn remove_if_empty(&self) {
        let private = self.data_dir.join(DEFAULT_STAGING_DIRECTORY);
        // A directory that still holds a journal stays: it is not empty.
        let _ = std::fs::remove_dir(private.join(STAGING_SCRATCH_DIRECTORY));
        let _ = std::fs::remove_dir(private);
    }
}

/// The storage kernel stages only in a private directory whose parent is
/// private too, and a data directory usually is not. The default root is
/// therefore one level inside a directory this command creates with mode
/// 0700, the first time an inspection needs it.
#[cfg(unix)]
fn default_staging_root(data_dir: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::DirBuilderExt;

    let private = data_dir.join(DEFAULT_STAGING_DIRECTORY);
    match std::fs::DirBuilder::new().mode(0o700).create(&private) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(format!("create the private staging directory: {error}")),
    }
    Ok(private.join(STAGING_SCRATCH_DIRECTORY))
}

#[cfg(not(unix))]
fn default_staging_root(_data_dir: &Path) -> Result<PathBuf, String> {
    Err(format!(
        "{}: offline store inspection is unsupported on this platform",
        medulla_types_contract::contract::ServerErrorCode::StoreUpgradeStagingUnavailable.as_str()
    ))
}

/// Run the one admitted upgrade of `store`. A refused commit leaves the file in its layout.
fn apply_upgrade(
    store: &StoreFile,
    upgrade: &OfflineStoreUpgrade,
    inspected: InspectedStoreUpgrade,
    staging: &Staging,
) -> StoreReport {
    let layout = upgrade.predecessor.layout;
    // Before the commit: a process that ends in between leaves a pass too many, never one too few.
    let pending = match store.path.parent() {
        Some(data_dir) if layout == OwnerLayout::GraphShard => {
            use medulla_core_lifecycle::content_upgrade::{fire, ContentUpgradeEvent};
            fire(data_dir, ContentUpgradeEvent::UpgradeShard, false)
                .map(drop)
                .map_err(|error| error.to_string())
        }
        _ => Ok(()),
    };
    let applied = pending
        .and_then(|()| progress::told("upgrading", store, staging.progress, || inspected.apply()));
    match applied {
        Ok(report) => {
            StoreReport::upgraded(&store.name, layout, upgrade.predecessor.label, &report)
        }
        Err(error) => StoreReport::new(
            &store.name,
            Some(layout),
            StoreStatus::Failed,
            format!("the upgrade was refused and the file keeps its previous layout: {error}"),
        ),
    }
}

/// MEDULLA-IDENTITY-R765.6: the owner-record content step for one store. It
/// runs only on a graph shard the run left current — upgraded by this run or
/// already current — so a refused layout upgrade, an unregistered predecessor
/// and an uninspectable file all keep their records untouched. A refused
/// step fails the store's report, and the run stops at the first failure
/// exactly like a refused layout upgrade: the file keeps its records, and a
/// second run completes them.
fn owner_record_step(store: &StoreFile, mut report: StoreReport) -> StoreReport {
    if store.served_layout != Some(OwnerLayout::GraphShard)
        || !matches!(report.outcome, StoreStatus::Upgraded | StoreStatus::Current)
    {
        return report;
    }
    match owner_record::record_tenant_graph_owners(&store.path) {
        Ok(done) => {
            if done.recorded > 0 {
                report.detail = format!(
                    "{}; the tenant owner upgrade recorded {} graph(s)",
                    report.detail, done.recorded
                );
            }
            done.annotate(report)
        }
        Err(error) => {
            report.outcome = StoreStatus::Failed;
            report.detail = format!(
                "the owner upgrade was refused and the file keeps its previous records: {error}"
            );
            report
        }
    }
}

/// The upgrades worth inspecting for a store whose manifest can not be read read-only: every
/// registered upgrade of the kind the server opens it as.
fn candidates(store: &StoreFile) -> impl Iterator<Item = &'static OfflineStoreUpgrade> {
    store
        .served_layout
        .into_iter()
        .flat_map(offline_upgrades_for)
}

/// Inspect `store` as a file of `upgrade`'s predecessor generation, expecting
/// the physical identity the server opens that store kind under.
fn admit(
    store: &StoreFile,
    upgrade: &OfflineStoreUpgrade,
    staging: &Staging,
) -> Result<InspectedStoreUpgrade, String> {
    let layout = upgrade.predecessor.layout;
    if store.served_layout.is_some_and(|served| served != layout) {
        return Err(format!(
            "the file holds a {} store, which is not what the server opens it as",
            layout.canonical_name()
        ));
    }
    let identity = store_identity(store, layout)
        .ok_or_else(|| format!("this build serves no {} store", layout.canonical_name()))?;
    upgrade.inspect(
        &store.path,
        PhysicalStoreIdentity::new(&identity)?,
        None,
        staging.options(&store.path, layout)?,
    )
}

#[cfg(test)]
mod auto_migrate_tests;
#[cfg(test)]
mod catalog_rebuild_tests;
#[cfg(test)]
mod check_tests;
#[cfg(test)]
pub mod tests;
