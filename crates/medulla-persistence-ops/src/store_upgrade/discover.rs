//! Which owner store files a served data directory holds, and the physical
//! identity the server opens each store kind under.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use medulla_storage::OwnerLayout;

use medulla_persistence_shardops::durable_stores::{
    bundled_store_authority, store_files_below, BackupScope, DURABLE_STORES, NESTED_STORES,
    SEMANTIC_INDEX_DIR,
};

#[cfg(feature = "query")]
pub(super) use medulla_storage_schema::sql_names::SQL_PHYSICAL_STORE;

/// The physical identity the analytics-job store opens under. The job store is a
/// separate durability domain outside the graph bundle, so the bundled registry does
/// not declare it; it is restated here, and the registered job-store upgrades are the ones that need it.
pub(super) const JOBS_PHYSICAL_STORE: &str = "eg-jobs:analytics-jobs";

/// The physical identity and layout the server opens `file_name` under: the
/// bundled registry's declaration, or the job store's.
fn served_authority(file_name: &str) -> Option<(&'static str, OwnerLayout)> {
    if file_name == "jobs.redb" {
        return Some((JOBS_PHYSICAL_STORE, OwnerLayout::Jobs));
    }
    bundled_store_authority(file_name)
}

/// The physical-identity prefix of the tenant semantic index owner files. Restated here: each
/// file's identity
/// is this prefix and its own file name, so it has no one static identity.
pub(super) const SEMANTIC_TENANT_PHYSICAL_PREFIX: &str = "eg-core:semantic-index:v3";

/// One owner store file found under the data directory.
pub(super) struct StoreFile {
    /// Path relative to the data directory, as reported to the operator.
    pub(super) name: String,
    pub(super) path: PathBuf,
    /// The store kind the server opens this file as, when this build declares
    /// one for the file's name.
    pub(super) served_layout: Option<OwnerLayout>,
}

impl StoreFile {
    pub fn new(data_dir: &Path, path: PathBuf, served_layout: Option<OwnerLayout>) -> Self {
        let name = path
            .strip_prefix(data_dir)
            .unwrap_or(&path)
            .display()
            .to_string();
        Self {
            name,
            path,
            served_layout,
        }
    }
}

/// Every owner store file under `data_dir`, in the order they are reported
/// and upgraded: graph shards by index, the named stores in registry order,
/// then the SQL catalogs and semantic index files by file name, and the stores
/// of the subdirectories.
pub(super) fn discover(data_dir: &Path) -> Result<Vec<StoreFile>, String> {
    let mut stores = shard_files(data_dir)?;
    stores.extend(named_files(data_dir));
    stores.extend(sql_catalog_files(data_dir)?);
    stores.extend(semantic_index_files(data_dir)?);
    stores.extend(nested_files(data_dir));
    Ok(stores)
}

/// The stores that a command works on: those of [`discover`], and in a rebind also the semantic
/// index files that wait for their own offline upgrade. A store file that this version does not
/// know refuses the command by its name, so none is left out in silence.
pub(super) fn discover_complete(data_dir: &Path, rebind: bool) -> Result<Vec<StoreFile>, String> {
    medulla_store::redb_layout::discover_indexed_shards(data_dir)?;
    let mut stores = discover(data_dir)?;
    let known: BTreeSet<PathBuf> = stores.iter().map(|store| store.path.clone()).collect();
    let semantic_index = data_dir.join(SEMANTIC_INDEX_DIR);
    let mut unknown = Vec::new();
    for path in store_files_below(data_dir, None)?.difference(&known) {
        let store = StoreFile::new(data_dir, path.clone(), None);
        if !path.starts_with(&semantic_index) {
            unknown.push(store.name);
        } else if rebind {
            stores.push(store);
        }
    }
    if unknown.is_empty() {
        return Ok(stores);
    }
    Err(format!(
        "STORE_FILE_UNKNOWN: this version opens no store at {}; move the file out of the data \
         directory if no service uses it",
        unknown.join(", ")
    ))
}

/// The physical identity the server opens a store of `layout` under. An
/// offline upgrade must expect exactly this identity of the file it admits.
pub(super) fn served_identity(layout: OwnerLayout) -> Option<&'static str> {
    match layout {
        OwnerLayout::GraphShard => Some(medulla_store::redb_store::shard::SHARD_PHYSICAL_STORE),
        #[cfg(feature = "query")]
        OwnerLayout::Sql => Some(SQL_PHYSICAL_STORE),
        _ => DURABLE_STORES
            .iter()
            .filter_map(|store| served_authority(store.file_name))
            .find(|(_, declared)| *declared == layout)
            .map(|(identity, _)| identity),
    }
}

/// The physical identity the server opens `store` under as a `layout` store.
/// A semantic index tenant file's identity names the file itself.
pub(super) fn store_identity(store: &StoreFile, layout: OwnerLayout) -> Option<String> {
    if layout == OwnerLayout::SemanticIndex {
        let file_name = store.path.file_name()?.to_str()?;
        return Some(format!("{SEMANTIC_TENANT_PHYSICAL_PREFIX}:{file_name}"));
    }
    let nested = NESTED_STORES
        .iter()
        .find(|nested| store.name == nested.path)
        .and_then(|nested| nested.served)
        .map(|(_, identity)| identity);
    nested
        .or_else(|| served_identity(layout))
        .map(str::to_string)
}

/// Every tenant semantic index owner file, by file name.
fn semantic_index_files(data_dir: &Path) -> Result<Vec<StoreFile>, String> {
    let directory = data_dir.join(SEMANTIC_INDEX_DIR);
    let entries = match std::fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("read semantic index directory failed: {error}")),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|error| format!("read semantic index entry failed: {error}"))?
            .path();
        let is_tenant_file = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("semantic_tenant-") && name.ends_with(".redb"));
        if is_regular_file(&path) && is_tenant_file {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths
        .into_iter()
        .map(|path| StoreFile::new(data_dir, path, Some(OwnerLayout::SemanticIndex)))
        .collect())
}

fn is_regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
}

fn shard_files(data_dir: &Path) -> Result<Vec<StoreFile>, String> {
    Ok(medulla_store::redb_layout::shards_at_start(data_dir)?
        .into_iter()
        .map(|path| StoreFile::new(data_dir, path, Some(OwnerLayout::GraphShard)))
        .collect())
}

fn named_files(data_dir: &Path) -> Vec<StoreFile> {
    DURABLE_STORES
        .iter()
        .filter(|store| !matches!(store.scope, BackupScope::Retired(_)))
        .map(|store| (store.file_name, data_dir.join(store.file_name)))
        .filter(|(_, path)| is_regular_file(path))
        .map(|(file_name, path)| {
            let served = served_authority(file_name).map(|(_, layout)| layout);
            StoreFile::new(data_dir, path, served)
        })
        .collect()
}

fn nested_files(data_dir: &Path) -> impl Iterator<Item = StoreFile> + '_ {
    NESTED_STORES
        .iter()
        .map(|nested| (data_dir.join(nested.path), nested.served))
        .filter(|(path, _)| is_regular_file(path))
        .map(|(path, served)| StoreFile::new(data_dir, path, served.map(|(layout, _)| layout)))
}

#[cfg(feature = "query")]
fn sql_catalog_files(data_dir: &Path) -> Result<Vec<StoreFile>, String> {
    let directory = data_dir.join(medulla_storage_schema::sql_names::SQL_CATALOG_DIR);
    let entries = match std::fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("read SQL catalog directory failed: {error}")),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|error| format!("read SQL catalog entry failed: {error}"))?
            .path();
        if is_regular_file(&path) && path.extension().is_some_and(|kind| kind == "redb") {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths
        .into_iter()
        .map(|path| StoreFile::new(data_dir, path, Some(OwnerLayout::Sql)))
        .collect())
}

#[cfg(not(feature = "query"))]
fn sql_catalog_files(_data_dir: &Path) -> Result<Vec<StoreFile>, String> {
    Ok(Vec::new())
}
