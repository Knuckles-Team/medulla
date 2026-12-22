//! The check of every store before the first one is written (MEDULLA-DURABLE-KERNEL-R070.1).
//!
//! [`check_store`] says what an upgrade run would do with one store, and names every problem that
//! would make it refuse. It reads the store and, for a layout upgrade, a recovered private scratch
//! copy, on which the conversions of the upgrade run. It writes no store. A run checks all stores
//! with it first, and changes the first one only when no store has a problem; `store-upgrade
//! inspect` reports the same check.

use medulla_storage::{InspectedStoreUpgrade, OfflineStoreUpgrade, OwnerLayout, OwnerStoreFormat};

use super::auto_migrate::AutoMigrationError;
use super::discover::StoreFile;
use super::owner_record::{self, OwnerRecords};
use super::report::StoreReport;
use super::{admit, candidates, Staging, StoreStatus};

/// What an upgrade run would do with one store.
pub(super) enum Finding {
    /// The store has the current layout; its tenant graphs may still wait for their owner record.
    Current(OwnerLayout, OwnerRecords),
    /// A registered upgrade admits the store.
    Admitted(&'static OfflineStoreUpgrade, InspectedStoreUpgrade),
    /// No upgrade run may touch the store. Its line of the report, and the refusal.
    Refused(StoreReport, AutoMigrationError),
    /// The store can not be read without a recovery, or declares no format; its ordinary open
    /// decides.
    Unread(String),
}

impl Finding {
    /// The store waits for a change that a run would make.
    pub(super) fn waits(&self) -> bool {
        match self {
            Self::Admitted(..) => true,
            Self::Current(_, records) => records.recorded > 0,
            Self::Refused(..) | Self::Unread(_) => false,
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
                    report.detail = format!(
                        "{}; the owning tenant of {} graph(s) is not recorded yet",
                        report.detail, records.recorded
                    );
                }
                records.annotate(report)
            }
            Self::Admitted(upgrade, _) => {
                let format = Ok(OwnerStoreFormat::UpgradeAvailable(upgrade));
                StoreReport::classified(&store.name, &format)
            }
            Self::Refused(report, _) => report.clone(),
            Self::Unread(reason) => StoreReport::classified(&store.name, &Err(reason.clone())),
        }
    }
}

/// Check one store whose manifest says `format`.
pub(super) fn check_store(
    store: &StoreFile,
    format: Result<OwnerStoreFormat, String>,
    staging: &Staging,
) -> Finding {
    match &format {
        Ok(OwnerStoreFormat::Current(layout)) => check_current(store, *layout),
        Ok(OwnerStoreFormat::NoUpgrade(predecessor)) => Finding::Refused(
            StoreReport::classified(&store.name, &format),
            AutoMigrationError::TooOld {
                file: store.name.clone(),
                detail: format!("{}. {}", predecessor.label, predecessor.operator_step()),
            },
        ),
        Ok(OwnerStoreFormat::Unknown(layout)) => Finding::Refused(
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
        Err(unreadable) => check_unreadable(store, unreadable, staging),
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
fn check_unreadable(store: &StoreFile, unreadable: &str, staging: &Staging) -> Finding {
    let mut refusal = None;
    for upgrade in candidates(store) {
        match admit(store, upgrade, staging) {
            Ok(inspected) => return Finding::Admitted(upgrade, inspected),
            Err(problem) => refusal = Some(problem),
        }
    }
    Finding::Unread(match refusal {
        Some(problem) => format!("{unreadable}; no registered upgrade admitted it ({problem})"),
        None => unreadable.to_string(),
    })
}

fn refused(store: &StoreFile, layout: OwnerLayout, problem: String) -> Finding {
    Finding::Refused(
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
