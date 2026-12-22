//! One run of a restore into a directory, which can be cut off at any point
//! (`MEDULLA-DURABLE-KERNEL-R862.1`).
//!
//! A run writes a marker before its first store file and removes it after its last one. The marker
//! names every file the run creates; none of them existed when it was written. A run that ends
//! with an error removes these files. A run that was killed leaves the marker: the next restore
//! into the directory removes the files the marker names and starts again, and the engine does
//! not start on the directory ([`refuse_interrupted_restore`]).

use std::fs::File;
use std::io::{ErrorKind, Write as _};
use std::path::{Component, Path, PathBuf};

use medulla_direct_state::durable_directory::{lock_directory_exclusive, sync_directory};

/// The marker of an unfinished restore, inside the directory that is restored.
pub const RESTORE_MARKER: &str = ".restore-in-progress";
/// Directory that holds the staged copies of the bundle's graph shards while they are adopted and
/// moved out.
pub(crate) const RESTORE_STAGING_DIR: &str = ".restore-staging";
/// The private directory of the scratch copies of a layout upgrade.
pub(crate) const RESTORE_UPGRADE_DIR: &str = ".restore-upgrade";

/// A started run. It holds the exclusive lock of the directory, so no second restore and no
/// engine opens the directory while it lives.
pub(crate) struct RestoreRun {
    dir: PathBuf,
    files: Vec<String>,
    _lock: File,
}

impl RestoreRun {
    /// Start a run that creates `files`, named relative to `dir`. The remains of a run that was
    /// killed are removed first. A file or staging directory of any other origin is refused.
    pub(crate) fn begin(dir: &Path, files: Vec<String>) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        let lock = lock_directory_exclusive(dir).map_err(|error| match error.kind() {
            ErrorKind::WouldBlock => {
                "another restore or an engine uses the restore target".to_string()
            }
            _ => format!("lock the restore target: {error}"),
        })?;
        let marker = dir.join(RESTORE_MARKER);
        if marker.exists() {
            remove_created(dir, &marked_files(&marker)?)?;
        }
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
        write_marker(&marker, &files).map_err(|error| format!("mark the restore: {error}"))?;
        sync_directory(dir).map_err(|error| error.to_string())?;
        Ok(Self {
            dir: dir.to_path_buf(),
            files,
            _lock: lock,
        })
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
    Err(format!(
        "RESTORE_INCOMPLETE: a restore into {} was cut off, so stores are missing; run the same \
         restore again, it starts from the beginning",
        data_dir.display()
    ))
}

fn write_marker(marker: &Path, files: &[String]) -> std::io::Result<()> {
    let mut file = File::create(marker)?;
    file.write_all(&serde_json::to_vec(files)?)?;
    file.sync_all()
}

/// The files a marker names. A marker that was cut off itself names none: its run had not created
/// a file yet.
fn marked_files(marker: &Path) -> Result<Vec<String>, String> {
    let bytes = std::fs::read(marker).map_err(|error| error.to_string())?;
    let files: Vec<String> = serde_json::from_slice(&bytes).unwrap_or_default();
    let inside = |name: &String| {
        Path::new(name)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    };
    if !files.iter().all(inside) {
        return Err("the marker of the interrupted restore names a foreign path".to_string());
    }
    Ok(files)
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
