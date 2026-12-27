//! What the engine does when `catalog.redb` can not say where a moved graph lies.
//!
//! A graph that an online move placed off its hash shard is found through its row in
//! `catalog.redb` alone. Without that row the hash names a shard that does not hold the
//! graph, and the graph reads as empty. The engine therefore refuses to start
//! ([`open_for_start`]), and the refusal names the command that writes the catalog again
//! from the shard files ([`plan`], [`replace_catalog`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use medulla_storage_recovery::physical::read_only::open_read_only;
use medulla_store::redb_layout::discover_indexed_shards;
use medulla_store::redb_store::segments::each_node_of_file;
use medulla_store::redb_store::store_types::GRAPH_META;
use redb::{ReadableDatabase, ReadableTable};

use crate::shard_layout::shard_index;
use crate::tenant_catalog::TenantCatalog;

/// The durable tenant catalog, in the data directory.
pub const CATALOG_FILE: &str = "catalog.redb";

/// The command a refused start names. Without `--confirm` it only shows its plan.
pub const CATALOG_REBUILD_COMMAND: &str = "medulla-server store-upgrade catalog-rebuild <data-dir>";

/// Every graph of a data directory with the shards whose `graph_meta` lists it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GraphPlaces(BTreeMap<String, Vec<u32>>);

impl GraphPlaces {
    /// Add the graphs that `graph_meta` of `shard` lists.
    pub fn add_shard(
        &mut self,
        shard: u32,
        graph_meta: &impl ReadableTable<&'static str, &'static [u8]>,
    ) -> Result<(), String> {
        for row in graph_meta.iter().map_err(|error| error.to_string())? {
            let (graph, _) = row.map_err(|error| error.to_string())?;
            self.0
                .entry(graph.value().to_string())
                .or_default()
                .push(shard);
        }
        Ok(())
    }

    /// The graphs with rows on a shard that the hash of their name does not give.
    fn moved(&self, shards: usize) -> impl Iterator<Item = (&String, &Vec<u32>)> {
        self.0.iter().filter(move |(graph, places)| {
            places
                .iter()
                .any(|place| *place as usize != shard_index(graph, shards))
        })
    }
}

/// Open the catalog of a starting engine, or refuse the start. `wanted` attaches a new,
/// empty catalog where none is needed yet. `Ok(None)` routes every graph by its hash.
pub fn open_for_start(
    data_dir: &Path,
    wanted: bool,
    places: &GraphPlaces,
    shards: usize,
) -> Result<Option<TenantCatalog>, String> {
    let path = data_dir.join(CATALOG_FILE);
    let moved = places.moved(shards).count();
    let refused = |reason: String| {
        Err(format!(
            "TENANT_CATALOG_UNUSABLE: {} {reason}. It names the shard of every moved graph; \
             without it such a graph would read as empty, so the engine does not start. No data \
             was changed. Copy the stopped data directory, then see what a rebuild would write: {}",
            path.display(),
            CATALOG_REBUILD_COMMAND.replace("<data-dir>", &data_dir.display().to_string())
        ))
    };
    if !is_accessible(&path)? {
        return match (moved, wanted) {
            (0, false) => Ok(None),
            (0, true) => open_catalog(data_dir).map(Some),
            _ => refused(format!("is missing, but {moved} graph(s) were moved")),
        };
    }
    match open_catalog(data_dir) {
        Ok(catalog) if catalog.is_empty() && moved > 0 => refused(format!(
            "holds no placement, but {moved} graph(s) were moved"
        )),
        Ok(catalog) => Ok(Some(catalog)),
        Err(error) => refused(format!("can not be opened ({error})")),
    }
}

fn open_catalog(data_dir: &Path) -> Result<TenantCatalog, String> {
    TenantCatalog::open(&data_dir.to_string_lossy())
}

/// Whether the catalog file exists. A file that this process may not open, or that another
/// process holds, is an error of its own: it says nothing about what the file contains.
fn is_accessible(path: &Path) -> Result<bool, String> {
    let file = match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(format!(
                "TENANT_CATALOG_NOT_ACCESSIBLE: this process can not open {} for reading and \
                 writing: {error}. Correct the owner or the access rights of the file and start \
                 again. Do not rebuild it",
                path.display()
            ))
        }
    };
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(std::fs::TryLockError::WouldBlock) => Err(format!(
            "TENANT_CATALOG_IN_USE: another process holds {}. Stop that process and start again. \
             Do not rebuild the file",
            path.display()
        )),
        Err(std::fs::TryLockError::Error(error)) => {
            Err(format!("can not lock {}: {error}", path.display()))
        }
    }
}

/// The placements a rebuild writes, read from the shard files of a stopped engine.
#[derive(Debug, PartialEq, Eq)]
pub struct RebuildPlan {
    /// Every graph the catalog has to name, with its shard.
    pub placements: Vec<(String, u32)>,
    places: GraphPlaces,
    shards: usize,
}

/// Read where every graph lies. No file is written. `chosen` decides a graph that lies on
/// more than one shard, which an interrupted move leaves; without a choice it is an error
/// that names each copy.
pub fn plan(data_dir: &Path, chosen: &[(String, u32)]) -> Result<RebuildPlan, String> {
    let files = discover_indexed_shards(data_dir)?;
    let mut places = GraphPlaces::default();
    for (shard, file) in files.iter().enumerate() {
        read_shard(file, |read| {
            let graph_meta = read
                .open_table(GRAPH_META)
                .map_err(|error| error.to_string())?;
            places.add_shard(shard as u32, &graph_meta)
        })?;
    }
    for (graph, shard) in chosen {
        let copies = places.0.get(graph).map_or(&[][..], Vec::as_slice);
        if copies.len() < 2 || !copies.contains(shard) {
            return Err(format!(
                "graph {graph} has no choice of shard {shard}: it lies on {copies:?}"
            ));
        }
    }
    let mut placements = Vec::new();
    let mut undecided = Vec::new();
    for (graph, copies) in places.moved(files.len()) {
        let choice = chosen.iter().find(|(name, _)| name == graph);
        match (copies.as_slice(), choice) {
            (_, Some((_, shard))) | ([shard], None) => placements.push((graph.clone(), *shard)),
            _ => undecided.push(describe_copies(&files, graph, copies)?),
        }
    }
    if !undecided.is_empty() {
        return Err(format!(
            "TENANT_CATALOG_AMBIGUOUS: the shard files do not say which copy is current; choose \
             one with --graph-on <graph>=<shard>. The other copy stays in its file, unused: {}",
            undecided.join("; ")
        ));
    }
    Ok(RebuildPlan {
        placements,
        places,
        shards: files.len(),
    })
}

/// Run `read` on one shard file, which is opened read-only.
fn read_shard<T>(
    file: &Path,
    read: impl FnOnce(&redb::ReadTransaction) -> Result<T, String>,
) -> Result<T, String> {
    open_read_only(file, None)
        .and_then(|store| {
            let transaction = store
                .database()
                .begin_read()
                .map_err(|error| error.to_string())?;
            read(&transaction)
        })
        .map_err(|error| format!("read {}: {error}", file.display()))
}

fn describe_copies(files: &[PathBuf], graph: &str, copies: &[u32]) -> Result<String, String> {
    let cipher = crate::store_copy_upgrade::store_cipher()?;
    let mut described = Vec::with_capacity(copies.len());
    for copy in copies {
        let nodes = read_shard(&files[*copy as usize], |read| {
            let mut nodes = 0_u64;
            let counted = each_node_of_file(read, graph, cipher.as_crypto(), |_, _| {
                nodes += 1;
                Ok(())
            });
            Ok(counted.map_or_else(
                |error| format!("nodes that can not be counted ({error})"),
                |()| format!("{nodes} node(s)"),
            ))
        })?;
        described.push(format!("shard {copy} with {nodes}"));
    }
    Ok(format!("{graph} on {}", described.join(" and ")))
}

/// Whether the engine can start with the catalog as it is, so nothing has to be rebuilt.
pub fn is_usable(data_dir: &Path, plan: &RebuildPlan) -> Result<bool, String> {
    let exists = is_accessible(&data_dir.join(CATALOG_FILE))?;
    Ok(exists && open_for_start(data_dir, false, &plan.places, plan.shards).is_ok())
}

/// Move the present catalog aside and write `plan` to a new one, in one commit. A run that
/// stops in between leaves no catalog or an empty one, which the next start refuses. Returns
/// the name the old file has now.
pub fn replace_catalog(data_dir: &Path, plan: &RebuildPlan) -> Result<Option<PathBuf>, String> {
    let path = data_dir.join(CATALOG_FILE);
    let aside = if path.exists() {
        let aside = (1..)
            .map(|number| data_dir.join(format!("{CATALOG_FILE}.unusable-{number}")))
            .find(|candidate| !candidate.exists())
            .ok_or_else(|| "no free name for the old catalog".to_string())?;
        std::fs::rename(&path, &aside).map_err(|error| error.to_string())?;
        Some(aside)
    } else {
        None
    };
    match std::fs::remove_file(data_dir.join(format!("{CATALOG_FILE}.clean"))) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.to_string()),
        _ => {}
    }
    open_catalog(data_dir)?.assign_all(&plan.placements)?;
    medulla_direct_state::durable_directory::sync_directory(data_dir)
        .map_err(|error| error.to_string())?;

    let written = open_catalog(data_dir)?;
    for (graph, copies) in &plan.places.0 {
        let shard = written.resolve_shard(graph, plan.shards) as u32;
        if !copies.contains(&shard) {
            return Err(format!(
                "the new catalog points graph {graph} to shard {shard}, but it lies on {copies:?}"
            ));
        }
    }
    Ok(aside)
}
