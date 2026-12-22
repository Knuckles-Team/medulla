//! What earlier starts of this version already checked (MEDULLA-DURABLE-KERNEL-R070.1).
//!
//! A start that is killed during a long check must not begin again from nothing, or a start limit
//! that is too short never lets the upgrade finish. Each store that passed is written down with
//! the state of its file. A later start of the same version trusts the entry only while the file
//! is still in that state, and inspects a store that waits once more, alone, right before its
//! upgrade.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::discover::StoreFile;

const FILE: &str = "auto-migrate.checked.json";

/// The state of one store file: any write changes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FileState {
    bytes: u64,
    modified_ns: u128,
    inode: u64,
}

impl FileState {
    fn of(path: &Path) -> Option<Self> {
        let file = std::fs::metadata(path).ok()?;
        let modified = file.modified().ok()?;
        #[cfg(unix)]
        let inode = std::os::unix::fs::MetadataExt::ino(&file);
        #[cfg(not(unix))]
        let inode = 0;
        Some(Self {
            bytes: file.len(),
            modified_ns: modified
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_nanos(),
            inode,
        })
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Entries {
    engine_version: String,
    stores: BTreeMap<String, FileState>,
}

/// The stores that passed the check. A lost or unreadable file only makes the check longer.
#[derive(Debug, Default)]
pub(super) struct Remembered {
    path: Option<PathBuf>,
    entries: Entries,
}

impl Remembered {
    /// The memory of the data directory whose private staging directory is `private`.
    pub(super) fn read(private: &Path) -> Self {
        let path = private.join(FILE);
        let entries = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Entries>(&bytes).ok())
            .filter(|entries| entries.engine_version == medulla_version::VERSION)
            .unwrap_or_else(|| Entries {
                engine_version: medulla_version::VERSION.to_string(),
                stores: BTreeMap::new(),
            });
        Self {
            path: Some(path),
            entries,
        }
    }

    pub(super) fn holds(&self, store: &StoreFile) -> bool {
        self.entries
            .stores
            .get(&store.name)
            .is_some_and(|state| FileState::of(&store.path).as_ref() == Some(state))
    }

    /// Write down that `store` passed in the state its file has now.
    pub(super) fn passed(&mut self, store: &StoreFile) {
        let (Some(path), Some(state)) = (&self.path, FileState::of(&store.path)) else {
            return;
        };
        self.entries.stores.insert(store.name.clone(), state);
        let partial = path.with_extension("json.partial");
        let written = serde_json::to_vec_pretty(&self.entries)
            .map_err(|error| error.to_string())
            .and_then(|bytes| {
                std::fs::write(&partial, bytes)
                    .and_then(|()| std::fs::rename(&partial, path))
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = written {
            tracing::warn!("store migration: the finished check is not remembered: {error}");
        }
    }

    /// Forget everything: the run finished, or it was refused and the operator changes files.
    pub(super) fn forget(&self) {
        if let Some(path) = &self.path {
            let _ = std::fs::remove_file(path);
        }
    }
}
