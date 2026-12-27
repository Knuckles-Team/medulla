//! The references of a bundle's records to files, and whether the bundle holds the files
//! (MEDULLA-DURABLE-KERNEL-R862.19).
//!
//! A reference is a file link of a graph node, an object of the S3 service, or a recorded holder
//! of a file. It dangles when no blob store of the bundle holds its content completely. The files
//! of the bundle are only read, in one pass, and no list of references is kept.

use std::path::{Path, PathBuf};

use medulla_protocol_types_result_contract::storage_wire::{StoreEntry, StoreState};
use medulla_store::redb_store::segments::{each_node_of_file, graphs_of_file};
use medulla_store::redb_store::DurableCrypto;
use redb::{ReadableDatabase as _, ReadableTable as _, TableDefinition};
use sha2::{Digest as _, Sha256};

/// The property that links a node to a file.
const NODE_FILE: &str = "__blob__";
const S3_INDEX: &str = "s3-index/kv.redb";
const S3_OBJECTS: &str = "s3:objects";
const BLOB_STORES: [&str; 2] = ["blob.redb", "s3-blob/blob.redb"];

const KV: TableDefinition<'static, (&str, &str), &[u8]> = TableDefinition::new("kv");
const CHUNKS: TableDefinition<'static, &str, &[u8]> = TableDefinition::new("cas_chunks");
const FILES: TableDefinition<'static, &str, &[u8]> = TableDefinition::new("cas_blobs");
const HOLDERS: TableDefinition<'static, (&str, &str), &[u8]> = TableDefinition::new("cas_holders");

/// What the check of one bundle found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReferenceCheck {
    /// References whose file the bundle holds.
    pub held: u64,
    /// References whose file the bundle does not hold.
    pub dangling: u64,
    /// Nodes that could not be read, and graphs that could not be opened with the configured key.
    pub unread: u64,
}

impl ReferenceCheck {
    fn count(&mut self, held: bool) {
        match held {
            true => self.held += 1,
            false => self.dangling += 1,
        }
    }

    /// What a person has to know about it, one sentence each.
    pub fn notices(&self) -> Vec<String> {
        let mut notices = Vec::new();
        if self.dangling > 0 {
            notices.push(format!(
                "{} references name files that the bundle does not hold.",
                self.dangling
            ));
        }
        if self.unread > 0 {
            notices.push(format!(
                "{} graphs or records can not be read with the configured data key, so their \
                 references to files were not checked.",
                self.unread
            ));
        }
        notices
    }
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// One table of a store file, opened read-only. A file without the table has no rows.
fn table<K: redb::Key + 'static, V: redb::Value + 'static>(
    path: &Path,
    definition: TableDefinition<'static, K, V>,
) -> Result<Option<redb::ReadOnlyTable<K, V>>, String> {
    let database = medulla_storage_recovery::physical::read_only::open_database(path)?;
    let read = database.begin_read().map_err(text)?;
    match read.open_table(definition) {
        Ok(table) => Ok(Some(table)),
        Err(redb::TableError::TableDoesNotExist(_)) => Ok(None),
        Err(error) => Err(text(error)),
    }
}

/// The tables of one blob store that say which files it holds.
struct BlobStore {
    path: PathBuf,
    files: Option<redb::ReadOnlyTable<&'static str, &'static [u8]>>,
    chunks: Option<redb::ReadOnlyTable<&'static str, &'static [u8]>>,
    /// The chunk bytes lie in an object store outside the engine.
    foreign: bool,
}

/// The chunk list of a file record, whose other fields the check does not need.
fn chunks_of(record: &[u8]) -> Result<Vec<String>, String> {
    #[derive(serde::Deserialize)]
    struct Chunks {
        chunks: Vec<String>,
    }
    rmp_serde::from_slice::<Chunks>(record)
        .map(|record| record.chunks)
        .map_err(text)
}

impl BlobStore {
    fn open(path: PathBuf, foreign: bool) -> Result<Self, String> {
        Ok(Self {
            files: table(&path, FILES)?,
            chunks: table(&path, CHUNKS)?,
            path,
            foreign,
        })
    }

    fn has_chunk(&self, digest: &str) -> Result<bool, String> {
        match &self.chunks {
            Some(chunks) => Ok(chunks.get(digest).map_err(text)?.is_some()),
            None => Ok(false),
        }
    }

    /// Whether the store holds the content of `digest` completely.
    fn holds(&self, digest: &str) -> Result<bool, String> {
        let record = match &self.files {
            Some(files) => files.get(digest).map_err(text)?,
            None => None,
        };
        let Some(record) = record else {
            return self.has_chunk(digest);
        };
        if self.foreign {
            return Ok(true);
        }
        for chunk in chunks_of(record.value())? {
            if !self.has_chunk(&chunk)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// The digest an S3 object record names.
fn object_digest(record: &[u8]) -> Result<String, String> {
    let record: serde_json::Value = rmp_serde::from_slice(record).map_err(text)?;
    record
        .get("digest")
        .or_else(|| record.get(0))
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "a record of the S3 index names no content".to_string())
}

/// The digest a node links to, when it links to a file. `row` is the unsealed node.
fn node_digest(row: &[u8]) -> Option<String> {
    // Most nodes link to nothing, so only a row that names the property is decoded.
    row.windows(NODE_FILE.len())
        .any(|part| part == NODE_FILE.as_bytes())
        .then(|| rmp_serde::from_slice::<serde_json::Value>(row).ok())
        .flatten()?
        .get(NODE_FILE)?
        .as_str()
        .map(|digest| digest.trim_start_matches("sha256:").to_string())
}

/// The manifest entry for file content at `place`, an object store outside the engine: its digest
/// covers the digest of every file the copied blob store of `bundle` names, in their order.
pub fn files_outside(bundle: &Path, place: &str) -> Result<StoreEntry, String> {
    let mut digest = Sha256::new();
    let path = bundle.join(BLOB_STORES[0]);
    if path.is_file() {
        if let Some(files) = table(&path, FILES)? {
            for row in files.iter().map_err(text)? {
                digest.update(row.map_err(text)?.0.value().as_bytes());
            }
        }
    }
    Ok(StoreEntry {
        state: StoreState::Foreign,
        reason: Some("the content of the files lies in an object store outside the engine".into()),
        rows: None,
        reference: Some(place.to_string()),
        digest: Some(format!("sha256:{}", hex::encode(digest.finalize()))),
    })
}

/// Check every reference of the store files in `bundle`. `foreign` says that the file content lies
/// in an object store outside the engine.
pub fn check_references(
    bundle: &Path,
    foreign: bool,
    crypto: DurableCrypto<'_>,
) -> Result<ReferenceCheck, String> {
    let mut stores = Vec::new();
    for name in BLOB_STORES {
        let path = bundle.join(name);
        if path.is_file() {
            stores.push(BlobStore::open(path, foreign)?);
        }
    }
    let held = |digest: &str| -> Result<bool, String> {
        for store in &stores {
            if store.holds(digest)? {
                return Ok(true);
            }
        }
        Ok(false)
    };
    let mut check = ReferenceCheck::default();
    for store in &stores {
        let Some(holders) = table(&store.path, HOLDERS)? else {
            continue;
        };
        for row in holders.iter().map_err(text)? {
            let (key, _) = row.map_err(text)?;
            check.count(foreign || store.holds(key.value().0)?);
        }
    }
    let index = bundle.join(S3_INDEX);
    if index.is_file() {
        if let Some(objects) = table(&index, KV)? {
            for row in objects.range((S3_OBJECTS, "")..).map_err(text)? {
                let (key, value) = row.map_err(text)?;
                if key.value().0 != S3_OBJECTS {
                    break;
                }
                check.count(foreign || held(&object_digest(value.value())?)?);
            }
        }
    }
    for shard in medulla_store::redb_layout::discover_current_shards(bundle)? {
        let database = medulla_storage_recovery::physical::read_only::open_database(&shard)?;
        let read = database.begin_read().map_err(text)?;
        for graph in graphs_of_file(&read)? {
            let mut failed = None;
            let walked = each_node_of_file(&read, &graph, crypto, |node, row| {
                // The media runtime seals its own rows, which link to no file by a property.
                if node.starts_with(medulla_kernel::crypto::SERVED_MODALITY_ROW_PREFIX) {
                    return Ok(());
                }
                match row.map(|row| node_digest(&row)) {
                    Err(_) => check.unread += 1,
                    Ok(None) => {}
                    Ok(Some(digest)) => match held(&digest) {
                        Ok(held) => check.count(held),
                        Err(error) => {
                            failed = Some(error);
                            return Err("a file store can not be read".to_string());
                        }
                    },
                }
                Ok(())
            });
            if let Some(error) = failed {
                return Err(error);
            }
            // Without its key a graph opens as a whole or not at all.
            check.unread += u64::from(walked.is_err());
        }
    }
    Ok(check)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "aa";
    const CHUNK: &str = "c1";
    const LOST: &str = "bb";

    fn write<K: redb::Key + 'static>(
        path: &Path,
        definition: TableDefinition<'static, K, &'static [u8]>,
        rows: &[(K::SelfType<'_>, Vec<u8>)],
    ) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let database = redb::Database::create(path).unwrap();
        let write = database.begin_write().unwrap();
        {
            let mut table = write.open_table(definition).unwrap();
            for (key, value) in rows {
                table.insert(key, value.as_slice()).unwrap();
            }
        }
        write.commit().unwrap();
    }

    fn packed(value: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.19
    #[test]
    fn a_reference_dangles_when_the_bundle_lacks_the_file_or_a_part_of_it() {
        let bundle = tempfile::tempdir().unwrap();
        let blobs = bundle.path().join(BLOB_STORES[0]);
        let file = packed(serde_json::json!({ "chunks": [CHUNK], "size": 1 }));
        write(&blobs, FILES, &[(FILE, file)]);
        write(
            &blobs,
            HOLDERS,
            &[((FILE, "a"), vec![]), ((LOST, "a"), vec![])],
        );
        let object = |digest: &str| packed(serde_json::json!({ "digest": digest }));
        write(
            &bundle.path().join(S3_INDEX),
            KV,
            &[
                ((S3_OBJECTS, "one"), object(FILE)),
                (("s3:zones", "other"), vec![0xc1]),
            ],
        );
        let check =
            |foreign| check_references(bundle.path(), foreign, DurableCrypto::none()).unwrap();

        // The file is named and its only part is not there.
        assert_eq!((check(false).held, check(false).dangling), (0, 3));
        write(&blobs, CHUNKS, &[(CHUNK, vec![1])]);
        let found = check(false);
        assert_eq!((found.held, found.dangling), (2, 1));
        assert!(found.notices()[0].starts_with("1 references"));
        // Content in an object store outside the engine is not in the bundle by design.
        assert_eq!(check(true).dangling, 0);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.19
    #[test]
    fn only_a_node_that_links_to_a_file_is_a_reference() {
        let linked = packed(serde_json::json!({ "__blob__": "sha256:aa", "name": "a" }));
        assert_eq!(node_digest(&linked).as_deref(), Some(FILE));
        let mentions = packed(serde_json::json!({ "name": "about __blob__" }));
        assert_eq!(node_digest(&mentions), None);
    }
}
