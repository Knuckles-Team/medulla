//! Why a backup or a restore was refused (`MEDULLA-DURABLE-KERNEL-R862.11`): a closed list of the
//! checks, each with one sentence for the caller. The detail can name files of the host, so it is
//! for the log of the server and for the offline command only.

use medulla_method_contract::contract::ServerErrorCode;

/// A check of a backup or a restore that can fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusedCheck {
    /// The folder of the bundle.
    BundleFolder,
    /// `MANIFEST.json`, and the files of the bundle against it.
    Manifest,
    /// The data key.
    DataKey,
    /// The number of shards to restore to.
    ShardCount,
    /// The point in time, and the replay of the archive up to it.
    PointInTime,
    /// The folder a restore writes to.
    RestoreFolder,
    /// The files with the graphs.
    GraphStores,
    /// The files with everything besides the graphs.
    OtherStores,
    /// The transactions that were open when the backup started.
    OpenTransactions,
    /// No graph moves between shards.
    MovingGraph,
    /// The files that the records of the bundle name.
    References,
}

impl RefusedCheck {
    /// Every check.
    pub const ALL: [Self; 11] = [
        Self::BundleFolder,
        Self::Manifest,
        Self::DataKey,
        Self::ShardCount,
        Self::PointInTime,
        Self::RestoreFolder,
        Self::GraphStores,
        Self::OtherStores,
        Self::OpenTransactions,
        Self::MovingGraph,
        Self::References,
    ];

    /// The sentence for the caller. It names no path, no content and no tenant.
    pub const fn sentence(self) -> &'static str {
        match self {
            Self::BundleFolder => {
                "the folder of the bundle could not be written; check its space and its rights"
            }
            Self::Manifest => {
                "MANIFEST.json of the bundle is missing or unreadable, or the files of the bundle \
                 do not match it"
            }
            Self::DataKey => {
                "the data key of the server is not the one the bundle names, or the stores of the \
                 server do not share one key"
            }
            Self::ShardCount => "the number of shards must be from 1 to 64",
            Self::PointInTime => {
                "the asked point in time is not covered, or the replay up to it failed"
            }
            Self::RestoreFolder => {
                "the folder of the restore is in use, holds other stores or could not be written"
            }
            Self::GraphStores => "the files with the graphs could not be copied and checked",
            Self::OtherStores => {
                "one of the stores besides the graphs (identities, key-value data, SQL tables, \
                 catalogs, administration, files, time series, statecharts) could not be copied \
                 and checked, or this version does not know it"
            }
            Self::OpenTransactions => {
                "administration records or transactions over several shards changed during the \
                 backup; repeat the backup"
            }
            Self::MovingGraph => {
                "a graph is being moved between shards; repeat the backup after the move"
            }
            Self::References => {
                "the records of the bundle name files that it does not hold; repeat the restore \
                 with dangling references allowed to go on without these files"
            }
        }
    }

    /// Turn the detail of a failure into the refusal of this check.
    pub fn refusal(self) -> impl Fn(String) -> Refusal {
        move |detail| Refusal {
            check: self,
            detail,
        }
    }
}

/// A refused backup or restore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The check that failed.
    pub check: RefusedCheck,
    /// What failed in it. It can name files of the host.
    pub detail: String,
}

impl Refusal {
    /// The answer for a caller of the server.
    pub fn public_text(&self) -> String {
        format!(
            "{}: {}",
            ServerErrorCode::BackupRefused.as_str(),
            self.check.sentence()
        )
    }
}

impl From<Refusal> for String {
    fn from(refusal: Refusal) -> Self {
        refusal.detail
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R862.11
    #[test]
    fn every_check_has_its_own_sentence_and_hides_the_detail() {
        let mut sentences = std::collections::BTreeSet::new();
        for check in RefusedCheck::ALL {
            let refusal = check.refusal()("/data/secret-folder/graph-0.redb".to_string());
            let text = refusal.public_text();
            assert!(text.starts_with("BACKUP_REFUSED: "), "{text}");
            assert!(!text.contains('/'), "{text}");
            assert!(
                sentences.insert(text),
                "{check:?} has a sentence of its own"
            );
            assert_eq!(String::from(refusal), "/data/secret-folder/graph-0.redb");
        }
    }
}
