//! The one report both verbs produce: a line per store for the operator and a
//! final single-line JSON summary for the job that ran the command.

use std::path::Path;

use medulla_storage::{
    layout_digest_hex, OwnerLayout, OwnerLayoutUpgradeReport, OwnerStoreFormat,
    OFFLINE_UPGRADE_APPLY_COMMAND,
};
use serde::Serialize;

/// Every store is current, or was upgraded by this run.
pub const EXIT_NOTHING_TO_DO: i32 = 0;
/// The command was refused, or an upgrade failed and the run stopped.
pub const EXIT_FAILED: i32 = 1;
/// The check found no problem, but the release that wrote the data directory
/// can not open it again.
pub const EXIT_NO_WAY_BACK: i32 = 3;
/// At least one store is in a format this build neither opens nor upgrades.
/// Such a store is never modified.
pub const EXIT_BLOCKED: i32 = 20;
/// At least one store could not be read, so whether it needs an upgrade is
/// not known. An unclean shutdown leaves stores like this; the engine's own
/// start recovers such a store and then opens it or refuses it by name.
pub const EXIT_UNDETERMINED: i32 = 30;

/// The one answer of `inspect`: may this data directory be upgraded?
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// No store has a problem, and the release that wrote the directory opens it.
    Ready,
    /// No store has a problem, but that release can not open the directory again.
    ReadyNoWayBack,
    /// A store has a problem; an upgrade changes nothing.
    Refused,
}

impl Verdict {
    pub fn of(problems: &[String], no_way_back: &[String]) -> Self {
        match (problems.is_empty(), no_way_back.is_empty()) {
            (false, _) => Self::Refused,
            (true, false) => Self::ReadyNoWayBack,
            (true, true) => Self::Ready,
        }
    }

    fn exit_code(self) -> i32 {
        match self {
            Self::Ready => EXIT_NOTHING_TO_DO,
            Self::ReadyNoWayBack => EXIT_NO_WAY_BACK,
            Self::Refused => EXIT_FAILED,
        }
    }

    fn line(self) -> &'static str {
        match self {
            Self::Ready => "result: ready",
            Self::ReadyNoWayBack => "result: ready, but no way back",
            Self::Refused => "result: refused; no store was changed",
        }
    }
}

/// What the command found, or did, for one store file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StoreStatus {
    Current,
    UpgradeAvailable,
    Upgraded,
    Rebound,
    /// `catalog-rebuild` without `--confirm`: what it would write.
    RebuildPlanned,
    Rebuilt,
    NoUpgrade,
    UnknownFormat,
    NotInspectable,
    Failed,
}

/// Displays as the name the JSON summary spells the status with.
impl std::fmt::Display for StoreStatus {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.serialize(formatter)
    }
}

/// How the engine left a store file, and so what the next start does with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Closed {
    /// The file is complete and its marker is valid.
    Cleanly,
    /// The file is complete; its marker is missing or belongs to another state of the file, as
    /// in every copy.
    WithoutMarker,
    NotCleanly,
}

impl Closed {
    fn note(self) -> &'static str {
        match self {
            Self::Cleanly => "closed cleanly, a start without an upgrade is short",
            Self::WithoutMarker => "complete, but the next start reads the whole store",
            Self::NotCleanly => "not closed cleanly, the next start reads the whole store",
        }
    }
}

/// One store file's line in the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoreReport {
    /// Path relative to the data directory.
    pub file: String,
    /// The store kind its manifest declares, when the manifest was readable.
    pub layout: Option<&'static str>,
    /// The result of this one command run for the store: a report value set when the
    /// run finishes the store, never a lifecycle state, so it is an outcome and not a
    /// machine. The JSON summary keeps the key `status`.
    #[serde(rename = "status")]
    pub outcome: StoreStatus,
    pub detail: String,
    /// How the engine that used the file left it; `inspect` fills it in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed: Option<Closed>,
}

impl StoreReport {
    pub fn new(
        file: &str,
        layout: Option<OwnerLayout>,
        status: StoreStatus,
        detail: String,
    ) -> Self {
        Self {
            file: file.to_string(),
            layout: layout.map(OwnerLayout::canonical_name),
            outcome: status,
            detail,
            closed: None,
        }
    }

    /// The line for a store that was only classified, not changed.
    pub(super) fn classified(file: &str, format: &Result<OwnerStoreFormat, String>) -> Self {
        match format {
            Ok(OwnerStoreFormat::Current(layout)) => Self::new(
                file,
                Some(*layout),
                StoreStatus::Current,
                format!("current layout {}", layout_digest_hex(*layout)),
            ),
            Ok(OwnerStoreFormat::UpgradeAvailable(upgrade)) => Self::new(
                file,
                Some(upgrade.predecessor.layout),
                StoreStatus::UpgradeAvailable,
                format!(
                    "{}; apply with `{OFFLINE_UPGRADE_APPLY_COMMAND}`",
                    upgrade.predecessor.label
                ),
            ),
            Ok(OwnerStoreFormat::NoUpgrade(predecessor)) => Self::new(
                file,
                Some(predecessor.layout),
                StoreStatus::NoUpgrade,
                format!(
                    "{}; no offline upgrade is registered. {}",
                    predecessor.label,
                    predecessor.operator_step()
                ),
            ),
            Ok(OwnerStoreFormat::Unknown(layout)) => Self::new(
                file,
                Some(*layout),
                StoreStatus::UnknownFormat,
                "layout digest is not in this build's lineage; the file may be corrupt or \
                 written by another build, and it is left untouched"
                    .to_string(),
            ),
            Err(reason) => Self::new(file, None, StoreStatus::NotInspectable, reason.clone()),
        }
    }

    /// The line for a store one registered upgrade just brought current.
    pub(super) fn upgraded(
        file: &str,
        layout: OwnerLayout,
        label: &str,
        report: &OwnerLayoutUpgradeReport,
    ) -> Self {
        Self::new(
            file,
            Some(layout),
            StoreStatus::Upgraded,
            format!(
                "upgraded from {label}: layout {} -> {}, authority epoch {} -> {}",
                hex::encode(report.previous_layout_digest),
                hex::encode(report.current_layout_digest),
                report.previous_authority_epoch,
                report.current_authority_epoch,
            ),
        )
    }
}

/// The whole result of one `inspect` or `apply` run.
#[derive(Debug, Serialize)]
pub struct Report {
    command: &'static str,
    pub verb: &'static str,
    pub data_dir: String,
    pub outcome: &'static str,
    pub exit_code: i32,
    /// No verb copies a store before upgrading it: an upgrade is one atomic
    /// commit and an interrupted one leaves the previous layout in place.
    pub pre_upgrade_copy: &'static str,
    /// Stores an `apply` run did not reach because it stopped at a failure.
    pub not_processed: usize,
    pub error: Option<String>,
    /// The answer of `inspect`; absent in the report of another verb.
    pub result: Option<Verdict>,
    /// Why the result is not `ready`: every problem, or every reason there is no way back. In the
    /// report of `apply`, every problem because of which no store was upgraded.
    pub reasons: Vec<String>,
    pub stores: Vec<StoreReport>,
}

impl Report {
    /// A run that reached the stores.
    pub(super) fn finished(
        verb: &'static str,
        data_dir: &Path,
        stores: Vec<StoreReport>,
        not_processed: usize,
    ) -> Self {
        let exit_code = exit_code(&stores);
        Self {
            command: "store-upgrade",
            verb,
            data_dir: data_dir.display().to_string(),
            outcome: outcome(exit_code, &stores),
            exit_code,
            pre_upgrade_copy: "none",
            not_processed,
            error: None,
            result: None,
            reasons: Vec::new(),
            stores,
        }
    }

    /// The report of `inspect` with its one answer and the exit status that carries it.
    pub(super) fn checked(
        data_dir: &Path,
        stores: Vec<StoreReport>,
        problems: Vec<String>,
        no_way_back: Vec<String>,
    ) -> Self {
        let verdict = Verdict::of(&problems, &no_way_back);
        let mut report = Self::finished("inspect", data_dir, stores, 0);
        report.exit_code = verdict.exit_code();
        report.result = Some(verdict);
        report.reasons = match verdict {
            Verdict::Refused => problems,
            _ => no_way_back,
        };
        report
    }

    /// An `apply` that changed no store because of `problems`. A problem of the whole run, such
    /// as too little free space, is on the line of no store, so the exit status is set here.
    pub(super) fn unchanged(
        data_dir: &Path,
        stores: Vec<StoreReport>,
        problems: Vec<String>,
    ) -> Self {
        let mut report = Self::finished("apply", data_dir, stores, 0);
        if report.exit_code == EXIT_NOTHING_TO_DO {
            report.exit_code = EXIT_FAILED;
            report.outcome = "failed";
        }
        report.error = Some(format!(
            "{} problem(s), so no store was upgraded",
            problems.len()
        ));
        report.reasons = problems;
        report
    }

    /// A run that was refused before it looked at any store.
    pub(super) fn refused(verb: &'static str, data_dir: &Path, error: String) -> Self {
        let mut report = Self::finished(verb, data_dir, Vec::new(), 0);
        report.outcome = "failed";
        report.exit_code = EXIT_FAILED;
        report.reasons = vec![error.clone()];
        report.error = Some(error);
        report.result = (verb == "inspect").then_some(Verdict::Refused);
        report
    }

    /// The report of a `verb` whose code this build does not have. It touches no store.
    pub fn not_in_build(verb: &'static str, data_dir: &Path, refusal: String) -> Self {
        Self::refused(verb, data_dir, refusal)
    }

    /// Why the run did not leave every store current, if it did not.
    pub(super) fn problem(&self) -> Option<String> {
        let failed = self
            .stores
            .iter()
            .find(|store| store.outcome == StoreStatus::Failed)
            .map(|store| format!("{}: {}", store.file, store.detail));
        self.reasons
            .first()
            .or(self.error.as_ref())
            .cloned()
            .or(failed)
    }

    /// One line per store, then the single-line JSON summary as the last line.
    pub fn render(&self) -> String {
        let mut out = format!("store-upgrade {} {}\n", self.verb, self.data_dir);
        for store in &self.stores {
            out.push_str(&format!(
                "  {} [{}] {}: {}{}\n",
                store.file,
                store.layout.unwrap_or("unidentified"),
                store.outcome,
                store.detail,
                store
                    .closed
                    .map(|closed| format!("; {}", closed.note()))
                    .unwrap_or_default()
            ));
        }
        if let Some(error) = &self.error {
            out.push_str(&format!("  refused: {error}\n"));
            let more = self.reasons.iter().filter(|reason| *reason != error);
            for reason in more.filter(|_| self.result.is_none()) {
                out.push_str(&format!("    {reason}\n"));
            }
        }
        if self.verb == "rebind" && self.outcome == "nothing_to_do" {
            out.push_str("nothing to do\n");
        }
        if let Some(result) = self.result {
            out.push_str(&format!("{}\n", result.line()));
            for reason in &self.reasons {
                out.push_str(&format!("  {reason}\n"));
            }
            out.push_str(
                "The settings were read from the environment of this command; run it with the \
                 environment of the server.\n",
            );
        }
        out.push_str(&serde_json::to_string(self).expect("a store-upgrade report is plain JSON"));
        out.push('\n');
        out
    }
}

fn exit_code(stores: &[StoreReport]) -> i32 {
    let any = |status: StoreStatus| stores.iter().any(|store| store.outcome == status);
    if any(StoreStatus::Failed) {
        EXIT_FAILED
    } else if any(StoreStatus::NoUpgrade) || any(StoreStatus::UnknownFormat) {
        EXIT_BLOCKED
    } else if any(StoreStatus::NotInspectable) {
        EXIT_UNDETERMINED
    } else {
        EXIT_NOTHING_TO_DO
    }
}

fn outcome(exit_code: i32, stores: &[StoreReport]) -> &'static str {
    let waiting = stores
        .iter()
        .any(|store| store.outcome == StoreStatus::UpgradeAvailable);
    let upgraded = stores
        .iter()
        .any(|store| store.outcome == StoreStatus::Upgraded);
    let rebound = stores
        .iter()
        .any(|store| store.outcome == StoreStatus::Rebound);
    let catalog = stores.iter().find_map(|store| match store.outcome {
        StoreStatus::RebuildPlanned => Some("rebuild_planned"),
        StoreStatus::Rebuilt => Some("rebuilt"),
        _ => None,
    });
    match exit_code {
        EXIT_FAILED => "failed",
        EXIT_BLOCKED => "blocked",
        EXIT_UNDETERMINED => "undetermined",
        _ if waiting => "upgrade_available",
        _ if upgraded => "upgraded",
        _ if rebound => "rebound",
        _ if catalog.is_some() => catalog.unwrap_or_default(),
        _ => "nothing_to_do",
    }
}
