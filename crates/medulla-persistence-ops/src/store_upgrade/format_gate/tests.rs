//! A directory with a store of another format, and one with a damaged store, against every way in.

use super::super::discover::store_identity;
use super::super::tests::{confirmed, data_dir, file_digest, identity, inspect, old_agent_library};
use super::super::{admit_engine, apply, catalog_rebuild, CatalogRebuildOptions, EXIT_FAILED};
use super::*;
use medulla_core_lifecycle::persist_lock::acquire;
use medulla_storage::{GraphShardOwner, KvOwner, OwnerLayout, StorageKernel};
use medulla_storage_recovery::physical::incarnation::{
    stamp_root_format, STORAGE_KERNEL_SCHEMA_VERSION,
};
use medulla_storage_recovery::tables::{OWNER_MANIFEST, STORE_ROOT};
use medulla_store::redb_layout::shard_filename;
use medulla_store::redb_store::shard::SHARD_PHYSICAL_STORE;
use std::path::PathBuf;

/// The first graph shard.
const SHARD: &str = "graph-0.redb";
/// The one file of the S3 index in a subdirectory.
const NESTED: &str = "s3-index/kv.redb";

fn shard(dir: &Path, format: u16) -> PathBuf {
    let path = dir.join(shard_filename(0));
    let name = identity(SHARD_PHYSICAL_STORE);
    drop(StorageKernel::create_owner::<GraphShardOwner>(&path, name, None).unwrap());
    stamp(&path, format);
    path
}

fn nested(dir: &Path, format: u16) {
    let path = dir.join(NESTED);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let store = StoreFile::new(dir, path.clone(), Some(OwnerLayout::Kv));
    let name = identity(&store_identity(&store, OwnerLayout::Kv).unwrap());
    drop(StorageKernel::create_owner::<KvOwner>(&path, name, None).unwrap());
    stamp(&path, format);
}

/// Give a closed store the format number `format`, as the release of that format writes it.
fn stamp(path: &Path, format: u16) {
    rewrite(path, OWNER_MANIFEST, |row| set_number(row, format));
    let database = redb::Database::open(path).unwrap();
    let write = database.begin_write().unwrap();
    stamp_root_format(&write, format).unwrap();
    write.commit().unwrap();
}

/// Change the format number of an encoded row in place; a small number is one byte.
fn set_number(row: &mut [u8], format: u16) {
    let name = b"schema_version";
    let at = row.windows(name.len()).position(|part| part == name);
    row[at.unwrap() + name.len()] = u8::try_from(format).unwrap();
}

/// Every name below `dir` with the digest of its bytes, without the lock file, which names the
/// process that asked last.
fn contents(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(dir).unwrap().display().to_string();
            if path.is_dir() {
                found.insert(name, Vec::new());
                open.push(path);
            } else if !name.ends_with(".lock") {
                found.insert(name, file_digest(&path));
            }
        }
    }
    found
}

/// The answer of a start, `inspect`, `apply` and `catalog-rebuild` on `dir`.
fn every_way_in(dir: &Path) -> Vec<Option<String>> {
    let started = {
        let held = acquire(&dir.to_string_lossy()).unwrap();
        admit_engine(dir, &held).err()
    };
    let commands = [
        inspect(dir),
        apply(dir, &confirmed()),
        catalog_rebuild(dir, &CatalogRebuildOptions::default()),
    ];
    let refused = commands.map(|report| (report.exit_code == EXIT_FAILED).then(|| report.render()));
    std::iter::once(started).chain(refused).collect()
}

/// MEDULLA-DURABLE-KERNEL-R070.10: a store of an earlier format refuses the whole directory by its
/// number, wherever it lies and beside whatever, and every file stays as it was.
#[test]
fn a_store_of_another_format_refuses_every_way_in_and_nothing_is_written() {
    let now = STORAGE_KERNEL_SCHEMA_VERSION;
    type Fill<'a> = &'a dyn Fn(&Path);
    let cases: [(&str, u16, Fill<'_>); 4] = [
        (SHARD, now - 1, &|dir| drop(shard(dir, now - 1))),
        // A folder of this format with one earlier store in a subdirectory.
        (NESTED, now - 1, &|dir| {
            shard(dir, now);
            nested(dir, now - 1);
        }),
        // Beside a store that waits for a registered upgrade.
        (SHARD, now - 1, &|dir| {
            shard(dir, now - 1);
            old_agent_library(dir);
        }),
        (SHARD, now + 1, &|dir| drop(shard(dir, now + 1))),
    ];
    for (named, format, fill) in cases {
        let dir = data_dir();
        fill(dir.path());
        let before = contents(dir.path());
        let code = if format < now {
            "STORE_FORMAT_TOO_OLD"
        } else {
            "STORE_FORMAT_TOO_NEW"
        };
        for refusal in every_way_in(dir.path()) {
            let refusal = refusal.expect("the directory is refused");
            assert!(refusal.contains(code), "{refusal}");
            assert!(refusal.contains(&format!("format {format}")), "{refusal}");
            assert!(refusal.contains(named), "{refusal}");
            assert!(refusal.contains("Nothing was changed"), "{refusal}");
        }
        assert_eq!(contents(dir.path()), before, "{named} {format}");
    }
}

/// MEDULLA-DURABLE-KERNEL-R070.10: a store that was cut off by a crash is known by its number too,
/// and its recovery waits for the release that wrote it.
#[test]
fn a_store_of_an_earlier_format_that_was_not_closed_keeps_its_bytes() {
    let dir = data_dir();
    let path = shard(dir.path(), STORAGE_KERNEL_SCHEMA_VERSION - 1);
    crash(&path);
    let before = contents(dir.path());
    assert_eq!(stored_format(&path, false), Ok(None));
    for refusal in every_way_in(dir.path()) {
        let refusal = refusal.expect("the directory is refused");
        assert!(refusal.contains("STORE_FORMAT_TOO_OLD"), "{refusal}");
    }
    assert_eq!(contents(dir.path()), before);
}

/// MEDULLA-DURABLE-KERNEL-R070.10: damage is never called an earlier format, so nobody is told to
/// start with an empty directory because of it.
#[test]
fn a_damaged_store_of_this_format_is_not_called_old() {
    for damage in [
        Damage::Manifest,
        Damage::RootNumber,
        Damage::ManifestNumber,
        Damage::RootName,
        Damage::CutOff,
        Damage::CutShort,
    ] {
        let dir = data_dir();
        let path = shard(dir.path(), STORAGE_KERNEL_SCHEMA_VERSION);
        damage.on(&path);
        assert_eq!(refuse_other_formats(dir.path()), Ok(()), "{damage:?}");
        let report = inspect(dir.path());
        assert_eq!(report.exit_code, EXIT_FAILED, "{damage:?}");
        let inspected = report.render();
        let name = identity(SHARD_PHYSICAL_STORE);
        let opened = StorageKernel::open_owner::<GraphShardOwner>(&path, name, None)
            .map(drop)
            .expect_err("the damaged store does not open");
        let held = acquire(&dir.path().to_string_lossy()).unwrap();
        let started = super::super::auto_migrate::migrate_on_open(dir.path(), &held).unwrap();
        assert!(started.refused[0].blocks_startup, "{damage:?}");
        let started = started.refused[0].error.to_string();
        for shown in [&inspected, &opened, &started] {
            assert!(!shown.contains("STORE_FORMAT_TOO"), "{damage:?}: {shown}");
            assert!(!shown.contains("empty data"), "{damage:?}: {shown}");
            assert!(
                shown.contains("STORE_FORMAT_DAMAGED"),
                "{damage:?}: {shown}"
            );
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Damage {
    /// The manifest row does not decode.
    Manifest,
    /// The number in the root changed and its digest did not.
    RootNumber,
    /// The number in the manifest changed and the root did not.
    ManifestNumber,
    /// The root names another file and keeps its digest.
    RootName,
    /// The file ends early.
    CutOff,
    /// The file ends inside its header.
    CutShort,
}

impl Damage {
    fn on(self, path: &Path) {
        match self {
            Self::Manifest => rewrite(path, OWNER_MANIFEST, |row| row.truncate(row.len() / 2)),
            Self::RootNumber => rewrite(path, STORE_ROOT, |row| {
                set_number(row, STORAGE_KERNEL_SCHEMA_VERSION - 1);
            }),
            Self::ManifestNumber => rewrite(path, OWNER_MANIFEST, |row| {
                set_number(row, STORAGE_KERNEL_SCHEMA_VERSION - 1);
            }),
            Self::RootName => rewrite(path, STORE_ROOT, |row| {
                let name = b"root_id";
                let at = row.windows(name.len()).position(|part| part == name);
                // The last letter of the name, which stands before the next key.
                let next = b"identity_digest";
                let end = row.windows(next.len()).position(|part| part == next);
                assert!(at < end);
                let last = end.unwrap() - 2;
                row[last] = if row[last] == b'a' { b'b' } else { b'a' };
            }),
            Self::CutOff => {
                let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
                file.set_len(file.metadata().unwrap().len() / 2).unwrap();
            }
            Self::CutShort => {
                let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
                file.set_len(100).unwrap();
            }
        }
    }
}

fn rewrite(
    path: &Path,
    table: redb::TableDefinition<&'static str, &'static [u8]>,
    change: impl FnOnce(&mut Vec<u8>),
) {
    use redb::ReadableTable;

    let database = redb::Database::open(path).unwrap();
    let write = database.begin_write().unwrap();
    {
        let mut open = write.open_table(table).unwrap();
        let (key, mut row) = {
            let (key, row) = open.iter().unwrap().next().unwrap().unwrap();
            (key.value().to_string(), row.value().to_vec())
        };
        change(&mut row);
        open.insert(key.as_str(), row.as_slice()).unwrap();
    }
    write.commit().unwrap();
}

/// Leave the file as a process leaves it that is killed while the store is open.
fn crash(path: &Path) {
    let database = redb::Database::open(path).unwrap();
    let copy = path.with_extension("open");
    std::fs::copy(path, &copy).unwrap();
    drop(database);
    // The same file, so that it keeps its inode.
    std::fs::write(path, std::fs::read(&copy).unwrap()).unwrap();
    std::fs::remove_file(copy).unwrap();
}
