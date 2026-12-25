//! The first engine record of a data directory (`MEDULLA-DURABLE-KERNEL-R862.20`).
//!
//! The record says whether the engine is held. Its loss must not end a hold, so the stores
//! themselves show that a record existed: the record is written before the first graph shard gets
//! the layout of this build, and no earlier layout belongs to an engine that kept one
//! ([`GRAPH_SHARDS_WITHOUT_ENGINE_RECORD`]). A directory without a record is therefore new, or
//! written by such an earlier engine, or it lost its record and is held.

use std::path::Path;

use medulla_core_lifecycle::persist_lock::PersistDirLock;
use medulla_direct_state::hold::{
    refuse_retired, write_first_record, FoundRecord, ENGINE_RECORD_FILE,
};
use medulla_storage::{
    classify_recovered_owner_store_format, LayoutPredecessor, OwnerLayout, OwnerStoreFormat,
    UnreadStore, GRAPH_SHARDS_WITHOUT_ENGINE_RECORD,
};

use super::check::Finding;
use super::discover::{discover, StoreFile};

/// What the stores of a directory show about an engine record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum StoreEvidence {
    /// No engine kept a record: there is no graph store, or an earlier engine wrote all of them.
    NoRecordYet,
    /// The named store was opened by an engine that keeps a record.
    HadRecord(String),
    /// The named store can not be read, so nobody knows.
    Unreadable(String),
}

/// What one graph store shows.
enum Shard {
    /// An engine without a record wrote its layout.
    Earlier,
    /// An engine that keeps a record wrote its layout.
    Recorded,
    Empty,
    Unreadable,
}

impl Shard {
    fn of(predecessor: &LayoutPredecessor) -> Self {
        let earlier = GRAPH_SHARDS_WITHOUT_ENGINE_RECORD
            .iter()
            .any(|earlier| earlier.owner_tables == predecessor.owner_tables);
        if earlier {
            Self::Earlier
        } else {
            Self::Recorded
        }
    }

    /// A store that was not closed cleanly is recovered first, as its ordinary open does.
    fn read(path: &Path) -> Self {
        match classify_recovered_owner_store_format(path) {
            Ok(found) => match found.format {
                OwnerStoreFormat::UpgradeAvailable(upgrade) => Self::of(upgrade.predecessor),
                OwnerStoreFormat::NoUpgrade(predecessor) => Self::of(predecessor),
                OwnerStoreFormat::Current(_) | OwnerStoreFormat::Unknown(_) => Self::Recorded,
            },
            Err(UnreadStore::Empty) => Self::Empty,
            Err(UnreadStore::Undeclared(_) | UnreadStore::Damaged(_)) => Self::Unreadable,
        }
    }

    fn found(finding: &Finding) -> Self {
        match finding {
            Finding::Admitted(upgrade, _) | Finding::Remembered(upgrade) => {
                Self::of(upgrade.predecessor)
            }
            Finding::Current(..) => Self::Recorded,
            Finding::Empty => Self::Empty,
            Finding::Refused(_) | Finding::Unread(_) => Self::Unreadable,
        }
    }
}

/// Look at every graph store of `data_dir`. The caller holds the lock of the directory.
pub(super) fn evidence(data_dir: &Path) -> Result<StoreEvidence, String> {
    let stores = discover(data_dir)?;
    let shown = |store: &StoreFile| Shard::read(&store.path);
    Ok(judge(stores.iter().map(|store| (store, shown(store)))))
}

/// What the check of an upgrade run found, which has the stores open.
pub(super) fn evidence_of(checked: &[(&StoreFile, Finding)]) -> StoreEvidence {
    let findings = checked.iter();
    judge(findings.map(|(store, finding)| (*store, Shard::found(finding))))
}

fn judge<'a>(stores: impl Iterator<Item = (&'a StoreFile, Shard)>) -> StoreEvidence {
    let (mut unreadable, mut jobs, mut shards) = (None, None, 0);
    for (store, shard) in stores {
        if store.served_layout == Some(OwnerLayout::Jobs) {
            jobs = Some(store.name.clone());
        }
        if store.served_layout != Some(OwnerLayout::GraphShard) {
            continue;
        }
        shards += 1;
        match shard {
            Shard::Recorded => return StoreEvidence::HadRecord(store.name.clone()),
            Shard::Unreadable => unreadable = unreadable.or(Some(store.name.clone())),
            Shard::Earlier | Shard::Empty => {}
        }
    }
    match (unreadable, jobs) {
        (Some(name), _) => StoreEvidence::Unreadable(name),
        // Jobs without any graph store: the graph stores of an engine were left out.
        (None, Some(name)) if shards == 0 => StoreEvidence::HadRecord(name),
        _ => StoreEvidence::NoRecordYet,
    }
}

/// Write the first record of `data_dir` if it has none. A store that can not be read gets none:
/// the check of the stores refuses it, and an engine without a record is held.
pub(super) fn ensure_record(
    data_dir: &Path,
    evidence: impl FnOnce() -> Result<StoreEvidence, String>,
) -> Result<(), String> {
    if FoundRecord::read(data_dir) != FoundRecord::Absent {
        return Ok(());
    }
    let lost = match evidence()? {
        StoreEvidence::NoRecordYet => None,
        StoreEvidence::HadRecord(store) => Some(format!(
            "the store {store} belongs to an engine that keeps {ENGINE_RECORD_FILE}, and the data \
             directory has none, so it can be a copy, or a store that was held"
        )),
        StoreEvidence::Unreadable(_) => return Ok(()),
    };
    write_first_record(data_dir, now_ms(), lost)
}

/// Admit an engine to its data directory, before it opens or upgrades a store: every store has the
/// format of this build, no restore was cut off there, the engine was not moved away, and the directory has an engine record.
pub fn admit_engine(data_dir: &Path, _lock: &PersistDirLock) -> Result<(), String> {
    super::format_gate::refuse_other_formats(data_dir)?;
    medulla_persistence_shardops::restore_run::refuse_interrupted_restore(data_dir)?;
    refuse_retired(data_dir)?;
    ensure_record(data_dir, || evidence(data_dir))
}

pub(super) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| {
            u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
        })
}
