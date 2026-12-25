//! The canonical registry of every durable redb store the engine opens directly under
//! a persist dir, and each store's BACKUP SCOPE (CONCEPT:MEDULLA-KG.sharding.reshard-on-restore).
//!
//! ## Why this exists
//!
//! `RedbBackend::backup` can only snapshot
//! stores it holds a live `redb::Database` handle for — redb takes an exclusive per-file
//! lock, so a second in-process open of a sibling store is impossible. Before this module
//! the bundle therefore held ONLY the graph shards plus `admin-mutations.redb`, and the
//! manifest said nothing about that scope. A restore came up with **no RBAC/identity
//! state at all**, silently, from a bundle that looked complete.
//!
//! The fix has two halves:
//!
//! 1. Stores that a backup CAN reach are bundled. Some are owned by `RedbBackend`
//!    itself (`node_info.redb`, `catalog.redb`); the rest are handed in by the caller
//!    as [`BundledStoreSource`]s (`rbac.redb` from the isolation layer, `kv.redb` from
//!    the server state). Each is copied verbatim, digested into the manifest, and
//!    restored back into the persist dir.
//! 2. Every store is declared in the manifest's `stores` map with its state; one that is not
//!    bundled is declared WITH ITS REASON, also in the `excluded_stores` map. A bundle that documents its own scope cannot
//!    silently mislead an operator into trusting a restore it cannot perform.
//!
//! ## Keeping the registry honest
//!
//! [`DURABLE_STORES`] is the single list. `backup.rs`'s `registry_covers_every_redb_store`
//! test scans this crate's `src/` **and every workspace crate under `crates/`** (both live
//! under this package's `CARGO_MANIFEST_DIR`, the workspace root) for `*.redb` filename
//! literals and fails if any is unclassified, so a NEW durable store — wherever in the
//! workspace it is opened — cannot be silently forgotten by a future change.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use medulla_plan::modality::PlanModality;
use medulla_protocol_types_result_contract::storage_wire::{StoreEntry, StoreState};

#[cfg(feature = "security")]
use medulla_server_api::api::persistence::BundledStoreSource;

/// Operator-facing identity of the ONE physical `admin-mutations.redb` owner file.
pub const ADMIN_MUTATIONS_STORE: &str = "epistemic-graph:admin-mutations";

/// Operator-facing identity of the ONE physical `node_info.redb` owner file.
pub const NODE_INFO_PHYSICAL_STORE: &str = "epistemic-graph:node-info";

/// Whether a durable store is captured by the online backup bundle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupScope {
    /// Copied verbatim into the bundle and restored into the persist dir.
    Bundled,
    /// Not copied: the engine builds it again, or starts it anew, from what the bundle holds.
    /// Nothing a person made is lost.
    Derived(&'static str),
    /// Not copied although it holds original records. The manifest, the backup and the restore
    /// name it with this reason whenever the engine has the file.
    Missing(&'static str),
    /// A file a persist dir may still contain, but that no current build opens.
    /// Not captured and not a gap — recorded so the coverage test stays exhaustive.
    Retired(&'static str),
}

/// One durable store the engine can open directly under a persist dir.
#[derive(Debug, Clone, Copy)]
pub struct DurableStore {
    /// Bundle-local / persist-dir-local file name. Never a host path.
    pub file_name: &'static str,
    /// Whether the online backup bundles this store, and why not when it does not.
    pub scope: BackupScope,
}

/// Stable physical identity of the Agent Library store, used by staged backup adoption.
pub const AGENT_LIBRARY_PHYSICAL_STORE: &str = "epistemic-graph:agent-library";

const fn bundled(file_name: &'static str) -> DurableStore {
    DurableStore {
        file_name,
        scope: BackupScope::Bundled,
    }
}

const fn derived(file_name: &'static str, reason: &'static str) -> DurableStore {
    DurableStore {
        file_name,
        scope: BackupScope::Derived(reason),
    }
}

const fn missing(file_name: &'static str, reason: &'static str) -> DurableStore {
    DurableStore {
        file_name,
        scope: BackupScope::Missing(reason),
    }
}

const fn retired(file_name: &'static str, reason: &'static str) -> DurableStore {
    DurableStore {
        file_name,
        scope: BackupScope::Retired(reason),
    }
}

/// Every durable store the engine opens directly under a persist dir.
///
/// The authoritative graph shards (`graph-<n>.redb`) are NOT listed here: they are
/// discovered by index (`redb_layout::discover_current_shards`) and are always bundled.
pub const DURABLE_STORES: &[DurableStore] = &[
    // ── bundled ─────────────────────────────────────────────────────────────────
    bundled("admin-mutations.redb"),
    bundled("catalog.redb"),
    bundled("kv.redb"),
    bundled("node_info.redb"),
    bundled("agent_library.redb"),
    bundled("branch_registry.redb"),
    bundled("rbac.redb"),
    bundled("blob.redb"),
    bundled("series.redb"),
    bundled("statecharts.redb"),
    bundled("scheduler_config.redb"),
    // ── original records a bundle does not hold ─────────────────────────────────
    missing(
        "jobs.redb",
        "the analytics jobs and their queue; a job that was queued or running has to be \
         submitted again",
    ),
    missing(
        "sql_tables.redb",
        "the SQL tables of the embedded mode; a served engine keeps its SQL tables in \
         `sql-catalog/`, which a bundle holds",
    ),
    // ── built again or started anew by the engine ───────────────────────────────
    derived(
        "request-replay.redb",
        "the guard against repeated requests; its entries expire with the request window",
    ),
    derived(
        "observe_startup.redb",
        "the startup reports of earlier processes; the restored engine starts a new history",
    ),
    derived(
        "graph_source_bindings.redb",
        "the registry of the semantic indexes that are built from graphs; it fills again as \
         each index is used",
    ),
    derived(
        "doc_state.redb",
        "the processing state of documents; the build job computes it from their content",
    ),
    derived(
        "cluster_hierarchy.redb",
        "the cluster hierarchy of the graph view; the next refresh computes it from the graph",
    ),
    derived(
        "cold.redb",
        "the cold tier; the engine fills it from the graph shards",
    ),
    derived(
        "viz_provenance.redb",
        "the provenance of the graph view; the engine builds it from the graph shards",
    ),
    derived(
        "path_index.redb",
        "the path index; the engine builds it from the graph shards",
    ),
    // ── retired / never opened by a current build ───────────────────────────────
    retired(
        "graph.redb",
        "retired unindexed K=1 shard filename; only the offline migrator consumes it",
    ),
    retired(
        "rdf_quads.redb",
        "removed with the opt-in `rdf-redb` quad table; no current build opens it, so a \
         persist dir holding one carries an orphan from an earlier engine version",
    ),
];

/// A store file that a service opens in a subdirectory of the persist dir.
#[derive(Debug, Clone, Copy)]
pub struct NestedStore {
    /// The path below the persist dir.
    pub path: &'static str,
    /// Whether a backup holds it, and why not when it does not.
    pub scope: BackupScope,
    /// The layout and physical identity, for a store kind that has offline upgrades.
    pub served: Option<(medulla_storage::OwnerLayout, &'static str)>,
}

/// The physical identity of a blob store file.
const BLOB_PHYSICAL_STORE: &str = "epistemic-graph:blob";
/// The physical identity of the index of the S3 service.
const S3_INDEX_PHYSICAL_STORE: &str = "epistemic-graph:s3-index";

/// Every store that a service opens in a subdirectory. With [`DURABLE_STORES`], the graph shards,
/// the SQL catalog and the semantic index files this is every store file a data directory can
/// hold; the store upgrade commands and a backup refuse any other one by its name.
pub const NESTED_STORES: &[NestedStore] = &[
    NestedStore {
        path: "obs/series.redb",
        scope: BackupScope::Missing(
            "the metrics of the observability service; the restored engine starts without them",
        ),
        served: None,
    },
    NestedStore {
        path: "obs/blob/blob.redb",
        scope: BackupScope::Missing(
            "the log segments of the observability service; the restored engine starts without them",
        ),
        served: None,
    },
    NestedStore {
        path: "s3-index/kv.redb",
        scope: BackupScope::Bundled,
        served: Some((medulla_storage::OwnerLayout::Kv, S3_INDEX_PHYSICAL_STORE)),
    },
    NestedStore {
        path: "s3-blob/blob.redb",
        scope: BackupScope::Bundled,
        served: None,
    },
];

/// The name under which a manifest names the content of files that lies outside the engine.
pub const FILE_CONTENT: &str = "blob.redb/content";

/// The directory of the semantic index files. The engine builds them from the graphs.
pub const SEMANTIC_INDEX_DIR: &str = "semantic-index";
const SEMANTIC_INDEX_REASON: &str =
    "the semantic indexes; the engine builds them from the graphs again";

/// The kernel owner authority of one bundled store: the exact
/// `PhysicalStoreIdentity` name its owner opens the file under, and the
/// `OwnerLayout` that owner declares.
///
/// A restore copies a bundled file, which always allocates a NEW inode, so the
/// copy's `StoreIncarnation` can never match the one the bundle was stamped
/// with and an ordinary open fails closed
/// (SEC-FINDING-V1-INCARNATION-BREAKS-RESTORE-20260903). Staged adoption is the
/// kernel's explicit substitution path, and it requires the caller to DECLARE
/// what it expects the file to be — `medulla_storage` no longer infers it. This
/// registry already owns the bundled file-name list, so the declaration belongs
/// here rather than being re-derived at the restore site.
///
/// `rbac.redb`'s identity string is `medulla-core`'s (`RBAC_PHYSICAL_STORE`, a
/// private const in `crates/medulla-core/src/rbac_persist.rs`); it is restated here
/// because that crate exports no accessor for it. The guard against the two
/// drifting is `backup.rs`'s `backup_restore_carries_non_shard_durable_stores`,
/// which reopens the restored `rbac.redb` through `RbacStore::open` — a
/// mismatched identity fails that adoption closed.
pub fn bundled_store_authority(
    file_name: &str,
) -> Option<(&'static str, medulla_storage::OwnerLayout)> {
    if medulla_storage_schema::sql_names::is_sql_catalog_file(file_name) {
        return Some((
            medulla_storage_schema::sql_names::SQL_PHYSICAL_STORE,
            medulla_storage::OwnerLayout::Sql,
        ));
    }
    match file_name {
        "admin-mutations.redb" => Some((
            ADMIN_MUTATIONS_STORE,
            medulla_storage::OwnerLayout::LedgerOnly,
        )),
        "catalog.redb" => Some((
            crate::tenant_catalog::CATALOG_PHYSICAL_STORE,
            medulla_storage::OwnerLayout::TenantCatalog,
        )),
        #[cfg(feature = "kv")]
        "kv.redb" => Some((
            medulla_server_blob::kv::KV_PHYSICAL_STORE,
            medulla_storage::OwnerLayout::Kv,
        )),
        "node_info.redb" => Some((
            NODE_INFO_PHYSICAL_STORE,
            medulla_storage::OwnerLayout::NodeInfo,
        )),
        "agent_library.redb" => Some((
            AGENT_LIBRARY_PHYSICAL_STORE,
            medulla_storage::OwnerLayout::AgentLibrary,
        )),
        #[cfg(feature = "redb")]
        "branch_registry.redb" => Some((
            medulla_persistence_auxiliary_stores::branch_registry_store::BRANCH_REGISTRY_PHYSICAL_STORE,
            medulla_storage::OwnerLayout::BranchRegistry,
        )),
        "rbac.redb" => Some((
            "eg-core:rbac-security-control",
            medulla_storage::OwnerLayout::Rbac,
        )),
        "blob.redb" | "s3-blob/blob.redb" => {
            Some((BLOB_PHYSICAL_STORE, medulla_storage::OwnerLayout::Blob))
        }
        "s3-index/kv.redb" => Some((S3_INDEX_PHYSICAL_STORE, medulla_storage::OwnerLayout::Kv)),
        "series.redb" => Some((
            "eg-tsdb:series-store",
            medulla_storage::OwnerLayout::TimeSeries,
        )),
        "statecharts.redb" => Some((
            "eg-statechart:statechart-instances",
            medulla_storage::OwnerLayout::Statechart,
        )),
        "scheduler_config.redb" => Some((
            "epistemic-graph:scheduler-config",
            medulla_storage::OwnerLayout::SchedulerConfig,
        )),
        _ => None,
    }
}

/// Where one [`PlanModality`]'s committed data is authoritative
/// (MEDULLA-FEDERATED-QUERY-R721.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalityAuthority {
    /// The tenant graph shards (`graph-<n>.redb`, discovered by index and always
    /// bundled). Graph facts and RDF statements are committed here, and the vector
    /// modality is the embedding projection the committed stream feeds.
    GraphShards,
    /// One store registered in [`DURABLE_STORES`], by file name.
    Store(&'static str),
}

/// The one authority for each plan modality. The match is exhaustive, so a new
/// `PlanModality` variant fails to compile until it names its store.
pub fn modality_authority(modality: PlanModality) -> ModalityAuthority {
    match modality {
        PlanModality::Graph | PlanModality::Rdf | PlanModality::Vector => {
            ModalityAuthority::GraphShards
        }
        PlanModality::Sql => ModalityAuthority::Store("sql_tables.redb"),
        PlanModality::TimeSeries => ModalityAuthority::Store("series.redb"),
        PlanModality::KeyValue => ModalityAuthority::Store("kv.redb"),
        PlanModality::Blob => ModalityAuthority::Store("blob.redb"),
    }
}

/// Check that every plan modality names one authority: a named store is registered in
/// [`DURABLE_STORES`], is not a retired file, and no two modalities share a store
/// (MEDULLA-FEDERATED-QUERY-R721.2). Server composition runs this at bootstrap.
pub fn verify_modality_authority() -> Result<(), String> {
    let mut owners: BTreeMap<&'static str, &'static str> = BTreeMap::new();
    for modality in PlanModality::ALL {
        let ModalityAuthority::Store(file) = modality_authority(modality) else {
            continue;
        };
        let entry = lookup(file).ok_or_else(|| {
            format!(
                "MODALITY_STORE_UNREGISTERED: {} maps to unregistered store {file}",
                modality.name()
            )
        })?;
        if matches!(entry.scope, BackupScope::Retired(_)) {
            return Err(format!(
                "MODALITY_STORE_RETIRED: {} maps to retired store {file}",
                modality.name()
            ));
        }
        if let Some(other) = owners.insert(file, modality.name()) {
            return Err(format!(
                "MODALITY_STORE_SHARED: {other} and {} share store {file}",
                modality.name()
            ));
        }
    }
    Ok(())
}

/// The registry entry for `file_name`, or `None` when it is not a known durable store.
pub fn lookup(file_name: &str) -> Option<&'static DurableStore> {
    DURABLE_STORES
        .iter()
        .find(|store| store.file_name == file_name)
}

/// Whether a bundle carries `name`: a registered [`BackupScope::Bundled`] store, or one of
/// the served SQL catalog files. Those are one file pair per tenant, so they are admitted by
/// the form of their name and not listed one by one.
pub fn is_bundled(name: &str) -> bool {
    medulla_storage_schema::sql_names::is_sql_catalog_file(name)
        || scope_of(name) == Some(BackupScope::Bundled)
}

/// The scope of a registered store, by its path below the persist dir.
fn scope_of(name: &str) -> Option<BackupScope> {
    registered()
        .find(|(path, _)| *path == name)
        .map(|(_, scope)| scope)
}

/// Every registered store that a current build opens, by its path below the persist dir.
fn registered() -> impl Iterator<Item = (&'static str, BackupScope)> {
    DURABLE_STORES
        .iter()
        .map(|store| (store.file_name, store.scope))
        .chain(NESTED_STORES.iter().map(|store| (store.path, store.scope)))
        .filter(|(_, scope)| !matches!(scope, BackupScope::Retired(_)))
}

/// The durable engine store a record class names (MEDULLA-ENGINE-PARITY-R019.2): the
/// class is a registered store's file name (`rbac.redb`), the file name without its
/// `.redb` extension (`rbac`), or the Agent Library physical store. Engine records of
/// these classes live only in the engine, so a write-back may never target one.
pub fn engine_record_class(class: &str) -> Option<&'static DurableStore> {
    let class = class.trim();
    if class == AGENT_LIBRARY_PHYSICAL_STORE {
        return DURABLE_STORES
            .iter()
            .find(|store| store.file_name == "agent_library.redb");
    }
    DURABLE_STORES.iter().find(|store| {
        store.file_name == class || store.file_name.strip_suffix(".redb") == Some(class)
    })
}

/// Every `*.redb` file below `data_dir` that a release may open, without the ones below `skipped`.
pub fn store_files_below(
    data_dir: &Path,
    skipped: Option<&Path>,
) -> Result<BTreeSet<PathBuf>, String> {
    let mut found = BTreeSet::new();
    let mut directories = vec![data_dir.to_path_buf()];
    while let Some(directory) = directories.pop() {
        let failed =
            |error: std::io::Error| format!("read {} failed: {error}", directory.display());
        for entry in std::fs::read_dir(&directory).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let kind = entry.file_type().map_err(failed)?;
            // A staging directory begins with a dot.
            if kind.is_dir() && !name.starts_with('.') && skipped != Some(entry.path().as_path()) {
                directories.push(entry.path());
            } else if kind.is_file() && name.ends_with(".redb") && !is_retired(&name) {
                found.insert(entry.path());
            }
        }
    }
    Ok(found)
}

/// A file that no current release opens.
fn is_retired(file_name: &str) -> bool {
    lookup(file_name).is_some_and(|store| matches!(store.scope, BackupScope::Retired(_)))
}

/// The store files a data directory holds when its backup starts, by their path below it, without
/// the graph shards (MEDULLA-DURABLE-KERNEL-R862.18). A file that this version does not know
/// refuses the backup by its name: a bundle never leaves out a store in silence.
pub fn stores_present(data_dir: &Path, skipped: Option<&Path>) -> Result<BTreeSet<String>, String> {
    let shards = medulla_store::redb_layout::discover_indexed_shards(data_dir)?;
    let mut present = BTreeSet::new();
    let mut unknown = Vec::new();
    for path in store_files_below(data_dir, skipped)? {
        if shards.contains(&path) {
            continue;
        }
        let name = path
            .strip_prefix(data_dir)
            .map_err(|error| error.to_string())?
            .to_str()
            .ok_or("a store file has a name that is not UTF-8")?
            .to_string();
        if !is_bundled(&name)
            && scope_of(&name).is_none()
            && !name.starts_with(&format!("{SEMANTIC_INDEX_DIR}/"))
        {
            unknown.push(name.clone());
        }
        present.insert(name);
    }
    if unknown.is_empty() {
        return Ok(present);
    }
    Err(format!(
        "STORE_FILE_UNKNOWN: this version does not know the store {}, so a bundle would leave it \
         out; move the file out of the data directory if no service uses it",
        unknown.join(", ")
    ))
}

fn entry(state: StoreState, reason: Option<&str>) -> StoreEntry {
    StoreEntry {
        state,
        reason: reason.map(str::to_string),
        rows: None,
        reference: None,
        digest: None,
    }
}

/// The state of every store in a bundle (MEDULLA-DURABLE-KERNEL-R862.18): `present` are the files
/// the engine had when the backup started, `contained` the copied ones with their rows.
pub fn store_states(
    present: &BTreeSet<String>,
    contained: &BTreeMap<String, u64>,
) -> Result<BTreeMap<String, StoreEntry>, String> {
    let mut states = BTreeMap::new();
    for (name, rows) in contained {
        let mut held = entry(StoreState::Contained, None);
        held.rows = Some(*rows);
        states.insert(name.clone(), held);
    }
    for (name, scope) in registered() {
        if contained.contains_key(name) {
            continue;
        }
        let state = match scope {
            _ if !present.contains(name) => entry(StoreState::Empty, None),
            BackupScope::Derived(reason) => entry(StoreState::Derived, Some(reason)),
            BackupScope::Missing(reason) => entry(StoreState::Missing, Some(reason)),
            BackupScope::Bundled | BackupScope::Retired(_) => {
                return Err(format!("the backup did not copy the store {name}"));
            }
        };
        states.insert(name.to_string(), state);
    }
    if let Some(name) = present
        .iter()
        .find(|name| is_bundled(name) && !contained.contains_key(*name))
    {
        return Err(format!("the backup did not copy the store {name}"));
    }
    let index = match present
        .iter()
        .any(|name| name.starts_with(&format!("{SEMANTIC_INDEX_DIR}/")))
    {
        true => entry(StoreState::Derived, Some(SEMANTIC_INDEX_REASON)),
        false => entry(StoreState::Empty, None),
    };
    states.insert(format!("{SEMANTIC_INDEX_DIR}/"), index);
    Ok(states)
}

/// The states of a bundle in the form that names no states. What it left out by its own list is
/// derived where this version derives it, and missing otherwise.
pub fn states_of_older_bundle(
    contained: &BTreeMap<String, u64>,
    excluded: &BTreeMap<String, String>,
) -> BTreeMap<String, StoreEntry> {
    let held = contained.iter().map(|(name, rows)| {
        let mut held = entry(StoreState::Contained, None);
        held.rows = Some(*rows);
        (name.clone(), held)
    });
    let absent = registered()
        .filter(|(name, _)| !contained.contains_key(*name) && *name != ADMIN_MUTATIONS)
        .map(|(name, scope)| {
            let state = match scope {
                BackupScope::Derived(reason) => entry(StoreState::Derived, Some(reason)),
                BackupScope::Missing(reason) => entry(StoreState::Missing, Some(reason)),
                BackupScope::Bundled | BackupScope::Retired(_) => entry(
                    StoreState::Missing,
                    Some(match excluded.contains_key(name) {
                        true => "the version that made the bundle did not copy this store",
                        false => "the bundle does not hold this store and does not say why",
                    }),
                ),
            };
            (name.to_string(), state)
        });
    held.chain(absent).collect()
}

/// The admin coordinator store, whose copy a manifest counts on its own.
const ADMIN_MUTATIONS: &str = "admin-mutations.redb";

/// What `states` says in sentences for a person: one for each store that is missing or lies
/// elsewhere (MEDULLA-DURABLE-KERNEL-R862.18).
pub fn store_notices(states: &BTreeMap<String, StoreEntry>) -> Vec<String> {
    states
        .iter()
        .filter_map(|(name, entry)| {
            let reason = entry.reason.as_deref().unwrap_or("no reason is recorded");
            match entry.state {
                StoreState::Missing => Some(format!("Not in the bundle: {name}: {reason}.")),
                StoreState::Foreign => Some(format!(
                    "Not in the bundle: {name}: {reason}: {}.",
                    entry.reference.as_deref().unwrap_or("unknown place")
                )),
                StoreState::Contained | StoreState::Derived | StoreState::Empty => None,
            }
        })
        .collect()
}

/// Adapter that presents the isolation layer's durable RBAC/identity store as a
/// [`BundledStoreSource`].
///
/// `rbac.redb` is the omission that made a restore dangerous rather than merely
/// incomplete: the bundle carried graph shards and coordinator receipts but NO roles,
/// grants or registered identities, so a restored engine came up default-deny with an
/// already-`Consumed` bootstrap — unrecoverable through the normal admission path.
#[cfg(feature = "security")]
pub struct RbacBundledStore(
    /// The isolation layer's live RBAC/identity store.
    pub std::sync::Arc<dyn medulla_isolation::rbac_persist::RbacPolicyStore>,
);

#[cfg(feature = "security")]
impl BundledStoreSource for RbacBundledStore {
    fn file_name(&self) -> &'static str {
        "rbac.redb"
    }

    fn copy_into(&self, destination: &Path) -> Result<u64, String> {
        self.0
            .backup_into(destination)
            .unwrap_or_else(|| Err("RBAC store is in-memory; nothing to bundle".to_string()))
    }

    fn is_durable(&self) -> bool {
        self.0.has_durable_file()
    }
}

/// Unit tests for this module.
#[cfg(test)]
pub mod tests {
    use super::*;

    // Foundation of MEDULLA-ENGINE-PARITY-R019.2 (the row's served L4 test is not yet written).
    #[test]
    fn record_class_names_a_durable_store_by_file_or_stem() {
        for store in DURABLE_STORES {
            assert_eq!(
                engine_record_class(store.file_name).map(|s| s.file_name),
                Some(store.file_name)
            );
            let stem = store.file_name.trim_end_matches(".redb");
            assert_eq!(
                engine_record_class(stem).map(|s| s.file_name),
                Some(store.file_name)
            );
        }
        assert!(engine_record_class(AGENT_LIBRARY_PHYSICAL_STORE).is_some());
        assert!(engine_record_class("tickets").is_none());
    }

    /// Every bundled store must declare the kernel authority a restore adopts it
    /// under. A new bundled file with no entry would be copied and then silently
    /// left un-adopted, which is the failure `bundled_store_authority`'s `None`
    /// arm exists to make impossible.
    #[test]
    fn every_bundled_store_declares_its_restore_authority() {
        for store in DURABLE_STORES
            .iter()
            .filter(|store| store.scope == BackupScope::Bundled)
        {
            assert!(
                bundled_store_authority(store.file_name).is_some(),
                "bundled store {} declares no restore authority",
                store.file_name
            );
        }
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R026.3.2
    #[test]
    fn a_bundle_admits_sql_catalog_files_by_their_exact_form() {
        let digest = "0a".repeat(32);
        for name in ["tables", "acl"] {
            let file = format!("sql-catalog/{digest}.{name}.redb");
            assert!(is_bundled(&file), "{file}");
            assert!(bundled_store_authority(&file).is_some(), "{file}");
        }
        for name in [
            format!("sql-catalog/{digest}.tables.redb.clean"),
            format!("sql-catalog/../{digest}.tables.redb"),
            format!("sql-catalog/{digest}./x.redb"),
            format!("{digest}.tables.redb"),
            "sql-catalog/short.tables.redb".to_string(),
            "jobs.redb".to_string(),
        ] {
            assert!(!is_bundled(&name), "{name}");
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R721.2
    /// MEDULLA-FEDERATED-QUERY-R721.2: every plan modality names one authority; a named
    /// store is registered in `DURABLE_STORES` and is not a retired file, and no two
    /// modalities share a store.
    #[test]
    fn each_plan_modality_maps_to_one_store() {
        verify_modality_authority().expect("every plan modality has one registered store");
        let stores: Vec<&str> = PlanModality::ALL
            .iter()
            .filter_map(|m| match modality_authority(*m) {
                ModalityAuthority::Store(file) => Some(file),
                ModalityAuthority::GraphShards => None,
            })
            .collect();
        assert!(
            !stores.is_empty(),
            "the non-graph modalities each own a registered store"
        );
    }

    /// `*.redb` file names that appear in this crate's sources but are NOT durable
    /// stores under a served persist dir. Every entry is a deliberate classification,
    /// so `registry_covers_every_redb_store` can treat ANY other name as an
    /// unclassified new store and fail.
    const NOT_A_PERSIST_DIR_STORE: &[(&str, &str)] = &[
        (
            "candidate.redb",
            "extension suffix of the transient semantic-tenant upgrade candidate \
             (`<tenant store>.candidate.redb`), renamed over its destination or removed",
        ),
        (
            "control-plane.redb",
            "medulla-transaction outbox lease unit-test fixture (tempdir)",
        ),
        (
            "dest.redb",
            "medulla-transaction graft destination unit-test fixture (tempdir)",
        ),
        (
            "durability-admission.redb",
            "medulla-storage physical-store durability admission unit-test fixture (tempdir)",
        ),
        (
            "loser.redb",
            "medulla-transaction competing graft loser unit-test fixture (tempdir)",
        ),
        (
            "native-current.redb",
            "medulla-transaction mixed current/scoped group unit-test fixture (tempdir)",
        ),
        (
            "nonce-only.redb",
            "medulla-transaction replay unit-test fixture (tempdir): a batch whose only difference \
             from its predecessor is a fresh attempt nonce",
        ),
        (
            "outbox-key.redb",
            "medulla-transaction replay unit-test fixture (tempdir): outbox idempotency-key reuse",
        ),
        (
            "replay-concurrent.redb",
            "medulla-transaction replay unit-test fixture (tempdir): two concurrent replays of one \
             admitted batch",
        ),
        (
            "replay-finalize.redb",
            "medulla-transaction replay unit-test fixture (tempdir): replay sealed by the commit \
             finalizer without reapplying owner rows",
        ),
        (
            "same.redb",
            "medulla-transaction same-root graft refusal unit-test fixture (tempdir)",
        ),
        (
            "scope.redb",
            "medulla-transaction graft scope-fence unit-test fixture (tempdir)",
        ),
        (
            "typed-replay.redb",
            "medulla-transaction fault/restart unit-test fixture (tempdir): a typed result survives \
             restart and replays once",
        ),
        (
            "typed-replay-missing-result.redb",
            "medulla-transaction fault/restart unit-test fixture (tempdir): replay of a typed batch \
             whose stored result is absent",
        ),
        (
            "winner.redb",
            "medulla-transaction competing graft winner unit-test fixture (tempdir)",
        ),
        (
            "native.redb",
            "storage/mutation kernel unit-test fixture (tempdir)",
        ),
        (
            "prototype.redb",
            "storage/mutation kernel unit-test fixture (tempdir): a deliberately hand-built \
             legacy-named table used to prove reject_prototype_names quarantines it",
        ),
        (
            "source.redb",
            "storage/mutation kernel unit-test fixture (tempdir): the pre-backup store in the \
             backup_derives_a_distinct_physical_root_and_rebinds_scopes round-trip test",
        ),
        (
            "backup.redb",
            "storage/mutation kernel unit-test fixture (tempdir): the backup destination in the \
             backup_derives_a_distinct_physical_root_and_rebinds_scopes round-trip test",
        ),
        ("coordinator.redb", "dispatch unit-test fixture (tempdir)"),
        ("compensation.redb", "dispatch unit-test fixture (tempdir)"),
        ("ts.redb", "medulla-tsdb unit-test fixture (tempdir)"),
        ("persist.redb", "medulla-tsdb unit-test fixture (tempdir)"),
        ("ann.redb", "medulla-ann unit-test fixture (tempdir)"),
        (
            "not-in-the-registry.redb",
            "backup.rs's negative fixture proving an unregistered store is refused",
        ),
        (
            "absent.redb",
            "medulla-storage owner-manifest layout-predecessor unit-test fixture (tempdir): a path \
             that is never created, used to prove a missing file is left to the normal open",
        ),
        (
            "copied.redb",
            "medulla-storage sql_checkpoint_upgrade unit-test fixture (tempdir): a byte-for-byte \
             copy of a wrong-owner source, used to prove the copy is refused identically",
        ),
        (
            "copy.redb",
            "medulla-storage sql_checkpoint_upgrade unit-test fixture (tempdir): the live copy in \
             opened_copy_cannot_borrow_restored_original_path_authority's path-swap proof",
        ),
        (
            "current.redb",
            "medulla-storage owner-manifest layout-predecessor unit-test fixture (tempdir): a \
             freshly created current-layout owner file, used to prove it is left to the \
             normal open",
        ),
        (
            "original.redb",
            "medulla-storage sql_checkpoint_upgrade unit-test fixture (tempdir): the renamed-aside \
             source in opened_copy_cannot_borrow_restored_original_path_authority's path-swap \
             proof",
        ),
        (
            "preview.redb",
            "medulla-storage sql_checkpoint_upgrade BoundedPreviewBackend unit-test fixture \
             (tempdir): caps I/O during preview writes",
        ),
        (
            "replacement.redb",
            "medulla-storage sql_checkpoint_upgrade unit-test fixture (tempdir): a swapped-in copy \
             used to prove a replaced inode is refused before creating a checkpoint",
        ),
        (
            "sql.redb",
            "medulla-storage sql_checkpoint_upgrade unit-test fixture (tempdir), and the same \
             tempdir-local name reused by medulla-query's source_batch table-store test fixture \
             (crates/medulla-query/src/tables/store/source_batch/tests/support.rs)",
        ),
        (
            "changed-after-inspection.redb",
            "medulla-storage physical-backup unit-test fixture (tempdir)",
        ),
        (
            "closed-world.redb",
            "medulla-storage owner-adoption unit-test fixture (tempdir)",
        ),
        (
            "decide-then-write.redb",
            "medulla-transaction atomic-commit unit-test fixture (tempdir)",
        ),
        (
            "destination-kv-epoch-two.redb",
            "medulla-storage physical-backup unit-test fixture (tempdir)",
        ),
        (
            "destination-kv.redb",
            "medulla-storage physical-backup unit-test fixture (tempdir)",
        ),
        (
            "destination-many-bindings.redb",
            "medulla-storage physical-backup unit-test fixture (tempdir)",
        ),
        (
            "destination.redb",
            "medulla-storage physical-backup unit-test fixture (tempdir)",
        ),
        (
            "empty-private-source.redb",
            "medulla-storage physical-backup unit-test fixture (tempdir)",
        ),
        (
            "empty-private-target.redb",
            "medulla-storage physical-backup unit-test fixture (tempdir)",
        ),
        (
            "ledger.redb",
            "medulla-transaction atomic-commit unit-test fixture (tempdir)",
        ),
        (
            "missing-owner.redb",
            "medulla-storage physical-backup negative unit-test fixture (tempdir)",
        ),
        (
            "other.redb",
            "medulla-storage owner/blob-sharing unit-test fixture (tempdir)",
        ),
        (
            "owner-backup.redb",
            "medulla-transaction atomic-commit unit-test fixture (tempdir)",
        ),
        (
            "owner-rows.redb",
            "medulla-transaction atomic-commit unit-test fixture (tempdir)",
        ),
        (
            "owner-source.redb",
            "medulla-transaction atomic-commit unit-test fixture (tempdir)",
        ),
        (
            "replay.redb",
            "medulla-transaction atomic-commit unit-test fixture (tempdir)",
        ),
        (
            "semantic.redb",
            "medulla-storage owner-adoption unit-test fixture (tempdir)",
        ),
        (
            "shared-read-tamper.redb",
            "medulla-storage physical-backup negative unit-test fixture (tempdir)",
        ),
        (
            "shared.redb",
            "medulla-transaction atomic-commit unit-test fixture (tempdir)",
        ),
        (
            "source-kv.redb",
            "medulla-storage physical-backup unit-test fixture (tempdir)",
        ),
        (
            "source-many-bindings.redb",
            "medulla-storage physical-backup unit-test fixture (tempdir)",
        ),
        (
            "staged-source.redb",
            "medulla-transaction atomic-commit unit-test fixture (tempdir)",
        ),
        (
            "staged-target.redb",
            "medulla-transaction atomic-commit unit-test fixture (tempdir)",
        ),
        (
            "stale-manifest.redb",
            "medulla-storage physical-backup negative unit-test fixture (tempdir)",
        ),
        (
            "statechart-staged.redb",
            "medulla-storage physical-backup unit-test fixture (tempdir)",
        ),
        (
            "strict.redb",
            "medulla-storage/medulla-transaction strict-authority unit-test fixture (tempdir)",
        ),
        (
            "wrong-table.redb",
            "medulla-storage owner-adoption negative unit-test fixture (tempdir)",
        ),
        (
            "aborted.redb",
            "medulla-storage clean-shutdown marker unit-test fixture (tempdir): an aborted write keeps the marker",
        ),
        (
            "bound.redb",
            "medulla-storage clean-shutdown marker unit-test fixture (tempdir): a reopened bound store writes nothing",
        ),
        (
            "clean.redb",
            "medulla-storage clean-shutdown marker unit-test fixture (tempdir): a graceful close skips the next scan",
        ),
        (
            "cleared.redb",
            "medulla-storage clean-shutdown marker unit-test fixture (tempdir): the first write removes the marker",
        ),
        (
            "fence.redb",
            "medulla-storage clean-shutdown marker unit-test fixture (tempdir): a skipped scan still refuses a foreign fence",
        ),
        (
            "killed.redb",
            "medulla-storage clean-shutdown marker unit-test fixture (tempdir): a kill after a write leaves no marker",
        ),
        (
            "killed-ro.redb",
            "medulla-storage clean-shutdown marker unit-test fixture (tempdir): a kill before any write keeps the marker",
        ),
        (
            "nomarker.redb",
            "medulla-storage clean-shutdown marker unit-test fixture (tempdir): a missing marker runs the full scan",
        ),
        (
            "orig.redb",
            "medulla-storage clean-shutdown marker unit-test fixture (tempdir): a copied marker is rejected",
        ),
        (
            "outside.redb",
            "medulla-storage clean-shutdown marker unit-test fixture (tempdir): an outside commit invalidates the marker",
        ),
        (
            "torn.redb",
            "medulla-storage clean-shutdown marker unit-test fixture (tempdir): a torn marker is rejected",
        ),
    ];

    /// THE anti-rot gate for the backup set (BUG-PE-054).
    ///
    /// A file-list change alone rots: the next durable store someone adds is silently
    /// left out of every bundle, exactly as `rbac.redb`, `kv.redb` and `node_info.redb`
    /// were. So scan this package's `src/` AND every workspace crate under `crates/` for
    /// `*.redb` filename literals and require each one to be classified — bundled,
    /// deliberately excluded (with a reason), retired, or explicitly not a persist-dir
    /// store. The scan is workspace-wide, not crate-local: this package's
    /// `CARGO_MANIFEST_DIR` is the workspace root, so `crates/` is a sibling of `src/`
    /// under it, and a store opened by any workspace crate (e.g. `medulla-storage`,
    /// `medulla-query`) is just as reachable here as one opened by this package itself. An
    /// unclassified name fails here, at the point the store is introduced, instead of
    /// at a restore years later.
    /// Extract `*.redb` filename literals from one source file's text into `names`
    /// (the `".redb\""` scan half of [`scan_redb_store_names`]).
    fn collect_redb_literals(text: &str, names: &mut std::collections::BTreeSet<String>) {
        let mut rest = text;
        while let Some(end) = rest.find(".redb\"") {
            let head = &rest[..end];
            rest = &rest[end + 6..];
            let Some(start) = head.rfind('"') else {
                continue;
            };
            let stem = &head[start + 1..];
            if stem.is_empty() {
                // This scanner's own search literal, `".redb\""`.
                continue;
            }
            let name = format!("{stem}.redb");
            // `graph-<n>.redb` shards are discovered by index, never by name.
            if name.starts_with("graph-") {
                continue;
            }
            // Only a bare file name is a candidate. This filters interpolated
            // temp names (`format!("medulla-tsdb-{}.redb", ...)`) and prose that
            // happens to end a string literal with a store name.
            if !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            {
                continue;
            }
            names.insert(name);
        }
    }

    /// Walk `src/` and `crates/` under `root`, plus the sibling `medulla-persistence`
    /// package's `src/` (the redb backend that opens most of these stores lives there),
    /// collecting every `*.redb` filename literal found in `.rs` source files — the
    /// directory-walk half of [`registry_covers_every_redb_store`]'s anti-rot scan.
    fn scan_redb_store_names(root: &Path) -> std::collections::BTreeSet<String> {
        let mut names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        let mut stack = vec![
            root.join("src"),
            root.join("crates"),
            root.join("../medulla-persistence/src"),
        ];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    // `target*` holds build output, not this crate's sources.
                    if !path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("target"))
                    {
                        stack.push(path);
                    }
                    continue;
                }
                if path.extension().and_then(|value| value.to_str()) != Some("rs") {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                collect_redb_literals(&text, &mut names);
            }
        }
        names
    }

    // spec: MEDULLA-DURABLE-KERNEL-R055
    #[test]
    fn registry_covers_every_redb_store() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let names = scan_redb_store_names(root);
        assert!(
            names.len() > 5,
            "the source scan found almost nothing ({names:?}); it is not doing its job"
        );
        let fixtures: std::collections::BTreeSet<&str> = NOT_A_PERSIST_DIR_STORE
            .iter()
            .map(|(name, _)| *name)
            .collect();
        let unclassified: Vec<&String> = names
            .iter()
            .filter(|name| lookup(name).is_none() && !fixtures.contains(name.as_str()))
            .collect();
        assert!(
            unclassified.is_empty(),
            "unclassified durable redb store(s) {unclassified:?} — add each to \
             DURABLE_STORES (Bundled, or Derived or Missing with a reason that the backup \
             manifest will carry) or to NOT_A_PERSIST_DIR_STORE. A new store must never \
             be silently left out of the backup set."
        );
        // The registry must not accumulate entries for stores nobody opens any more,
        // except the ones deliberately marked Retired.
        for store in DURABLE_STORES {
            if matches!(store.scope, BackupScope::Retired(_)) {
                continue;
            }
            assert!(
                names.contains(store.file_name),
                "{} is registered but no source opens it; mark it Retired or remove it",
                store.file_name
            );
        }
    }

    /// Every registry entry is unique and sorted-lookup-safe, and every bundled entry
    /// names a real file (no empty/placeholder names).
    #[test]
    fn registry_entries_are_well_formed() {
        let mut seen = std::collections::BTreeSet::new();
        for store in DURABLE_STORES {
            assert!(
                store.file_name.ends_with(".redb"),
                "{} is not a redb file name",
                store.file_name
            );
            assert!(
                seen.insert(store.file_name),
                "duplicate registry entry {}",
                store.file_name
            );
            if let BackupScope::Derived(reason)
            | BackupScope::Missing(reason)
            | BackupScope::Retired(reason) = store.scope
            {
                assert!(
                    reason.len() > 20,
                    "{} needs a real reason, got {reason:?}",
                    store.file_name
                );
            }
        }
    }

    fn names(of: &[&str]) -> BTreeSet<String> {
        of.iter().map(|name| name.to_string()).collect()
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.18
    #[test]
    fn every_store_has_one_state_and_a_missing_one_its_sentence() {
        let present = names(&["blob.redb", "jobs.redb", "cold.redb"]);
        let contained = BTreeMap::from([("blob.redb".to_string(), 3)]);
        let states = store_states(&present, &contained).unwrap();
        let state = |name: &str| states[name].state;
        assert_eq!(state("blob.redb"), StoreState::Contained);
        assert_eq!(states["blob.redb"].rows, Some(3));
        assert_eq!(state("jobs.redb"), StoreState::Missing);
        assert_eq!(state("cold.redb"), StoreState::Derived);
        assert_eq!(state("series.redb"), StoreState::Empty);
        assert_eq!(state("obs/series.redb"), StoreState::Empty);
        for (name, scope) in registered() {
            assert!(states.contains_key(name), "{name} ({scope:?}) has no state");
        }
        let notices = store_notices(&states);
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert!(notices[0].contains("jobs.redb"), "{notices:?}");
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.18
    #[test]
    fn a_store_that_was_not_copied_is_no_empty_one() {
        for name in ["blob.redb", "s3-index/kv.redb"] {
            let error = store_states(&names(&[name]), &BTreeMap::new()).unwrap_err();
            assert!(error.contains(name), "{error}");
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.18
    #[test]
    fn an_unknown_store_file_is_named() {
        let dir = std::env::temp_dir().join(format!("medulla-unknown-{}", std::process::id()));
        for (folder, file) in [
            ("", "series.redb"),
            ("", "graph-0.redb"),
            ("s3-index", "kv.redb"),
            ("bundles/one", "graph-0.redb"),
        ] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            std::fs::write(dir.join(folder).join(file), b"x").unwrap();
        }
        let bundles = dir.join("bundles");
        let known = stores_present(&dir, Some(&bundles));
        // Joined here, because the scan of the sources above takes a literal for a store.
        let new_store = ["notes_of_a_new_service", "redb"].join(".");
        std::fs::write(dir.join(&new_store), b"x").unwrap();
        let unknown = stores_present(&dir, Some(&bundles));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(known.unwrap(), names(&["s3-index/kv.redb", "series.redb"]));
        let error = unknown.unwrap_err();
        assert!(error.starts_with("STORE_FILE_UNKNOWN"), "{error}");
        assert!(error.contains(&new_store), "{error}");
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.18
    #[test]
    fn an_older_bundle_says_what_it_lacks() {
        let contained = BTreeMap::from([("rbac.redb".to_string(), 1)]);
        let excluded = BTreeMap::from([("blob.redb".to_string(), "unbounded".to_string())]);
        let states = states_of_older_bundle(&contained, &excluded);
        assert_eq!(states["rbac.redb"].state, StoreState::Contained);
        assert_eq!(states["blob.redb"].state, StoreState::Missing);
        assert_eq!(states["cold.redb"].state, StoreState::Derived);
        assert!(!states.contains_key("admin-mutations.redb"));
        assert!(store_notices(&states)
            .iter()
            .any(|notice| notice.contains("blob.redb")));
    }
}
