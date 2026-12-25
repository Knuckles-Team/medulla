//! The check of every store before the first one is written (MEDULLA-DURABLE-KERNEL-R070.1).
//!
//! [`check_store`] says what an upgrade run would do with one store, and names every problem that
//! would make it refuse. It reads the store and, for a layout upgrade, a recovered private scratch
//! copy, on which the conversions of the upgrade run. It writes no store. A run checks all stores
//! with it first, and changes the first one only when no store has a problem; `store-upgrade
//! inspect` reports the same check. The free space is judged for the whole run.

use std::path::Path;

use medulla_storage::{
    classify_owner_store_format, receipts_no_earlier_release_reads, InspectedStoreUpgrade,
    OfflineStoreUpgrade, OwnerLayout, OwnerStoreFormat,
};

use medulla_storage_recovery::physical::format_mark::{admit_format, stored_format, unopened};
use medulla_storage_recovery::physical::read_only::opened;

use super::auto_migrate::{refuse_emptied, AutoMigration, AutoMigrationError};
use super::discover::StoreFile;
use super::owner_record::{self, OwnerRecords};
use super::progress::told;
use super::report::{Closed, StoreReport};
use super::{admit, candidates, Staging, StoreStatus};

/// What an upgrade run would do with one store.
pub(super) enum Finding {
    /// The store has the current layout; its tenant graphs may still wait for their owner record.
    Current(OwnerLayout, OwnerRecords),
    /// A registered upgrade admits the store.
    Admitted(&'static OfflineStoreUpgrade, InspectedStoreUpgrade),
    /// An earlier start of this version checked the store, and its file is unchanged. It is
    /// inspected again alone, right before its upgrade.
    Remembered(&'static OfflineStoreUpgrade),
    /// No upgrade run may touch the store. Its line of the report, and the refusal.
    Refused(Box<(StoreReport, AutoMigrationError)>),
    /// The store holds bytes that show no format.
    Unread(String),
    /// The file has no bytes; the ordinary open of the store creates it.
    Empty,
}

impl Finding {
    fn refusal(report: StoreReport, error: AutoMigrationError) -> Self {
        Self::Refused(Box::new((report, error)))
    }

    /// The store waits for a change that a run would make.
    pub(super) fn waits(&self) -> bool {
        match self {
            Self::Admitted(..) | Self::Remembered(_) => true,
            Self::Current(_, records) => records.recorded > 0,
            Self::Refused(..) | Self::Unread(_) | Self::Empty => false,
        }
    }

    /// Why `inspect` can not call the store ready.
    pub(super) fn problem(&self, store: &StoreFile) -> Option<AutoMigrationError> {
        match self {
            Self::Refused(refusal) => Some(refusal.1.clone()),
            Self::Unread(detail) => Some(AutoMigrationError::Refused {
                file: store.name.clone(),
                detail: detail.clone(),
            }),
            Self::Admitted(..) | Self::Remembered(_) | Self::Current(..) | Self::Empty => None,
        }
    }

    /// The report line of a store that was checked and not changed.
    pub(super) fn report(&self, store: &StoreFile) -> StoreReport {
        match self {
            Self::Current(layout, records) => {
                let format = Ok(OwnerStoreFormat::Current(*layout));
                let mut report = StoreReport::classified(&store.name, &format);
                if records.recorded > 0 {
                    report.outcome = StoreStatus::UpgradeAvailable;
                }
                records.annotate(report)
            }
            Self::Admitted(upgrade, _) | Self::Remembered(upgrade) => {
                let format = Ok(OwnerStoreFormat::UpgradeAvailable(upgrade));
                let report = StoreReport::classified(&store.name, &format);
                // The check of the upgrade read these records; a store that was not closed
                // cleanly is upgraded all the same and only keeps its names out of this line.
                match owner_record::planned_tenant_graph_owners(&store.path) {
                    Ok(records) if upgrade.predecessor.layout == OwnerLayout::GraphShard => {
                        records.annotate(report)
                    }
                    _ => report,
                }
            }
            Self::Refused(refusal) => refusal.0.clone(),
            Self::Unread(reason) => StoreReport::classified(&store.name, &Err(reason.clone())),
            Self::Empty => StoreReport::classified(&store.name, &Err("the file is empty".into())),
        }
    }
}

/// What a read-only look at every store says about its format. An emptied store of record is
/// recorded as a refusal of `migration`.
pub(super) fn classify_stores<'a>(
    stores: &'a [StoreFile],
    migration: &mut AutoMigration,
) -> Vec<(&'a StoreFile, Format)> {
    let format_of = |store: &StoreFile| {
        if std::fs::metadata(&store.path).is_ok_and(|file| file.len() == 0) {
            return Format::Empty;
        }
        match stored_format(&store.path, false) {
            Ok(number) => {
                if let Err(refusal) = number.map_or(Ok(()), admit_format) {
                    return Format::Other(refusal);
                }
            }
            Err(damage) => return Format::Damaged(damage),
        }
        match classify_owner_store_format(&store.path) {
            Ok(format) => Format::Declared(format),
            Err(reason) => match opened(|| redb::ReadOnlyDatabase::open(&store.path)) {
                Ok(Ok(_)) => Format::Undeclared(reason),
                Ok(Err(redb::DatabaseError::RepairAborted)) => Format::Unclean,
                Ok(Err(damage)) => Format::Damaged(unopened(&damage)),
                Err(damage) => Format::Damaged(damage),
            },
        }
    };
    let found: Vec<_> = stores
        .iter()
        .map(|store| (store, format_of(store)))
        .collect();
    let empty: Vec<_> = found
        .iter()
        .filter(|(_, format)| matches!(format, Format::Empty))
        .map(|(store, _)| *store)
        .collect();
    refuse_emptied(stores, &empty, migration);
    found
}

/// The format of one store file, as a read-only look finds it.
pub(super) enum Format {
    Declared(OwnerStoreFormat),
    /// Another release wrote the file in its store format; the refusal of that number. The gate of
    /// the run meets most of them; this one is a file that had to be recovered first.
    Other(String),
    /// The file was not closed cleanly; its manifest can not be read without a recovery.
    Unclean,
    /// The file opens but declares no owner manifest.
    Undeclared(String),
    /// The file opens as no store, or its format number is damaged.
    Damaged(String),
    Empty,
}

impl Format {
    /// How the engine left the file; unknown for a file that opens as no store.
    pub(super) fn closed(&self, store: &StoreFile) -> Option<Closed> {
        match self {
            Self::Declared(_) | Self::Undeclared(_)
                if medulla_storage::store_open_skips_the_scan(&store.path) =>
            {
                Some(Closed::Cleanly)
            }
            Self::Declared(_) | Self::Undeclared(_) => Some(Closed::WithoutMarker),
            Self::Unclean => Some(Closed::NotCleanly),
            Self::Other(_) | Self::Damaged(_) | Self::Empty => None,
        }
    }
}

/// Room for the growth of one store file by its upgrade: new tables and rewritten rows.
fn growth_reserve(bytes: u64) -> u64 {
    bytes / 4 + 1024 * 1024
}

/// Judge the free space for the whole run before the first copy. One scratch copy exists at a
/// time, so the staging directory needs room for the largest one; the data directory needs a
/// reserve for the growth of every store that waits for an upgrade.
pub(super) fn check_free_space(
    found: &[(&StoreFile, Format)],
    staging: &Staging,
    migration: &mut AutoMigration,
) {
    let (mut scratch, mut growth) = (0_u64, 0_u64);
    for (store, format) in found {
        if matches!(
            format,
            Format::Declared(OwnerStoreFormat::UpgradeAvailable(_)) | Format::Unclean
        ) {
            let bytes = std::fs::metadata(&store.path).map_or(0, |file| file.len());
            scratch = scratch.max(staging.budget(&store.path).unwrap_or(0));
            growth = growth.saturating_add(growth_reserve(bytes));
        }
    }
    if growth == 0 {
        return;
    }
    let data_dir = staging.data_dir.as_path();
    let elsewhere = staging
        .explicit_root
        .as_deref()
        .and_then(|root| root.ancestors().find(|path| path.exists()))
        .filter(|root| !same_file_system(root, data_dir));
    let needs = match elsewhere {
        Some(root) => vec![(root, scratch), (data_dir, growth)],
        None => vec![(data_dir, scratch.saturating_add(growth))],
    };
    for (path, needed) in needs {
        let detail = match (staging.available_bytes)(path) {
            Ok(free) if free >= needed => continue,
            Ok(free) => {
                format!("the upgrade needs {needed} bytes of free space and {free} are free")
            }
            Err(error) => format!("the free space can not be read: {error}"),
        };
        migration.refuse_run(AutoMigrationError::Refused {
            file: path.display().to_string(),
            detail,
        });
    }
}

#[cfg(unix)]
fn same_file_system(first: &Path, second: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    let device = |path: &Path| std::fs::metadata(path).map(|file| file.dev()).ok();
    device(first) == device(second)
}

#[cfg(not(unix))]
fn same_file_system(_first: &Path, _second: &Path) -> bool {
    true
}

/// Read every durable receipt of a store the upgrade does not refuse. The result names the ones
/// for which the release that wrote the store can not open it again.
pub(super) fn check_receipts(
    store: &StoreFile,
    finding: &Finding,
    staging: &Staging,
) -> Result<Vec<String>, Finding> {
    let layout = match finding {
        Finding::Current(layout, _) => *layout,
        Finding::Admitted(upgrade, _) | Finding::Remembered(upgrade) => upgrade.predecessor.layout,
        Finding::Refused(..) | Finding::Unread(_) | Finding::Empty => return Ok(Vec::new()),
    };
    let name = &store.name;
    let read = || receipts_no_earlier_release_reads(&store.path);
    match told("reading the receipts of", store, staging.progress, read) {
        Ok(too_large) if too_large.is_empty() => Ok(Vec::new()),
        Ok(too_large) => Ok(vec![format!(
            "{name} opens with this version, not with 3.3.5 or earlier: {} record(s) are over \
             the limits of those releases, the first is {}",
            too_large.len(),
            too_large[0]
        )]),
        // Its upgrade is admitted from a recovered copy; the file itself can not be read.
        Err(_) if matches!(finding, Finding::Admitted(..)) => Ok(vec![format!(
            "{name} was not closed cleanly, so its receipts are not checked against the limits \
             of 3.3.5 and earlier"
        )]),
        Err(problem) => Err(refused(store, layout, problem)),
    }
}

/// Check one store that [`classify_stores`] found.
pub(super) fn check_store(store: &StoreFile, format: Format, staging: &Staging) -> Finding {
    match format {
        Format::Declared(format) => told("checking", store, staging.progress, || {
            check_declared(store, format, staging)
        }),
        Format::Unclean => told("checking", store, staging.progress, || {
            check_unclean(store, staging)
        }),
        Format::Undeclared(reason) => Finding::Unread(reason),
        Format::Other(refusal) => Finding::refusal(
            StoreReport::classified(&store.name, &Err(refusal.clone())),
            AutoMigrationError::OtherFormat {
                file: store.name.clone(),
                refusal,
            },
        ),
        Format::Damaged(detail) => Finding::refusal(
            StoreReport::classified(&store.name, &Err(detail.clone())),
            AutoMigrationError::Damaged {
                path: store.path.clone(),
                detail,
            },
        ),
        Format::Empty => Finding::Empty,
    }
}

fn check_declared(store: &StoreFile, format: OwnerStoreFormat, staging: &Staging) -> Finding {
    let format = Ok(format);
    match &format {
        Ok(OwnerStoreFormat::Current(layout)) => check_current(store, *layout),
        Ok(OwnerStoreFormat::NoUpgrade(predecessor)) => Finding::refusal(
            StoreReport::classified(&store.name, &format),
            AutoMigrationError::TooOld {
                file: store.name.clone(),
                detail: format!("{}. {}", predecessor.label, predecessor.operator_step()),
            },
        ),
        Ok(OwnerStoreFormat::Unknown(layout)) => Finding::refusal(
            StoreReport::classified(&store.name, &format),
            AutoMigrationError::TooNew {
                file: store.name.clone(),
                layout: layout.canonical_name(),
            },
        ),
        Ok(OwnerStoreFormat::UpgradeAvailable(upgrade)) => match admit(store, upgrade, staging) {
            Ok(inspected) => Finding::Admitted(upgrade, inspected),
            Err(problem) => refused(store, upgrade.predecessor.layout, problem),
        },
        Err(reason) => Finding::Unread(reason.clone()),
    }
}

fn check_current(store: &StoreFile, layout: OwnerLayout) -> Finding {
    if store.served_layout != Some(OwnerLayout::GraphShard) {
        return Finding::Current(layout, OwnerRecords::default());
    }
    match owner_record::planned_tenant_graph_owners(&store.path) {
        Ok(records) => Finding::Current(layout, records),
        Err(problem) => refused(store, layout, problem),
    }
}

/// A store that was not closed cleanly has no manifest to read. Every registered upgrade of its
/// kind may admit it: the inspection recovers a private copy, never the file.
fn check_unclean(store: &StoreFile, staging: &Staging) -> Finding {
    let mut refusal = "no registered upgrade starts from a store of its kind".to_string();
    for upgrade in candidates(store) {
        match admit(store, upgrade, staging) {
            Ok(inspected) => return Finding::Admitted(upgrade, inspected),
            Err(problem) => refusal = problem,
        }
    }
    Finding::Unread(format!(
        "the store was not closed cleanly, so it can not be checked without a recovery; start and \
         stop the release that wrote it, then check again ({refusal})"
    ))
}

fn refused(store: &StoreFile, layout: OwnerLayout, problem: String) -> Finding {
    Finding::refusal(
        StoreReport::new(
            &store.name,
            Some(layout),
            StoreStatus::Failed,
            format!("the upgrade is refused: {problem}"),
        ),
        AutoMigrationError::Refused {
            file: store.name.clone(),
            detail: problem,
        },
    )
}
