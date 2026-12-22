//! One run of a restore into a directory, which can be cut off at any point
//! (`MEDULLA-DURABLE-KERNEL-R862.1`).
//!
//! A run writes a marker before its first store file and removes it after its last one, or after
//! the replay of the archive when the restore has one (`MEDULLA-DURABLE-KERNEL-R862.13`). The marker
//! names every file the run can create; none of them existed when it was written. A run that ends
//! with an error removes these files. A run that was killed leaves the marker: the next restore
//! into the directory removes the files the marker names and starts again, and the engine does
//! not start on the directory ([`refuse_interrupted_restore`]).

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Seek as _, Write as _};
use std::path::{Component, Path, PathBuf};

use crate::durable_stores::DURABLE_STORES;
use medulla_direct_state::durable_directory::{lock_directory_exclusive, sync_directory};
use serde::{Deserialize, Serialize};

/// The marker of an unfinished restore, inside the directory that is restored.
pub const RESTORE_MARKER: &str = ".restore-in-progress";
/// Directory that holds the staged copies of the bundle's graph shards while they are adopted and
/// moved out.
pub(crate) const RESTORE_STAGING_DIR: &str = ".restore-staging";
/// The private directory of the scratch copies of a layout upgrade.
pub(crate) const RESTORE_UPGRADE_DIR: &str = ".restore-upgrade";

const IN_USE: &str = "another restore or an engine uses the restore target";

/// What the marker holds.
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
    _marker: File,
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
        let marker = if path.exists() {
            let marker = lock_marker(&path)?;
            // The run that held the lock may have finished before it let go.
            if !path.exists() {
                return Err(IN_USE.to_string());
            }
            remove_created(dir, &read_marker(&marker)?.files)?;
            Some(marker)
        } else {
            None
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
        write_marker(&marker, &content).map_err(|error| format!("mark the restore: {error}"))?;
        sync_directory(dir).map_err(|error| error.to_string())?;
        Ok(Self {
            dir: dir.to_path_buf(),
            files: content.files,
            directory: Some(lock),
            _marker: marker,
        })
    }

    /// Every store file is in place and closed, and a replay may open the stores: they take the
    /// lock of the directory themselves.
    pub(crate) fn release_directory(&mut self) {
        self.directory = None;
    }

    /// Every file is complete: make the directory durable and take the marker away.
    pub(crate) fn finish(self) -> Result<(), String> {
        let remove = || {
            sync_directory(&self.dir)?;
            std::fs::remove_file(self.dir.join(RESTORE_MARKER))?;
            sync_directory(&self.dir)
        };
        remove().map_err(|error| format!("finish the restore: {error}"))
    }

    /// Remove every file of a refused run. The marker stays if a file can not be removed.
    pub(crate) fn undo(self) {
        let removed = remove_created(&self.dir, &self.files).and_then(|()| {
            std::fs::remove_file(self.dir.join(RESTORE_MARKER)).map_err(|error| error.to_string())
        });
        if let Err(error) = removed {
            tracing::error!("remove the files of a refused restore: {error}");
        }
    }
}

/// Refuse a data directory whose restore was cut off: some of its stores are missing.
pub fn refuse_interrupted_restore(data_dir: &Path) -> Result<(), String> {
    if !data_dir.join(RESTORE_MARKER).exists() {
        return Ok(());
    }
    let command = File::open(data_dir.join(RESTORE_MARKER))
        .map_err(|error| error.to_string())
        .and_then(|marker| read_marker(&marker))
        .ok()
        .and_then(|marker| marker.command)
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

fn write_marker(mut marker: &File, content: &Marker) -> std::io::Result<()> {
    marker.set_len(0)?;
    marker.rewind()?;
    marker.write_all(&serde_json::to_vec(content)?)?;
    marker.sync_all()
}

/// What a marker names. A marker that was cut off itself names nothing: its run had not created
/// a file yet.
fn read_marker(marker: &File) -> Result<Marker, String> {
    let text = std::io::read_to_string(marker).map_err(|error| error.to_string())?;
    let content: Marker = serde_json::from_str(&text).unwrap_or_default();
    let inside = |name: &String| {
        Path::new(name)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    };
    if !content.files.iter().all(inside) {
        return Err("the marker of the interrupted restore names a foreign path".to_string());
    }
    Ok(content)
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
    for staging in [RESTORE_STAGING_DIR, RESTORE_UPGRADE_DIR] {
        absent_is_fine(std::fs::remove_dir_all(dir.join(staging)))?;
    }
    Ok(())
}
