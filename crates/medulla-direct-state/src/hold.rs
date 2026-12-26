//! The engine record of a data directory: whether its engine serves, is held, was released or was
//! moved away (`MEDULLA-DURABLE-KERNEL-R862.20`).
//!
//! A restored store can be a copy of an engine that still runs. An engine on it answers reads and
//! writes, and until a person releases it, it does no work of its own. [`EngineHoldState`] is the
//! state, and [`EngineHoldState::work`] is the table of what an engine may do in it. The record is
//! a file in the data directory, so a restart does not lift a hold. The first start on a directory
//! writes it before any store has the present layout; a store with the present layout and no
//! record, or a record that can not be read, is held.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use medulla_method_contract::engine_hold_machine::{
    EngineHoldEvent, EngineHoldGuard, EngineHoldState, EngineWork,
};
use medulla_method_contract::readiness_report::note_engine_hold;
use medulla_method_contract::transition_refused::TransitionRefused;
use serde::{Deserialize, Serialize};

/// The file of the engine record in the data directory.
pub const ENGINE_RECORD_FILE: &str = "ENGINE_STATE.json";

/// The code of a refusal of a held engine.
pub const ENGINE_HELD: &str = "ENGINE_HELD";

/// The code of a release that has to name the time before which rows are left out.
pub const DROP_BEFORE_REQUIRED: &str = "DROP_BEFORE_REQUIRED";

/// The operation that releases a held engine, as a person or a helper names it.
pub const RELEASE_OPERATION: &str = "ReleaseHold";

/// Where the content of a data directory came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoreOrigin {
    /// Engines wrote it here.
    Here,
    /// A backup bundle, which holds no jobs.
    Bundle,
    /// Another data directory.
    Copy,
}

/// The outbox rows that an earlier release left out. They stay left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftOut {
    /// No row.
    #[default]
    Nothing,
    /// The rows made before this time, in Unix milliseconds.
    BeforeMs(u64),
    /// The record that said it is lost, so the next release has to name the time.
    Unknown,
}

impl LeftOut {
    fn is_nothing(&self) -> bool {
        *self == Self::Nothing
    }

    /// What is left out after a release that leaves out the rows before `asked`.
    fn after(self, asked: Option<u64>) -> Self {
        match (self, asked) {
            (Self::Unknown, None) => Self::Unknown,
            (Self::Nothing | Self::Unknown, None | Some(0)) => Self::Nothing,
            (Self::Nothing | Self::Unknown, Some(time)) => Self::BeforeMs(time),
            (Self::BeforeMs(before), asked) => Self::BeforeMs(before.max(asked.unwrap_or(0))),
        }
    }
}

/// The end of a hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    /// When a person released the engine, in Unix milliseconds.
    pub at_ms: u64,
    /// The person, by the id the audit names.
    pub by: String,
    /// The request that released it.
    pub request: String,
    /// Outbox rows made before this time are not delivered; absent when all are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_before_ms: Option<u64>,
}

/// What the file says about the engine of the directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineRecord {
    /// The state; [`EngineHoldState::apply`] is the only way to another one.
    state: EngineHoldState,
    /// Where the content came from.
    pub origin: StoreOrigin,
    /// Why the engine is or was held, for a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    /// Since when it has this origin, in Unix milliseconds.
    pub since_ms: u64,
    /// When the backup was made that the content came from, in Unix milliseconds. Rights and
    /// approvals are those of this time until somebody changes them here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_from_ms: Option<u64>,
    /// The graphs whose bookkeeping went on here while the engine was held, with the graph version
    /// the object root has of each. The first commit after the release begins their root anew.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    root_versions: BTreeMap<String, u64>,
    /// The outbox rows that stay left out.
    #[serde(default, skip_serializing_if = "LeftOut::is_nothing")]
    pub left_out: LeftOut,
    /// How the last hold ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released: Option<Release>,
    /// Where the engine of a retired directory went.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    moved_to: Option<PathBuf>,
}

impl EngineRecord {
    /// The record of an engine that starts on its own directory.
    fn first(since_ms: u64) -> Self {
        Self {
            state: EngineHoldState::default(),
            origin: StoreOrigin::Here,
            reason: None,
            since_ms,
            content_from_ms: None,
            root_versions: BTreeMap::new(),
            left_out: LeftOut::Nothing,
            released: None,
            moved_to: None,
        }
    }

    /// The record of a store that lost its own: held, with `reason`.
    fn lost(reason: String) -> Self {
        let mut record = Self::first(0)
            .after(EngineHoldEvent::Duplicate, |_| false)
            .expect("a duplicate is always held");
        record.origin = StoreOrigin::Copy;
        record.reason = Some(reason);
        record.left_out = LeftOut::Unknown;
        record
    }

    /// The state of the engine.
    pub fn state(&self) -> EngineHoldState {
        self.state
    }

    /// Why the engine is held.
    pub fn reason(&self) -> &str {
        self.reason.as_deref().unwrap_or("no reason is recorded")
    }

    /// The record after `event`.
    fn after(
        mut self,
        event: EngineHoldEvent,
        holds: impl Fn(EngineHoldGuard) -> bool,
    ) -> Result<Self, TransitionRefused> {
        self.state = self.state.apply(event, holds)?;
        Ok(self)
    }
}

/// What the directory says about its engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FoundRecord {
    /// There is no record.
    Absent,
    /// A record is there and can not be read.
    Unreadable(String),
    /// The record.
    Known(EngineRecord),
}

impl FoundRecord {
    /// Read the record in `data_dir`.
    pub fn read(data_dir: &Path) -> Self {
        match std::fs::read(data_dir.join(ENGINE_RECORD_FILE)) {
            Err(error) if error.kind() == ErrorKind::NotFound => Self::Absent,
            Err(error) => Self::Unreadable(error.to_string()),
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_or_else(|error| Self::Unreadable(error.to_string()), Self::Known),
        }
    }

    /// Whether it is the record a first start writes, with nothing after it.
    #[must_use]
    pub fn is_first(&self) -> bool {
        matches!(self, Self::Known(record) if *record == EngineRecord::first(record.since_ms))
    }

    /// The record an engine runs with: without one that can be read, the engine is held.
    fn or_lost(self) -> EngineRecord {
        match self {
            Self::Known(record) => record,
            Self::Absent => EngineRecord::lost(format!(
                "the data directory has no {ENGINE_RECORD_FILE}, so it can be a copy, or a store \
                 that was held"
            )),
            Self::Unreadable(error) => EngineRecord::lost(format!(
                "the file {ENGINE_RECORD_FILE} of the data directory can not be read: {error}"
            )),
        }
    }
}

/// The name the record has until it is whole.
#[must_use]
pub fn temporary_record_file() -> String {
    format!(".{ENGINE_RECORD_FILE}.tmp")
}

/// Write `record` into `data_dir` so that a crash leaves the old file or the new one.
fn write_record(data_dir: &Path, record: &EngineRecord) -> Result<(), String> {
    let write = || -> std::io::Result<()> {
        let temporary = data_dir.join(temporary_record_file());
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(&serde_json::to_vec_pretty(record)?)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, data_dir.join(ENGINE_RECORD_FILE))?;
        crate::durable_directory::sync_directory(data_dir)
    };
    write().map_err(|error| format!("write {ENGINE_RECORD_FILE} of the data directory: {error}"))
}

/// Write the first record of a directory that never had one. `lost` names why it must have had one:
/// then the engine is held.
pub fn write_first_record(
    data_dir: &Path,
    now_ms: u64,
    lost: Option<String>,
) -> Result<(), String> {
    let record = match lost {
        None => EngineRecord::first(now_ms),
        Some(reason) => EngineRecord {
            since_ms: now_ms,
            ..EngineRecord::lost(reason)
        },
    };
    write_record(data_dir, &record)
}

/// Hold the store that was made in `data_dir` from a bundle of `content_from_ms`. The bundle is the
/// whole content, so nothing of an earlier record stays.
pub fn hold_restored(
    data_dir: &Path,
    reason: &str,
    content_from_ms: u64,
    now_ms: u64,
) -> Result<(), String> {
    let held = EngineRecord {
        origin: StoreOrigin::Bundle,
        content_from_ms: Some(content_from_ms),
        reason: Some(reason.to_string()),
        ..EngineRecord::first(now_ms)
    };
    let held = held
        .after(EngineHoldEvent::Duplicate, |_| false)
        .map_err(|refused| refused.to_string())?;
    write_record(data_dir, &held)
}

/// Hold the copied store in `data_dir`. `before` is the record that was copied with it: what an
/// earlier release left out stays left out.
pub fn hold_copy(
    data_dir: &Path,
    before: EngineRecord,
    reason: &str,
    now_ms: u64,
) -> Result<(), String> {
    let origin = match before.origin {
        StoreOrigin::Bundle => StoreOrigin::Bundle,
        StoreOrigin::Here | StoreOrigin::Copy => StoreOrigin::Copy,
    };
    let held = EngineRecord {
        origin,
        reason: Some(reason.to_string()),
        since_ms: now_ms,
        released: None,
        moved_to: None,
        ..before
    };
    let held = held
        .after(EngineHoldEvent::Duplicate, |_| false)
        .map_err(|refused| refused.to_string())?;
    write_record(data_dir, &held)
}

/// The record that a copied store brings along. `had_record` says whether the store itself shows
/// that it had one; without that, an engine wrote it that kept no record.
pub fn copied_record(data_dir: &Path, had_record: bool) -> EngineRecord {
    match FoundRecord::read(data_dir) {
        FoundRecord::Absent if !had_record => EngineRecord::first(0),
        found => found.or_lost(),
    }
}

/// End the hold of a complete move whose source can not run any more. `source_held` says that the
/// source was held itself; then the copy stays held.
pub fn arrive(data_dir: &Path, source_retired: bool, source_held: bool) -> Result<(), String> {
    let FoundRecord::Known(record) = FoundRecord::read(data_dir) else {
        return Err(format!("{ENGINE_RECORD_FILE} of the copy can not be read"));
    };
    let arrived = record.after(EngineHoldEvent::Arrive, |guard| match guard {
        EngineHoldGuard::SourceRetired => source_retired && !source_held,
    });
    match arrived {
        Ok(record) => write_record(data_dir, &record),
        // The guard does not hold: the copy stays held.
        Err(_) => Ok(()),
    }
}

/// Retire the data directory `source`: no engine starts on it any more, because the engine now
/// runs on `moved_to`. `false` when it was retired for another directory before, which can run.
/// The caller holds the lock of `source` (`MEDULLA-DURABLE-KERNEL-R862.22`).
pub fn retire_store(source: &Path, moved_to: &Path, now_ms: u64) -> Result<bool, String> {
    let record = match FoundRecord::read(source) {
        FoundRecord::Absent => EngineRecord::first(now_ms),
        found => found.or_lost(),
    };
    if record.state == EngineHoldState::Retired {
        return Ok(record.moved_to.as_deref() == Some(moved_to));
    }
    let retired = EngineRecord {
        moved_to: Some(moved_to.to_path_buf()),
        ..record
    };
    let retired = retired
        .after(EngineHoldEvent::Retire, |_| false)
        .map_err(|refused| refused.to_string())?;
    write_record(source, &retired).map(|()| true)
}

/// Where the engine of `data_dir` was moved to, when the directory is retired.
pub fn retired_to(data_dir: &Path) -> Option<String> {
    let FoundRecord::Known(record) = FoundRecord::read(data_dir) else {
        return None;
    };
    (!record.state.allows(EngineWork::Serve)).then(|| {
        record.moved_to.map_or_else(
            || "another directory".to_string(),
            |path| path.display().to_string(),
        )
    })
}

/// Refuse to start an engine on a retired data directory.
pub fn refuse_retired(data_dir: &Path) -> Result<(), String> {
    let Some(moved_to) = retired_to(data_dir) else {
        return Ok(());
    };
    let here = data_dir.display();
    Err(format!(
        "STORE_RETIRED: the engine of {here} was moved to {moved_to}. To start it here again, make \
         sure that no engine runs there and run: medulla-server store-upgrade rebind {here} \
         --confirm (the engine is then held until its release)"
    ))
}

/// Why a hold did not end.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReleaseRefused {
    /// The engine is not held.
    #[error(transparent)]
    Transition(#[from] TransitionRefused),
    /// Nobody knows any more which rows an earlier release left out.
    #[error(
        "{DROP_BEFORE_REQUIRED}: the record of what an earlier release left out is lost, so the \
         release has to name drop_before_ms; 0 delivers every row that waits"
    )]
    DropBeforeRequired,
    /// The record could not be written; the engine stays held.
    #[error("{0}")]
    NotWritten(String),
}

/// The hold of one running engine. The default is an engine without a data directory, which
/// serves.
#[derive(Debug)]
pub struct EngineHold {
    data_dir: Option<PathBuf>,
    record: RwLock<EngineRecord>,
}

impl Default for EngineHold {
    fn default() -> Self {
        Self {
            data_dir: None,
            record: RwLock::new(EngineRecord::first(0)),
        }
    }
}

const POISONED: &str = "the hold of the engine is poisoned";

impl EngineHold {
    /// The hold of the engine on `data_dir`. The readiness report of the process says from here
    /// on whether the engine is held, and why.
    pub fn open(data_dir: &Path) -> Arc<Self> {
        let hold = Self {
            data_dir: Some(data_dir.to_path_buf()),
            record: RwLock::new(FoundRecord::read(data_dir).or_lost()),
        };
        note_engine_hold(hold.held().map(|record| {
            let reason = format!(
                "HELD: no schedule fires, no outbox row is delivered and no work is handed out \
                 until an administrator releases the engine with {RELEASE_OPERATION}: {}",
                record.reason()
            );
            (reason, record.since_ms)
        }));
        Arc::new(hold)
    }

    fn record(&self) -> EngineRecord {
        self.record.read().expect(POISONED).clone()
    }

    /// The record while the engine is held.
    pub fn held(&self) -> Option<EngineRecord> {
        let record = self.record();
        (record.state == EngineHoldState::Held).then_some(record)
    }

    /// Whether the engine does `work` in its present state.
    pub fn allows(&self, work: EngineWork) -> bool {
        self.record.read().expect(POISONED).state.allows(work)
    }

    /// Whether the store was made from a backup bundle, held or released.
    pub fn was_restored(&self) -> bool {
        self.record().origin == StoreOrigin::Bundle
    }

    /// Whether the engine has work of an earlier directory to go on with.
    pub fn was_duplicated(&self) -> bool {
        self.record().origin != StoreOrigin::Here
    }

    /// Refuse `work` that the state does not allow.
    pub fn refuse(&self, work: EngineWork) -> Result<(), String> {
        if self.allows(work) {
            return Ok(());
        }
        Err(format!(
            "{ENGINE_HELD}: this engine delivers and hands out nothing, and writes nothing to an \
             object store outside its data directory, until an administrator releases it with {RELEASE_OPERATION}: {}",
            self.record().reason()
        ))
    }

    /// The graph version the object root has of `graph`, when this store wrote bookkeeping of it
    /// that the root does not have.
    pub fn root_version(&self, graph: &str) -> Option<u64> {
        let record = self.record.read().expect(POISONED);
        record.root_versions.get(graph).copied()
    }

    /// Record durably that the root of `graph` stays at `version`, before the first bookkeeping
    /// that a held engine writes past it.
    pub fn keep_root_version(&self, graph: &str, version: u64) -> Result<(), String> {
        self.change_root_versions(|versions| {
            let absent = !versions.contains_key(graph);
            if absent {
                versions.insert(graph.to_string(), version);
            }
            absent
        })
    }

    /// Record durably at which version this engine takes over the root of each graph that its store
    /// is past. It replaces what [`Self::keep_root_version`] noted.
    pub fn take_roots_over(&self, at: BTreeMap<String, u64>) -> Result<(), String> {
        self.change_root_versions(|versions| {
            let before = versions.clone();
            versions.extend(at);
            *versions != before
        })
    }

    /// The root of `graph` has the content of this store again.
    pub fn forget_root_version(&self, graph: &str) -> Result<(), String> {
        self.change_root_versions(|versions| versions.remove(graph).is_some())
    }

    /// Write the record when `change` says that it changed the versions.
    fn change_root_versions(
        &self,
        change: impl FnOnce(&mut BTreeMap<String, u64>) -> bool,
    ) -> Result<(), String> {
        let mut current = self.record.write().expect(POISONED);
        let mut record = current.clone();
        if !change(&mut record.root_versions) {
            return Ok(());
        }
        if let Some(data_dir) = &self.data_dir {
            write_record(data_dir, &record)?;
        }
        *current = record;
        Ok(())
    }

    /// Outbox rows made before this time are not delivered.
    pub fn delivers_from_ms(&self) -> u64 {
        match self.record.read().expect(POISONED).left_out {
            LeftOut::Nothing => 0,
            LeftOut::BeforeMs(time) => time,
            LeftOut::Unknown => u64::MAX,
        }
    }

    /// The release that ended the hold, if `request` is the request that did it.
    pub fn was_released_by(&self, request: &str) -> bool {
        let record = self.record();
        record.released.is_some_and(|by| by.request == request)
    }

    /// The record after a release that leaves out the rows before `drop_before_ms`, or why the
    /// hold does not end.
    pub fn check_release(
        &self,
        drop_before_ms: Option<u64>,
    ) -> Result<EngineRecord, ReleaseRefused> {
        released(self.record(), drop_before_ms)
    }

    /// End the hold durably. The same request again finds it ended and changes nothing.
    pub fn release(&self, release: Release) -> Result<(), ReleaseRefused> {
        let mut current = self.record.write().expect(POISONED);
        let ended_by = current.released.as_ref().map(|by| by.request.as_str());
        if current.state != EngineHoldState::Held && ended_by == Some(release.request.as_str()) {
            return Ok(());
        }
        let mut record = released(current.clone(), release.drop_before_ms)?;
        record.released = Some(release);
        if let Some(data_dir) = &self.data_dir {
            write_record(data_dir, &record).map_err(ReleaseRefused::NotWritten)?;
        }
        *current = record;
        note_engine_hold(None);
        Ok(())
    }
}

fn released(
    record: EngineRecord,
    drop_before_ms: Option<u64>,
) -> Result<EngineRecord, ReleaseRefused> {
    let mut record = record.after(EngineHoldEvent::Release, |_| false)?;
    record.left_out = record.left_out.after(drop_before_ms);
    if record.left_out == LeftOut::Unknown {
        return Err(ReleaseRefused::DropBeforeRequired);
    }
    Ok(record)
}

#[cfg(test)]
mod tests;
