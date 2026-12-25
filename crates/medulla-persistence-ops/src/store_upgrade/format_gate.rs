//! No run touches a data directory that another store format wrote
//! (MEDULLA-DURABLE-KERNEL-R070.10).
//!
//! [`refuse_other_formats`] reads the format number of every store file the engine would open, and
//! nothing else of it. It runs before a start or a command recovers, upgrades or creates anything,
//! so a refused directory keeps every store file as it was. One file of another format refuses the
//! whole directory: beside it, no store is upgraded and no new one is created.
//!
//! A file without a number, or with a damaged one, is not judged here, so a damaged catalog can still
//! be rebuilt. The check of the stores and their ordinary open say what is wrong with it, under
//! another code.

use std::collections::BTreeMap;
use std::path::Path;

use medulla_direct_state::hold::ENGINE_RECORD_FILE;
use medulla_storage_recovery::physical::format_mark::{admit_format, stored_format};

use super::discover::{discover, StoreFile};

/// The refusal of `store` when its format number is not the one of this build.
pub(super) fn admit_store(store: &StoreFile, recover_a_view: bool) -> Result<(), String> {
    match stored_format(&store.path, recover_a_view) {
        Ok(Some(format)) => admit_format(format),
        Ok(None) | Err(_) => Ok(()),
    }
}

/// Refuse `data_dir` when one of its stores has another format than this build.
pub(super) fn refuse_other_formats(data_dir: &Path) -> Result<(), String> {
    // Every engine of this format keeps a record in its directory. Beside a record, a store that
    // was not closed cleanly is judged after its recovery, so a restart does not read it twice.
    let recover_a_view = !data_dir.join(ENGINE_RECORD_FILE).exists();
    let mut refused: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for store in discover(data_dir)? {
        if let Err(refusal) = admit_store(&store, recover_a_view) {
            refused.entry(refusal).or_default().push(store.name);
        }
    }
    if refused.is_empty() {
        return Ok(());
    }
    let refusals = refused.iter().map(|(refusal, stores)| {
        format!(
            "{refusal}. Data directory: {}. Stores: {}",
            data_dir.display(),
            stores.join(", ")
        )
    });
    Err(refusals.collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
mod tests;
