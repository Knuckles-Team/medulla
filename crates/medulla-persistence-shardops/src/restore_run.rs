//! One run of a restore into a directory, which can be cut off at any point
//! (`MEDULLA-DURABLE-KERNEL-R862.1`).
//!
//! A run writes a marker before its first store file and removes it after its last one, or after
//! the replay of the archive when the restore has one (`MEDULLA-DURABLE-KERNEL-R862.13`). The marker
//! names every file the run can create; none of them existed when it was written. A run that ends
//! with an error removes these files. A run that was killed leaves the marker: the next restore
//! into the directory removes the files the marker names and starts again, and the engine does
//! not start on the directory ([`refuse_interrupted_restore`]).
//!
//! The first line of the marker names the files and the command. Every later line is a state of
//! [`RestoreRunState`]; the last complete line is the state of the run. The engine record of the
//! directory says from the start of the run on that the engine is held, so a directory that loses
//! its marker does not begin to serve.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Seek as _, SeekFrom, Write as _};
use std::path::{Component, Path, PathBuf};

use crate::durable_stores::DURABLE_STORES;
use medulla_core_lifecycle::content_upgrade::{fire, ContentUpgradeEvent};
use medulla_direct_state::durable_directory::{
    lock_directory_exclusive, sync_directory, REASONING_IMAGES_DIR,
};
use medulla_direct_state::hold::{hold_restored, ENGINE_RECORD_FILE};
use medulla_types_contract::restore_run_machine::{
    RestoreRunEvent, RestoreRunState, RESTORE_RUN_MACHINE,
};
use medulla_types_contract::transition_refused::MachineState as _;
use serde::{Deserialize, Serialize};

/// The marker of an unfinished restore, inside the directory that is restored.
pub const RESTORE_MARKER: &str = ".restore-in-progress";
/// Directory that holds the staged copies of the bundle's graph shards while they are adopted and
/// moved out.
pub(crate) const RESTORE_STAGING_DIR: &str = ".restore-staging";
/// The private directory of the scratch copies of a layout upgrade.
pub(crate) const RESTORE_UPGRADE_DIR: &str = ".restore-upgrade";

const IN_USE: &str = "another restore or an engine uses the restore target";

/// The reason of the hold while the run is not finished.
const UNFINISHED: &str = "a restore into its data directory did not finish, so stores can be \
                          missing; run the restore again";

/// The first line of the marker.
#[derive(Default, Serialize, Deserialize)]
struct Marker {
    /// Every file the run can create, relative to the directory.
    files: Vec<String>,
    /// The command that runs the restore again.
    command: Option<String>,
}

/// A started run. It holds the lock of the marker as long as it lives, so no second restore enters
/// the directory. The marker keeps the engine out.
pub(crate) struct RestoreRun {
    dir: PathBuf,
    files: Vec<String>,
    /// The exclusive lock of the directory, held until every store file is in place.
    directory: Option<File>,
    marker: File,
    state: RestoreRunState,
}

impl RestoreRun {
    /// Start a run that creates `files`, named relative to `dir`. The remains of a run that was
    /// killed are removed first. A file or staging directory of any other origin is refused.
    /// `command` is what an operator enters to run the restore again.
    pub(crate) fn begin(
        dir: &Path,
        mut files: Vec<String>,
        command: Option<&str>,
    ) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        let lock = lock_directory_exclusive(dir).map_err(|error| match error.kind() {
            ErrorKind::WouldBlock => IN_USE.to_string(),
            _ => format!("lock the restore target: {error}"),
        })?;
        let path = dir.join(RESTORE_MARKER);
        let (marker, state) = if path.exists() {
            let marker = lock_marker(&path)?;
            // The run that held the lock may have finished before it let go.
            if !path.exists() {
                return Err(IN_USE.to_string());
            }
            let (earlier, state) = read_marker(&marker)?;
            if state == RestoreRunState::Held {
                remove_marker(dir).map_err(|error| format!("finish the restore: {error}"))?;
                return Err("restore target already contains a restored engine".to_string());
            }
            let state = state
                .apply(RestoreRunEvent::Restart)
                .map_err(|refused| refused.to_string())?;
            remove_created(dir, &earlier.files)?;
            (Some(marker), state)
        } else {
            (None, RESTORE_RUN_MACHINE.initial)
        };
        for staging in [RESTORE_STAGING_DIR, RESTORE_UPGRADE_DIR] {
            if dir.join(staging).exists() {
                return Err(
                    "restore target already contains a restore staging directory".to_string(),
                );
            }
        }
        crate::shard_migrate::refuse_existing_destination_shards(dir)?;
        if let Some(name) = files.iter().find(|name| dir.join(name).exists()) {
            return Err(format!("restore target already contains the store {name}"));
        }
        // What was derived from the graphs that lay here before says nothing about the restored
        // ones, and a bundle does not hold it: the engine derives it again
        // (MEDULLA-INCREMENTAL-VIEWS-R018.5).
        match std::fs::remove_dir_all(dir.join(REASONING_IMAGES_DIR)) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                return Err(format!("remove the reasoning images: {error}"));
            }
            _ => {}
        }
        // An archive replay opens the stores, which creates the ones the bundle does not hold.
        for store in DURABLE_STORES {
            let name = store.file_name;
            if !files.iter().any(|file| file == name) && !dir.join(name).exists() {
                files.push(name.to_string());
            }
        }
        let marker = match marker {
            Some(marker) => marker,
            None => lock_marker(&path)?,
        };
        let content = Marker {
            files,
            command: command.map(str::to_string),
        };
        write_marker(&marker, &content, state)
            .map_err(|error| format!("mark the restore: {error}"))?;
        sync_directory(dir).map_err(|error| error.to_string())?;
        hold_restored(dir, UNFINISHED, 0, now_ms())?;
        Ok(Self {
            dir: dir.to_path_buf(),
            files: content.files,
            directory: Some(lock),
            marker,
            state,
        })
    }

    /// Move the run on, durably.
    fn advance(&mut self, event: RestoreRunEvent) -> Result<(), String> {
        let state = self
            .state
            .apply(event)
            .map_err(|refused| refused.to_string())?;
        append_state(&self.marker, state).map_err(|error| format!("mark the restore: {error}"))?;
        self.state = state;
        Ok(())
    }

    /// Every store file is in place and closed, and a replay may open the stores: they take the
    /// lock of the directory themselves.
    pub(crate) fn release_directory(&mut self) {
        self.directory = None;
    }

    /// Every file is complete: hold the restored store, make the directory durable and take the
    /// marker away. The engine does not start on the directory before the marker is gone, so there
    /// is no moment at which it starts without the hold (`MEDULLA-DURABLE-KERNEL-R862.20`).
    pub(crate) fn finish(mut self, reason: &str, content_from_ms: u64) -> Result<(), String> {
        let finished = |error: std::io::Error| format!("finish the restore: {error}");
        sync_directory(&self.dir).map_err(finished)?;
        fire(&self.dir, ContentUpgradeEvent::UpgradeShard, false).map_err(finished)?;
        self.advance(RestoreRunEvent::Install)?;
        hold_restored(&self.dir, reason, content_from_ms, now_ms())?;
        self.advance(RestoreRunEvent::Hold)?;
        remove_marker(&self.dir).map_err(finished)
    }

    /// Remove every file of a refused run. The marker stays if a file can not be removed.
    pub(crate) fn undo(mut self) {
        let removed = self
            .advance(RestoreRunEvent::Undo)
            .and_then(|()| remove_created(&self.dir, &self.files))
            .and_then(|()| remove_marker(&self.dir).map_err(|error| error.to_string()));
        if let Err(error) = removed {
            tracing::error!("remove the files of a refused restore: {error}");
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| {
            u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
        })
}

fn remove_marker(dir: &Path) -> std::io::Result<()> {
    sync_directory(dir)?;
    std::fs::remove_file(dir.join(RESTORE_MARKER))?;
    sync_directory(dir)
}

/// Refuse a data directory whose restore was cut off: some of its stores are missing. A run that
/// was cut off after its last step is complete, and only its marker is removed.
pub fn refuse_interrupted_restore(data_dir: &Path) -> Result<(), String> {
    if !data_dir.join(RESTORE_MARKER).exists() {
        return Ok(());
    }
    let marker = File::open(data_dir.join(RESTORE_MARKER))
        .map_err(|error| error.to_string())
        .and_then(|marker| read_marker(&marker));
    if matches!(marker, Ok((_, RestoreRunState::Held))) {
        return remove_marker(data_dir).map_err(|error| format!("finish the restore: {error}"));
    }
    let command = marker
        .ok()
        .and_then(|(marker, _)| marker.command)
        .map_or_else(
            || "run the same restore again".to_string(),
            |command| format!("run it again: {command}"),
        );
    Err(format!(
        "RESTORE_INCOMPLETE: a restore into {} was cut off, so stores or archived records are \
         missing; {command} (it starts from the beginning)",
        data_dir.display()
    ))
}

/// Open the marker, or create an empty one, and take its lock.
fn lock_marker(path: &Path) -> Result<File, String> {
    let marker = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|error| format!("open the restore marker: {error}"))?;
    match marker.try_lock() {
        Ok(()) => Ok(marker),
        Err(TryLockError::WouldBlock) => Err(IN_USE.to_string()),
        Err(TryLockError::Error(error)) => Err(format!("lock the restore marker: {error}")),
    }
}

/// Write the marker anew. The lock lies on this file, so it is never replaced by another.
fn write_marker(
    mut marker: &File,
    content: &Marker,
    state: RestoreRunState,
) -> std::io::Result<()> {
    marker.set_len(0)?;
    marker.rewind()?;
    let mut lines = serde_json::to_vec(content)?;
    lines.extend_from_slice(format!("\n{}\n", state.stored()).as_bytes());
    marker.write_all(&lines)?;
    marker.sync_all()
}

fn append_state(mut marker: &File, state: RestoreRunState) -> std::io::Result<()> {
    marker.seek(SeekFrom::End(0))?;
    marker.write_all(format!("{}\n", state.stored()).as_bytes())?;
    marker.sync_all()
}

/// What a marker names, and the state its last complete line says. A marker whose first line was
/// cut off names nothing: its run had not created a file yet.
fn read_marker(mut marker: &File) -> Result<(Marker, RestoreRunState), String> {
    marker.rewind().map_err(|error| error.to_string())?;
    let text = std::io::read_to_string(marker).map_err(|error| error.to_string())?;
    let mut lines = text
        .split_inclusive('\n')
        .filter_map(|line| line.strip_suffix('\n'));
    let content: Marker = lines
        .next()
        .and_then(|line| serde_json::from_str(line).ok())
        .unwrap_or_default();
    let state = lines
        .filter_map(|line| RESTORE_RUN_MACHINE.state_from_stored(line))
        .next_back()
        .unwrap_or(RESTORE_RUN_MACHINE.initial);
    let inside = |name: &String| {
        Path::new(name)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    };
    if !content.files.iter().all(inside) {
        return Err("the marker of the interrupted restore names a foreign path".to_string());
    }
    Ok((content, state))
}

/// Remove what a run may have created: its files, the clean-stop marker beside each one, and the
/// staging directories.
fn remove_created(dir: &Path, files: &[String]) -> Result<(), String> {
    let absent_is_fine = |result: std::io::Result<()>| match result {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.to_string()),
        _ => Ok(()),
    };
    for name in files {
        absent_is_fine(std::fs::remove_file(dir.join(name)))?;
        absent_is_fine(std::fs::remove_file(dir.join(format!("{name}.clean"))))?;
        if let Some(parent) = Path::new(name).parent().filter(|p| *p != Path::new("")) {
            // Only an empty directory goes; the last file of it takes it away.
            let _ = std::fs::remove_dir(dir.join(parent));
        }
    }
    absent_is_fine(std::fs::remove_file(dir.join(ENGINE_RECORD_FILE)))?;
    for staging in [RESTORE_STAGING_DIR, RESTORE_UPGRADE_DIR] {
        absent_is_fine(std::fs::remove_dir_all(dir.join(staging)))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_direct_state::hold::EngineHold;

    const STORE: &str = "graph-0.redb";

    fn begin(dir: &Path) -> RestoreRun {
        RestoreRun::begin(dir, vec![STORE.to_string()], Some("restore --again")).unwrap()
    }

    fn marker_state(dir: &Path) -> RestoreRunState {
        read_marker(&File::open(dir.join(RESTORE_MARKER)).unwrap())
            .unwrap()
            .1
    }

    // spec: MEDULLA-INCREMENTAL-VIEWS-R018.5
    #[test]
    fn a_restore_keeps_nothing_derived_from_the_graphs_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let images = dir.path().join(REASONING_IMAGES_DIR);
        std::fs::create_dir_all(images.join("v6")).unwrap();
        std::fs::write(images.join("v6/graph.msgpack"), b"an image").unwrap();
        // A refused restore changes nothing.
        std::fs::write(dir.path().join(STORE), b"a store in use").unwrap();
        assert!(RestoreRun::begin(dir.path(), vec![STORE.to_string()], None).is_err());
        assert!(images.join("v6/graph.msgpack").exists());
        std::fs::remove_file(dir.path().join(STORE)).unwrap();
        begin(dir.path()).finish("restored", 1).unwrap();
        assert!(!images.exists());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.25
    #[test]
    fn a_finished_restore_asks_for_one_pass_over_its_content() {
        use medulla_core_lifecycle::content_upgrade::{state, ContentUpgradeState};
        let dir = tempfile::tempdir().unwrap();
        let run = begin(dir.path());
        std::fs::write(dir.path().join(STORE), b"content of the bundle").unwrap();
        assert_eq!(state(dir.path()).unwrap(), ContentUpgradeState::Current);
        run.finish("restored", 1).unwrap();
        assert_eq!(state(dir.path()).unwrap(), ContentUpgradeState::Pending);
    }

    /// A run that was killed in `state`: its process is gone, its files are not.
    fn killed_in(dir: &Path, state: RestoreRunState) {
        let mut run = begin(dir);
        std::fs::write(dir.join(STORE), b"content of the bundle").unwrap();
        let events: &[RestoreRunEvent] = match state {
            RestoreRunState::Begun => &[],
            RestoreRunState::Installed => &[RestoreRunEvent::Install],
            RestoreRunState::Undoing => &[RestoreRunEvent::Undo],
            RestoreRunState::Held => &[RestoreRunEvent::Install, RestoreRunEvent::Hold],
        };
        for event in events {
            run.advance(*event).unwrap();
        }
        drop(run);
        assert_eq!(marker_state(dir), state);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.1
    #[test]
    fn a_run_killed_before_its_end_starts_again_from_nothing() {
        for state in [
            RestoreRunState::Begun,
            RestoreRunState::Installed,
            RestoreRunState::Undoing,
        ] {
            let dir = tempfile::tempdir().unwrap();
            killed_in(dir.path(), state);
            let refused = refuse_interrupted_restore(dir.path()).unwrap_err();
            assert!(refused.starts_with("RESTORE_INCOMPLETE"), "{refused}");
            assert!(refused.contains("restore --again"), "{refused}");

            let again = begin(dir.path());
            assert!(!dir.path().join(STORE).exists(), "{state:?}");
            assert_eq!(marker_state(dir.path()), RestoreRunState::Begun);
            std::fs::write(dir.path().join(STORE), b"complete").unwrap();
            again.finish("restored", 1).unwrap();
            assert_eq!(refuse_interrupted_restore(dir.path()), Ok(()));
            let held = EngineHold::open(dir.path()).held().unwrap();
            assert_eq!(held.reason(), "restored");
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.1
    #[test]
    fn a_run_killed_after_its_last_step_is_complete() {
        for by_a_restore in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            killed_in(dir.path(), RestoreRunState::Held);
            if by_a_restore {
                let files = vec![STORE.to_string()];
                assert!(RestoreRun::begin(dir.path(), files, None).is_err());
            } else {
                assert_eq!(refuse_interrupted_restore(dir.path()), Ok(()));
            }
            assert!(!dir.path().join(RESTORE_MARKER).exists());
            assert!(dir.path().join(STORE).exists(), "nothing is thrown away");
            assert!(EngineHold::open(dir.path()).held().is_some());
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.20
    #[test]
    fn a_directory_that_lost_its_marker_is_held() {
        let dir = tempfile::tempdir().unwrap();
        killed_in(dir.path(), RestoreRunState::Begun);
        std::fs::remove_file(dir.path().join(RESTORE_MARKER)).unwrap();
        assert_eq!(refuse_interrupted_restore(dir.path()), Ok(()));
        let held = EngineHold::open(dir.path()).held().unwrap();
        assert!(held.reason().contains("did not finish"), "{held:?}");
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.1
    #[test]
    fn a_marker_line_that_was_cut_off_does_not_count() {
        let dir = tempfile::tempdir().unwrap();
        killed_in(dir.path(), RestoreRunState::Installed);
        let path = dir.path().join(RESTORE_MARKER);
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("held");
        std::fs::write(&path, text).unwrap();
        assert_eq!(marker_state(dir.path()), RestoreRunState::Installed);
        std::fs::write(&path, "{\"files\":[").unwrap();
        assert_eq!(marker_state(dir.path()), RestoreRunState::Begun);
        assert!(refuse_interrupted_restore(dir.path()).is_err());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.1
    #[test]
    fn a_refused_run_leaves_nothing_and_its_state_changes_only_by_the_machine() {
        let dir = tempfile::tempdir().unwrap();
        let run = begin(dir.path());
        std::fs::write(dir.path().join(STORE), b"half").unwrap();
        run.undo();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

        let source = include_str!("restore_run.rs");
        let production = source.split("#[cfg(test)]").next().unwrap();
        let writes = production.matches("self.state = ").count();
        assert_eq!(writes, 1, "only `advance` sets the state");
    }
}
