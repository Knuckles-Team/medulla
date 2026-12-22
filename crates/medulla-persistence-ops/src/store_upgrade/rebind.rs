//! Explicit re-binding of a copied data directory
//! (MEDULLA-DURABLE-KERNEL-R862.2).
//!
//! A store binds to the device and inode of its file, so a copied data
//! directory refuses the ordinary open. `rebind` is the one command that says
//! the copy is intended. Each copied store is measured against the same-named
//! store of the directory it was copied from, rebound through the storage
//! kernel's `rebind_copied_store`, and measured again. Nothing is written
//! unless every store passes the pre-checks.
//!
//! A store that was not closed cleanly can not be measured before its recovery,
//! and the source is never written. Its copy must therefore hold the bytes of
//! the source; the copy is then recovered, and measured before and after its
//! rebind.

use std::io::BufRead;
use std::path::{Path, PathBuf};

use medulla_storage::{
    rebind_copied_store, recovery_store_data_fingerprint, store_closed_cleanly,
    store_root_is_current, validate_recovery_store_read_only,
};
use medulla_storage_recovery::physical::read_only::open_read_only;

use super::discover::{discover_complete, StoreFile};
use super::existing_directory;
use super::report::{Report, StoreReport, StoreStatus};

/// What `rebind` was asked to do.
#[derive(Debug, Clone)]
pub struct RebindOptions {
    /// The data directory the copy was made from.
    pub copied_from: PathBuf,
    /// The explicit confirmation. Without it nothing is opened.
    pub confirm: bool,
}

/// One copied store with the store it was copied from.
struct Pair<'a> {
    store: &'a StoreFile,
    source: PathBuf,
    /// The copy was closed cleanly, so both files can be measured as they are.
    clean: bool,
}

/// Re-bind every copied store under `data_dir` to its own path.
pub fn rebind(data_dir: &Path, options: &RebindOptions) -> Report {
    match rebind_stores(data_dir, options) {
        Ok(stores) => Report::finished("rebind", data_dir, stores, 0),
        Err(error) => Report::refused("rebind", data_dir, error),
    }
}

fn rebind_stores(data_dir: &Path, options: &RebindOptions) -> Result<Vec<StoreReport>, String> {
    if !options.confirm {
        return Err(
            "REBIND_NOT_CONFIRMED: rebind rewrites the store roots of a copied data directory; \
             pass --confirm to run it"
                .to_string(),
        );
    }
    let data_dir = existing_directory(data_dir)?;
    let copied_from = existing_directory(&options.copied_from)?;
    // The same single-writer lock the engine holds for its whole lifetime.
    let _lease = medulla_core_lifecycle::persist_lock::acquire(&data_dir.to_string_lossy())?;
    let stores = discover_complete(&data_dir, true)?;

    let mut reports = Vec::with_capacity(stores.len());
    let mut pairs = Vec::new();
    for store in &stores {
        let named = |error: String| format!("store {}: {error}", store.name);
        let clean = store_closed_cleanly(&store.path).map_err(named)?;
        if clean && store_root_is_current(&store.path).map_err(named)? {
            reports.push(StoreReport::new(
                &store.name,
                store.served_layout,
                StoreStatus::Current,
                "already bound to this path; skipped".to_string(),
            ));
        } else {
            let source = copied_from.join(&store.name);
            if !std::fs::symlink_metadata(&source).is_ok_and(|metadata| metadata.is_file()) {
                return Err(format!(
                    "REBIND_SOURCE_MISSING: {} has no same-named store under {}",
                    store.name,
                    copied_from.display()
                ));
            }
            pairs.push(Pair {
                store,
                source,
                clean,
            });
        }
    }

    // Check every pair before the first write: the source is validated
    // read-only, and the copy must carry the same data rows as its source.
    for pair in &pairs {
        if pair.clean {
            validate_source(pair)?;
            if recovery_store_data_fingerprint(&pair.store.path)?
                != recovery_store_data_fingerprint(&pair.source)?
            {
                return Err(fingerprint_changed(pair.store));
            }
        } else if !same_bytes(&pair.store.path, &pair.source)
            .map_err(|error| format!("store {}: {error}", pair.store.name))?
        {
            return Err(format!(
                "REBIND_STORE_UNCLEAN: {} was not closed cleanly and does not hold the bytes of \
                 its source; copy it again while no engine runs",
                pair.store.name
            ));
        }
    }

    let mut fingerprints = Vec::with_capacity(pairs.len());
    for pair in &pairs {
        if !pair.clean {
            recover(pair.store)?;
        }
        fingerprints.push(recovery_store_data_fingerprint(&pair.store.path)?);
    }

    for (pair, source_fingerprint) in pairs.iter().zip(fingerprints) {
        rebind_copied_store(&pair.store.path, &pair.source)?;
        if recovery_store_data_fingerprint(&pair.store.path)? != source_fingerprint {
            return Err(fingerprint_changed(pair.store));
        }
        reports.push(StoreReport::new(
            &pair.store.name,
            pair.store.served_layout,
            StoreStatus::Rebound,
            if pair.clean {
                "rebound to this path; data rows unchanged".to_string()
            } else {
                "recovered and rebound to this path; data rows unchanged".to_string()
            },
        ));
    }
    Ok(reports)
}

/// Recover a copy that was not closed cleanly, as its ordinary open would. The last commit of a
/// store is durable, so nothing is lost.
fn recover(store: &StoreFile) -> Result<(), String> {
    use medulla_storage::UnreadStore;
    match medulla_storage::classify_recovered_owner_store_format(&store.path) {
        Ok(_) | Err(UnreadStore::Undeclared(_)) => Ok(()),
        Err(UnreadStore::Empty) => Err(format!("store {}: the file is empty", store.name)),
        Err(UnreadStore::Damaged(error)) => Err(format!("store {}: {error}", store.name)),
    }
}

fn same_bytes(left: &Path, right: &Path) -> Result<bool, String> {
    let open = |path: &Path| {
        std::fs::File::open(path)
            .map(|file| std::io::BufReader::with_capacity(1 << 20, file))
            .map_err(|error| error.to_string())
    };
    let (mut left, mut right) = (open(left)?, open(right)?);
    loop {
        let one = left.fill_buf().map_err(|error| error.to_string())?;
        let other = right.fill_buf().map_err(|error| error.to_string())?;
        let length = one.len().min(other.len());
        if length == 0 {
            return Ok(one.len() == other.len());
        }
        if one[..length] != other[..length] {
            return Ok(false);
        }
        left.consume(length);
        right.consume(length);
    }
}

/// Run the read-only recovery validation on the source store. The copy is never
/// validated this way before its rebind: it fails that check by design.
fn validate_source(pair: &Pair<'_>) -> Result<(), String> {
    let integrity = if pair.store.name == medulla_persistence_shardops::backup::ADMIN_MUTATIONS_FILE
    {
        medulla_persistence_shardops::admin_integrity::admin_mutations_private_integrity()
    } else {
        None
    };
    let source = open_read_only(&pair.source, integrity)
        .map_err(|error| format!("source store {}: {error}", pair.store.name))?;
    validate_recovery_store_read_only(&source)
        .map(|_| ())
        .map_err(|error| format!("source store {}: {error}", pair.store.name))
}

fn fingerprint_changed(store: &StoreFile) -> String {
    format!(
        "REBIND_FINGERPRINT_CHANGED: {} does not hold the data rows of its source",
        store.name
    )
}
