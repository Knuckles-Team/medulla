//! Test support: the graph-shard manifests recorded under
//! `fixtures/lineage/`.
//!
//! Each fixture is the manifest row and table census an EARLIER build of this
//! crate wrote for a fresh graph shard, captured by running that build (see the
//! fixture directory's `README.md` for the commit and command of each). They
//! are the evidence that a layout predecessor declared in
//! [`medulla_storage::owner::lineage`] is the layout existing files really have, rather
//! than whatever the current table list happens to reduce to.

use medulla_storage::owner::identity::PhysicalStoreIdentity;
use medulla_storage::physical::manifest::OwnerManifest;
use medulla_storage_recovery::codec::decode_ledger_record;
use medulla_storage_recovery::physical::incarnation::STORAGE_KERNEL_SCHEMA_VERSION;
use medulla_storage_recovery::tables::OWNER_MANIFEST;
use redb::{ReadableDatabase, TableHandle};
use std::path::Path;

/// A fresh graph shard as written before the repository-enrichment tables.
pub(crate) const BEFORE_ENRICHMENT: &str =
    include_str!("../../medulla-storage/fixtures/lineage/graph-shard-before-enrichment.txt");

/// A fresh graph shard as written immediately before the operation
/// audit-append idempotency index.
pub(crate) const BEFORE_AUDIT_REQUESTS: &str =
    include_str!("../../medulla-storage/fixtures/lineage/graph-shard-before-audit-requests.txt");

/// What one build persisted for a fresh graph shard.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RecordedLayout {
    /// The exact bytes of the single owner manifest row.
    pub(crate) manifest_bytes: Vec<u8>,
    /// Every table the file holds, sorted by name.
    pub(crate) tables: Vec<String>,
}

fn field<'a>(recorded: &'a str, name: &str) -> &'a str {
    recorded
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        .unwrap_or_else(|| panic!("the lineage fixture has no `{name}` line"))
}

fn decode_hex(text: &str) -> Vec<u8> {
    assert!(text.len().is_multiple_of(2), "odd-length hex in fixture");
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex digit in fixture"))
        .collect()
}

/// The identity a fixture's file was created under.
pub(crate) fn recorded_identity(recorded: &str) -> PhysicalStoreIdentity {
    PhysicalStoreIdentity::new(field(recorded, "identity")).unwrap()
}

impl RecordedLayout {
    pub(crate) fn parse(recorded: &str) -> Self {
        assert_eq!(field(recorded, "multimap_tables"), "");
        Self {
            manifest_bytes: decode_hex(field(recorded, "manifest_hex")),
            tables: field(recorded, "tables")
                .split(',')
                .map(str::to_string)
                .collect(),
        }
    }

    /// The recorded layout under the format number this build writes. The recorded builds wrote
    /// number 2; nothing else of their manifest differs.
    pub(crate) fn of_this_format(recorded: &str) -> Self {
        let mut layout = Self::parse(recorded);
        let name = b"schema_version";
        let row = &mut layout.manifest_bytes;
        let at = row.windows(name.len()).position(|part| part == name);
        let number = &mut row[at.expect("the manifest names its format") + name.len()];
        assert_eq!(*number, 2, "the format number of the recorded builds");
        *number = u8::try_from(STORAGE_KERNEL_SCHEMA_VERSION).unwrap();
        layout
    }

    /// What the file at `path` persists right now, read through plain redb so
    /// no layout validation of this build stands between the test and the
    /// bytes.
    pub(crate) fn read(path: &Path) -> Self {
        let database = redb::Database::open(path).unwrap();
        let read = database.begin_read().unwrap();
        let manifest_bytes = read
            .open_table(OWNER_MANIFEST)
            .unwrap()
            .get("manifest")
            .unwrap()
            .expect("an owner file has a manifest row")
            .value()
            .to_vec();
        let mut tables: Vec<String> = read
            .list_tables()
            .unwrap()
            .map(|table| table.name().to_string())
            .collect();
        tables.sort();
        Self {
            manifest_bytes,
            tables,
        }
    }

    pub(crate) fn manifest(&self) -> OwnerManifest {
        decode_ledger_record(&self.manifest_bytes).unwrap()
    }
}
