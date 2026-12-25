//! The one registry of offline owner-store upgrades, and the read-only format
//! classification an operator command and a server startup check share.
//!
//! Each row names one declared predecessor generation and the inspected,
//! data-preserving transition that brings a file of that generation to the
//! current layout. Nothing here runs at an ordinary open: a caller asks for the
//! inspection explicitly and then consumes it. Registering an upgrade is one
//! row in [`OFFLINE_STORE_UPGRADES`]; the named refusal of that predecessor,
//! the classification and the operator document all follow from the row.

use super::agent_library_upgrade::{
    inspect_agent_library_capability_reward_upgrade, inspect_agent_library_concept_lineage_upgrade,
    inspect_agent_library_mcp_catalog_upgrade, inspect_agent_library_retry_allowance_upgrade,
    inspect_graph_shard_upgrade, inspect_kv_cold_tier_upgrade, inspect_rbac_upgrade,
    inspect_semantic_index_promotion_upgrade, upgrade_agent_library_capability_reward,
    upgrade_agent_library_concept_lineage, upgrade_agent_library_mcp_catalog,
    upgrade_agent_library_retry_allowances, upgrade_graph_shard, upgrade_kv_cold_tier,
    upgrade_rbac, upgrade_semantic_index_promotion, GraphShardSource, OwnerLayoutUpgradeReport,
    RbacSource,
};
use super::agent_library_upgrade::{upgrade_jobs, JobsSource};
use super::identity::PhysicalStoreIdentity;
use super::jobs_upgrade::inspect_jobs_upgrade;
use super::layout::OwnerLayout;
use super::lineage::{
    layout_predecessors, AGENT_LIBRARY_BEFORE_CAPABILITY_REWARD,
    AGENT_LIBRARY_BEFORE_CONCEPT_LINEAGE, AGENT_LIBRARY_BEFORE_MCP_CATALOG,
    AGENT_LIBRARY_BEFORE_RETRY_ALLOWANCES, GRAPH_SHARD_BEFORE_AUDIT_REQUESTS,
    GRAPH_SHARD_BEFORE_CURRENT_PLANS, GRAPH_SHARD_BEFORE_DECISION_CERTIFICATES,
    GRAPH_SHARD_BEFORE_EFFECT_RECEIPTS, GRAPH_SHARD_BEFORE_ENRICHMENT,
    GRAPH_SHARD_BEFORE_OBSERVER_EVENTS, GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL,
    GRAPH_SHARD_BEFORE_RUN_CHECKPOINTS, GRAPH_SHARD_BEFORE_WORK_ITEM_TRANSITIONS,
    GRAPH_SHARD_BEFORE_WRITE_LEDGER, JOBS_BEFORE_JOB_MACHINE, JOBS_BEFORE_TASK_DEAD_LETTER,
    JOBS_BEFORE_TASK_QUEUE, KV_BEFORE_NAMESPACE_COLD, RBAC_BEFORE_DATA_PRODUCTS,
    RBAC_BEFORE_PROFILE_GRANTS, SEMANTIC_INDEX_BEFORE_PROMOTION, SQL_BEFORE_DURABLE_ANN,
    SQL_BEFORE_MATVIEWS, SQL_BEFORE_NAMED_SEQUENCES, SQL_BEFORE_SOURCE_CHECKPOINTS,
    SQL_BEFORE_TRIGGER_REACTIONS,
};
use super::persisted_layout::{read_persisted_manifest, LayoutPredecessor};
use super::sql_checkpoint_upgrade::{
    inspect_sql_ann_generation_upgrade, inspect_sql_matview_upgrade,
    inspect_sql_named_sequence_upgrade, inspect_sql_source_checkpoint_upgrade,
    inspect_sql_trigger_reaction_upgrade, upgrade_sql_ann_generations, upgrade_sql_matviews,
    upgrade_sql_named_sequences, upgrade_sql_source_checkpoints, upgrade_sql_trigger_reactions,
    SqlSourceCheckpointInspectionOptions, SqlSourceCheckpointUpgradeReport,
};
use crate::physical::manifest::OwnerManifest;
use crate::StorageKernel;
use medulla_storage_recovery::physical::integrity::PrivatePayloadIntegrity;
use std::path::Path;
use std::sync::Arc;

/// The operator command that applies every registered upgrade found under one
/// data directory. Named by the refusal of an upgradable predecessor.
pub const OFFLINE_UPGRADE_APPLY_COMMAND: &str =
    "medulla-server store-upgrade apply <data-dir> --confirm";

/// The read-only companion of [`OFFLINE_UPGRADE_APPLY_COMMAND`].
pub const OFFLINE_UPGRADE_INSPECT_COMMAND: &str = "medulla-server store-upgrade inspect <data-dir>";

/// Private local staging root and disk budget of one offline inspection.
pub type OfflineUpgradeInspectionOptions = SqlSourceCheckpointInspectionOptions;

type InspectOfflineUpgrade = fn(
    &Path,
    PhysicalStoreIdentity,
    Option<Arc<dyn PrivatePayloadIntegrity>>,
    OfflineUpgradeInspectionOptions,
) -> Result<InspectedStoreUpgrade, String>;

/// One registered offline upgrade: the declared predecessor generation it
/// starts from (which names the store kind, the generation and the file) and
/// the inspection that admits a file of exactly that generation.
pub struct OfflineStoreUpgrade {
    pub predecessor: &'static LayoutPredecessor,
    inspect: InspectOfflineUpgrade,
}

impl OfflineStoreUpgrade {
    /// Inspect `path` without write authority. The source bytes are not
    /// changed; success is the only way to obtain an [`InspectedStoreUpgrade`].
    pub fn inspect(
        &self,
        path: &Path,
        expected_physical_identity: PhysicalStoreIdentity,
        private_integrity: Option<Arc<dyn PrivatePayloadIntegrity>>,
        options: OfflineUpgradeInspectionOptions,
    ) -> Result<InspectedStoreUpgrade, String> {
        (self.inspect)(path, expected_physical_identity, private_integrity, options)
    }

    /// The named refusal an ordinary open gives a file of this generation.
    pub fn refusal(&self, path: &Path) -> String {
        self.predecessor.refusal(Some(path))
    }
}

/// An admitted upgrade of one exact physical file. It is bound to the bytes
/// the inspection read and is consumed by the single durable commit.
pub struct InspectedStoreUpgrade {
    apply: Box<dyn FnOnce() -> Result<OwnerLayoutUpgradeReport, String>>,
}

impl InspectedStoreUpgrade {
    fn bind<T, R>(token: T, apply: fn(T) -> Result<(StorageKernel, R), String>) -> Self
    where
        T: 'static,
        R: Into<OwnerLayoutUpgradeReport> + 'static,
    {
        Self {
            apply: Box::new(move || {
                let (kernel, report) = apply(token)?;
                // The upgraded file is closed again: the caller starts the
                // engine, which is the only process that serves it.
                drop(kernel);
                Ok(report.into())
            }),
        }
    }

    /// Perform the one durable commit. A refusal leaves the file in its
    /// predecessor layout.
    pub fn apply(self) -> Result<OwnerLayoutUpgradeReport, String> {
        (self.apply)()
    }
}

impl From<SqlSourceCheckpointUpgradeReport> for OwnerLayoutUpgradeReport {
    fn from(report: SqlSourceCheckpointUpgradeReport) -> Self {
        Self {
            previous_layout_digest: report.previous_layout_digest,
            current_layout_digest: report.current_layout_digest,
            previous_authority_epoch: report.previous_authority_epoch,
            current_authority_epoch: report.current_authority_epoch,
        }
    }
}

/// One registry row: the declared predecessor, its inspect function and its
/// apply function. The inspect function takes the path, the expected physical
/// identity, the private-payload authenticator and the inspection options; a
/// closure adapts an inspection that needs more than those.
macro_rules! offline_upgrade {
    ($predecessor:expr, $inspect:expr, $apply:expr) => {
        OfflineStoreUpgrade {
            predecessor: &$predecessor,
            inspect: |path, identity, integrity, options| {
                $inspect(path, identity, integrity, options)
                    .map(|token| InspectedStoreUpgrade::bind(token, $apply))
            },
        }
    };
}

/// Every offline upgrade this build can run, in the order an operator command
/// reports them.
pub static OFFLINE_STORE_UPGRADES: &[OfflineStoreUpgrade] = &[
    offline_upgrade!(
        GRAPH_SHARD_BEFORE_EFFECT_RECEIPTS,
        |path, identity, integrity, options| inspect_graph_shard_upgrade(
            path,
            identity,
            integrity,
            options,
            GraphShardSource::BeforeEffectReceipts
        ),
        upgrade_graph_shard
    ),
    offline_upgrade!(
        GRAPH_SHARD_BEFORE_RUN_CHECKPOINTS,
        |path, identity, integrity, options| inspect_graph_shard_upgrade(
            path,
            identity,
            integrity,
            options,
            GraphShardSource::BeforeRunCheckpoints
        ),
        upgrade_graph_shard
    ),
    offline_upgrade!(
        GRAPH_SHARD_BEFORE_CURRENT_PLANS,
        |path, identity, integrity, options| inspect_graph_shard_upgrade(
            path,
            identity,
            integrity,
            options,
            GraphShardSource::BeforeCurrentPlans
        ),
        upgrade_graph_shard
    ),
    offline_upgrade!(
        SQL_BEFORE_SOURCE_CHECKPOINTS,
        inspect_sql_source_checkpoint_upgrade,
        upgrade_sql_source_checkpoints
    ),
    offline_upgrade!(
        SQL_BEFORE_DURABLE_ANN,
        inspect_sql_ann_generation_upgrade,
        upgrade_sql_ann_generations
    ),
    offline_upgrade!(
        SQL_BEFORE_NAMED_SEQUENCES,
        inspect_sql_named_sequence_upgrade,
        upgrade_sql_named_sequences
    ),
    offline_upgrade!(
        SQL_BEFORE_TRIGGER_REACTIONS,
        inspect_sql_trigger_reaction_upgrade,
        upgrade_sql_trigger_reactions
    ),
    offline_upgrade!(
        SQL_BEFORE_MATVIEWS,
        inspect_sql_matview_upgrade,
        upgrade_sql_matviews
    ),
    offline_upgrade!(
        AGENT_LIBRARY_BEFORE_MCP_CATALOG,
        inspect_agent_library_mcp_catalog_upgrade,
        upgrade_agent_library_mcp_catalog
    ),
    offline_upgrade!(
        AGENT_LIBRARY_BEFORE_CONCEPT_LINEAGE,
        inspect_agent_library_concept_lineage_upgrade,
        upgrade_agent_library_concept_lineage
    ),
    offline_upgrade!(
        AGENT_LIBRARY_BEFORE_CAPABILITY_REWARD,
        inspect_agent_library_capability_reward_upgrade,
        upgrade_agent_library_capability_reward
    ),
    offline_upgrade!(
        AGENT_LIBRARY_BEFORE_RETRY_ALLOWANCES,
        inspect_agent_library_retry_allowance_upgrade,
        upgrade_agent_library_retry_allowances
    ),
    offline_upgrade!(
        GRAPH_SHARD_BEFORE_ENRICHMENT,
        |path, identity, integrity, options| inspect_graph_shard_upgrade(
            path,
            identity,
            integrity,
            options,
            GraphShardSource::BeforeEnrichment
        ),
        upgrade_graph_shard
    ),
    offline_upgrade!(
        GRAPH_SHARD_BEFORE_AUDIT_REQUESTS,
        |path, identity, integrity, options| inspect_graph_shard_upgrade(
            path,
            identity,
            integrity,
            options,
            GraphShardSource::BeforeAuditRequests
        ),
        upgrade_graph_shard
    ),
    offline_upgrade!(
        SEMANTIC_INDEX_BEFORE_PROMOTION,
        inspect_semantic_index_promotion_upgrade,
        upgrade_semantic_index_promotion
    ),
    offline_upgrade!(
        RBAC_BEFORE_PROFILE_GRANTS,
        |path, identity, integrity, options| inspect_rbac_upgrade(
            path,
            identity,
            integrity,
            options,
            RbacSource::BeforeProfileGrants
        ),
        upgrade_rbac
    ),
    offline_upgrade!(
        RBAC_BEFORE_DATA_PRODUCTS,
        |path, identity, integrity, options| inspect_rbac_upgrade(
            path,
            identity,
            integrity,
            options,
            RbacSource::BeforeDataProducts
        ),
        upgrade_rbac
    ),
    offline_upgrade!(
        KV_BEFORE_NAMESPACE_COLD,
        inspect_kv_cold_tier_upgrade,
        upgrade_kv_cold_tier
    ),
    offline_upgrade!(
        JOBS_BEFORE_JOB_MACHINE,
        |path, identity, integrity, options| inspect_jobs_upgrade(
            path,
            identity,
            integrity,
            options,
            JobsSource::LegacyJobs
        ),
        upgrade_jobs
    ),
    offline_upgrade!(
        JOBS_BEFORE_TASK_QUEUE,
        |path, identity, integrity, options| inspect_jobs_upgrade(
            path,
            identity,
            integrity,
            options,
            JobsSource::WithoutTaskTotals
        ),
        upgrade_jobs
    ),
    offline_upgrade!(
        JOBS_BEFORE_TASK_DEAD_LETTER,
        |path, identity, integrity, options| inspect_jobs_upgrade(
            path,
            identity,
            integrity,
            options,
            JobsSource::NoDeadLetterTable
        ),
        upgrade_jobs
    ),
    offline_upgrade!(
        GRAPH_SHARD_BEFORE_DECISION_CERTIFICATES,
        |path, identity, integrity, options| inspect_graph_shard_upgrade(
            path,
            identity,
            integrity,
            options,
            GraphShardSource::BeforeDecisionCertificates
        ),
        upgrade_graph_shard
    ),
    offline_upgrade!(
        GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL,
        |path, identity, integrity, options| inspect_graph_shard_upgrade(
            path,
            identity,
            integrity,
            options,
            GraphShardSource::BeforeReservationTombstoneRemoval
        ),
        upgrade_graph_shard
    ),
    offline_upgrade!(
        GRAPH_SHARD_BEFORE_WRITE_LEDGER,
        |path, identity, integrity, options| inspect_graph_shard_upgrade(
            path,
            identity,
            integrity,
            options,
            GraphShardSource::BeforeWriteLedger
        ),
        upgrade_graph_shard
    ),
    offline_upgrade!(
        GRAPH_SHARD_BEFORE_WORK_ITEM_TRANSITIONS,
        |path, identity, integrity, options| inspect_graph_shard_upgrade(
            path,
            identity,
            integrity,
            options,
            GraphShardSource::BeforeWorkItemTransitions
        ),
        upgrade_graph_shard
    ),
    offline_upgrade!(
        GRAPH_SHARD_BEFORE_OBSERVER_EVENTS,
        |path, identity, integrity, options| inspect_graph_shard_upgrade(
            path,
            identity,
            integrity,
            options,
            GraphShardSource::BeforeObserverEvents
        ),
        upgrade_graph_shard
    ),
];

/// The registered upgrade that starts from `predecessor`, when there is one.
pub fn registered_offline_upgrade(
    predecessor: &LayoutPredecessor,
) -> Option<&'static OfflineStoreUpgrade> {
    OFFLINE_STORE_UPGRADES
        .iter()
        .find(|upgrade| upgrade.predecessor == predecessor)
}

/// Every registered upgrade of one store kind.
pub fn offline_upgrades_for(
    layout: OwnerLayout,
) -> impl Iterator<Item = &'static OfflineStoreUpgrade> {
    OFFLINE_STORE_UPGRADES
        .iter()
        .filter(move |upgrade| upgrade.predecessor.layout == layout)
}

/// What a read-only look at one owner file's manifest says about its format.
#[derive(Clone, Copy)]
pub enum OwnerStoreFormat {
    /// Exactly the layout this build opens.
    Current(OwnerLayout),
    /// A declared predecessor that a registered offline upgrade starts from.
    UpgradeAvailable(&'static OfflineStoreUpgrade),
    /// A declared predecessor with no upgrade: the file is moved aside.
    NoUpgrade(&'static LayoutPredecessor),
    /// A layout digest outside this build's lineage: possibly corrupt, or
    /// written by another build.
    Unknown(OwnerLayout),
}

/// Classify the owner file at `path` from its manifest alone. The file is
/// opened read-only and never written. An error means the manifest could not
/// be read this way (not an owner file, held open by an engine, or left by an
/// unclean shutdown), which says nothing about the file's format.
pub fn classify_owner_store_format(path: &Path) -> Result<OwnerStoreFormat, String> {
    read_persisted_manifest(path).map(|manifest| classify_manifest(&manifest))
}

/// Page cache of the recovery [`classify_recovered_owner_store_format`] runs.
const RECOVERY_CACHE_BYTES: usize = 64 * 1024 * 1024;

/// Why [`classify_recovered_owner_store_format`] names no format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnreadStore {
    /// The file opens but declares no owner manifest. Its ordinary open decides.
    Undeclared(String),
    /// The file has no bytes, as a creation that was interrupted leaves it.
    Empty,
    /// The file holds bytes that open as no store, before or after its recovery.
    Damaged(String),
}

/// What a store file says after the recovery it needed.
pub struct RecoveredFormat {
    pub format: OwnerStoreFormat,
    /// The file was not closed cleanly, and this call recovered it.
    pub recovered: bool,
}

/// [`classify_owner_store_format`], after the recovery a store needs that was not closed cleanly.
/// Its last commit is durable, so the recovery loses nothing and is the one its ordinary open
/// starts with. The caller holds the lock of the data directory.
pub fn classify_recovered_owner_store_format(path: &Path) -> Result<RecoveredFormat, UnreadStore> {
    use medulla_storage_recovery::physical::{format_mark::unopened, read_only::opened};
    let looked = opened(|| redb::ReadOnlyDatabase::open(path)).map_err(UnreadStore::Damaged)?;
    let recovered = match looked {
        Ok(_) => false,
        Err(redb::DatabaseError::RepairAborted) => {
            let recovery = || {
                redb::Database::builder()
                    .set_cache_size(RECOVERY_CACHE_BYTES)
                    .open(path)
            };
            opened(recovery)
                .map_err(UnreadStore::Damaged)?
                .map_err(|error| UnreadStore::Damaged(unopened(&error)))?;
            true
        }
        Err(_) if std::fs::metadata(path).is_ok_and(|file| file.len() == 0) => {
            return Err(UnreadStore::Empty)
        }
        Err(error) => return Err(UnreadStore::Damaged(unopened(&error))),
    };
    classify_owner_store_format(path)
        .map(|format| RecoveredFormat { format, recovered })
        .map_err(UnreadStore::Undeclared)
}

/// Whether the closed graph shard at `path` holds a node.
pub fn graph_shard_holds_nodes(path: &Path) -> Result<bool, String> {
    use redb::{ReadableDatabase as _, ReadableTableMetadata as _};

    let database = medulla_storage_recovery::physical::read_only::open_database(path)?;
    let read = database.begin_read().map_err(|error| error.to_string())?;
    let nodes = read
        .open_table(medulla_storage_recovery::shard_tables::NODES)
        .map_err(|error| error.to_string())?;
    nodes
        .is_empty()
        .map(|empty| !empty)
        .map_err(|error| error.to_string())
}

fn classify_manifest(manifest: &OwnerManifest) -> OwnerStoreFormat {
    if manifest.validate_current().is_ok() {
        return OwnerStoreFormat::Current(manifest.layout);
    }
    let declared = layout_predecessors(manifest.layout)
        .iter()
        .find(|predecessor| predecessor.matches(manifest));
    match declared {
        Some(predecessor) => registered_offline_upgrade(predecessor).map_or(
            OwnerStoreFormat::NoUpgrade(predecessor),
            OwnerStoreFormat::UpgradeAvailable,
        ),
        None => OwnerStoreFormat::Unknown(manifest.layout),
    }
}

/// The removal step of one predecessor in the generated owner-store format
/// document. A registered predecessor is upgraded in place instead.
pub(crate) fn render_removal_step(predecessor: &LayoutPredecessor) -> String {
    match registered_offline_upgrade(predecessor) {
        Some(_) => format!(
            "none. This generation is upgraded in place with `{OFFLINE_UPGRADE_APPLY_COMMAND}` \
             while the engine is stopped; see the procedure below. Moving the file aside \
             instead loses its rows."
        ),
        None => format!(
            "stop the engine, move `{}` aside (keep it until the restarted engine is confirmed \
             healthy), and restart; a fresh store is created. Backup bundles taken before this \
             release cannot restore this file.",
            predecessor.file_name
        ),
    }
}

/// The operator procedure section of the generated owner-store format
/// document, with one row per registered upgrade.
pub(crate) fn render_offline_upgrade_procedure() -> String {
    let mut out = format!(
        "\n## Offline upgrade procedure\n\n\
         A predecessor listed in the table below is upgraded in place, with its rows \
         preserved. By default the engine runs these upgrades itself when it opens the data \
         directory. It holds its own lock and keeps a crash-safe journal. Set \
         `MEDULLA_STORE_AUTO_MIGRATE=false` to turn that off: the engine then refuses \
         to start on such a store and names the command below.\n\n\
         1. Stop the engine. Both verbs refuse while an engine holds the data directory.\n\
         2. Inspect: `{inspect}`. This checks every store as the upgrade does before \
         its first write, lists every problem and changes no store. \
         It ends with one result: `ready` (exit status `0`), `ready, but no way back` (`3`: the \
         release that wrote the directory can not open it again, with the reason), or \
         `refused` (`1`, with every problem).\n\
         3. Apply: `{apply}`. Every store is checked first, and none is changed while one has \
         a problem. Each upgrade is one atomic commit that creates the missing \
         empty tables and replaces the owner manifest. Existing rows are not rewritten, and \
         a failed or interrupted upgrade leaves the file in its previous layout. No separate \
         copy of the store is kept, so take a filesystem snapshot first if one is wanted. \
         The run stops at the first failure with exit status `1`; `20` means that a store is in a \
         format this build neither opens nor upgrades, and `30` that a store can not be read. A store it does not \
         upgrade is never written; a second run reports nothing to do. Before an upgrade is \
         admitted the store is checked on a private scratch copy, which needs free space of \
         about the store's size under `<data-dir>/.store-upgrade-staging` (`--staging-dir` \
         names another local directory, which must have mode 0700 and sit inside a mode \
         0700 directory; `--max-store-bytes` sets the per-store budget).\n\
         4. Start the engine.\n\n\
         A store that was not closed cleanly, as after a killed engine, cannot be read \
         without recovering it. `inspect` recovers a private copy of such a store: it reports \
         an available upgrade when a registered upgrade admits the copy, and otherwise the \
         result `refused`. `apply` and the engine's start recover the store \
         itself first, as every ordinary open does, and then check it.\n\n\
         The last output line of both verbs is one JSON object with the outcome, the exit \
         status and one entry per store.\n\n\
         | Store | Predecessor generation | Store file |\n|---|---|---|\n",
        inspect = OFFLINE_UPGRADE_INSPECT_COMMAND,
        apply = OFFLINE_UPGRADE_APPLY_COMMAND,
    );
    for upgrade in OFFLINE_STORE_UPGRADES {
        out.push_str(&format!(
            "| `{}` | {} | `{}` |\n",
            upgrade.predecessor.layout.canonical_name(),
            upgrade.predecessor.label,
            upgrade.predecessor.file_name,
        ));
    }
    out
}
