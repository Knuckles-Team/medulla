//! Owner-store layout lineage (X11): the one registry of every earlier table
//! set each layout has had, and the one chokepoint that refuses them.
//!
//! An owner file's manifest pins the exact digest of its table contracts, so a
//! file written under an earlier layout fails the normal open. Without a
//! record of earlier layouts that failure is a generic digest mismatch,
//! indistinguishable from corruption or a foreign file. This module keeps that
//! record:
//!
//! * [`layout_predecessors`] names every refused predecessor of a layout. A
//!   predecessor file is refused with `{LAYOUT}_FORMAT_UPGRADE_REQUIRED` and its
//!   removal step. SQL, immediate pre-MCP Agent Library, pre-enrichment
//!   GraphShard, immediate pre-audit-request-index GraphShard and pre-current-plan
//!   GraphShard predecessors have explicit inspected offline upgrades; ordinary opens
//!   still refuse.
//! * [`validate_against_lineage`] is the check every manifest read runs --
//!   open, recovery adoption, classification and backup restore all read the
//!   manifest through `manifest_io::read_manifest` -- so none of them can miss
//!   it (EH-150: the named refusal sits at the manifest read, not the census).
//! * [`refuse_lineage_file`] runs the same check on a read-only open before any
//!   writable open, so a refused file's bytes are never touched.
//! * [`pinned_layout_digest`] pins each layout's current digest. Changing a
//!   layout without declaring its predecessor fails the lineage test, naming
//!   the layout; the only way through is to declare the format change.

use std::path::Path;

use crate::owner::layout::OwnerLayout;
use crate::owner::persisted_layout::LayoutPredecessor;
use crate::physical::manifest::OwnerManifest;
use medulla_storage_recovery::physical::format_mark::{admit_format, stored_format};
use medulla_storage_recovery::physical::incarnation::STORAGE_KERNEL_SCHEMA_VERSION;
use medulla_storage_schema::predecessors::{
    AGENT_LIBRARY_TABLES_BEFORE_RETRY_ALLOWANCES, GRAPH_SHARD_TABLES_BEFORE_AUDIT_REQUESTS,
    GRAPH_SHARD_TABLES_BEFORE_CURRENT_PLANS, GRAPH_SHARD_TABLES_BEFORE_DECISION_CERTIFICATES,
    GRAPH_SHARD_TABLES_BEFORE_EFFECT_RECEIPTS, GRAPH_SHARD_TABLES_BEFORE_ENRICHMENT,
    GRAPH_SHARD_TABLES_BEFORE_OBSERVER_EVENTS, GRAPH_SHARD_TABLES_BEFORE_POLICY_REVISIONS,
    GRAPH_SHARD_TABLES_BEFORE_RESERVATION_TOMBSTONE_REMOVAL,
    GRAPH_SHARD_TABLES_BEFORE_RUN_CHECKPOINTS, GRAPH_SHARD_TABLES_BEFORE_STORAGE_SCRUB,
    GRAPH_SHARD_TABLES_BEFORE_WORK_ITEM_TRANSITIONS, GRAPH_SHARD_TABLES_BEFORE_WRITE_LEDGER,
    JOBS_TABLES_BEFORE_JOB_MACHINE, JOBS_TABLES_BEFORE_TASK_DEAD_LETTER,
    JOBS_TABLES_BEFORE_TASK_QUEUE, KV_TABLES_BEFORE_NAMESPACE_COLD,
    RBAC_TABLES_BEFORE_DATA_PRODUCTS, RBAC_TABLES_BEFORE_PROFILE_GRANTS,
    SEMANTIC_INDEX_TABLES_BEFORE_PROMOTION, SQL_DATA_LOST, SQL_TABLES_BEFORE_DURABLE_ANN,
    SQL_TABLES_BEFORE_MATVIEWS, SQL_TABLES_BEFORE_NAMED_SEQUENCES,
    SQL_TABLES_BEFORE_TRIGGER_REACTIONS,
};

/// `agent_library.redb` before connector packs and governed write-back.
pub const AGENT_LIBRARY_BEFORE_CONNECTOR_PACKS: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::AgentLibrary,
    label: "Agent Library before connector packs and governed write-back",
    owner_tables: &[
        "agent_library",
        "agent_library_heads",
        "agent_graph",
        "agent_graph_heads",
        "agent_component",
        "agent_component_heads",
        "agent_template",
        "agent_template_heads",
    ],
    data_lost: "its pre-ConnectorPack and governed-write-back Agent Library rows are \
                intentionally not upgraded",
    file_name: "agent_library.redb",
};

pub const AGENT_LIBRARY_BEFORE_MCP_CATALOG: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::AgentLibrary,
    label: "Agent Library before served MCP catalog authority",
    owner_tables: &[
        "agent_library",
        "agent_library_heads",
        "agent_graph",
        "agent_graph_heads",
        "agent_component",
        "agent_component_heads",
        "agent_template",
        "agent_template_heads",
        "connector_pack_heads",
        "connector_pack_members",
        "connector_pack_imports",
        "connector_pack_body_holders",
        "connector_pack_bindings",
        "decision_artifacts",
        "decision_records",
        "write_back_change_sets",
        "write_back_idempotency",
        "write_back_receipts",
        "write_back_receipt_heads",
    ],
    data_lost: "its rows require the explicit offline MCP catalog layout upgrade before normal open, or republishing after moving the file aside",
    file_name: "agent_library.redb",
};

/// `agent_library.redb` before the known concept ids and the concept lineage
/// edge store (MEDULLA-DURABLE-KERNEL-R094.7.1).
pub const AGENT_LIBRARY_BEFORE_CONCEPT_LINEAGE: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::AgentLibrary,
    label: "Agent Library before known concept ids and concept lineage edges",
    owner_tables: &[
        "agent_library",
        "agent_library_heads",
        "agent_graph",
        "agent_graph_heads",
        "agent_component",
        "agent_component_heads",
        "agent_template",
        "agent_template_heads",
        "connector_pack_heads",
        "connector_pack_members",
        "connector_pack_imports",
        "connector_pack_body_holders",
        "connector_pack_bindings",
        "mcp_catalog_configs",
        "mcp_catalog_scopes",
        "decision_artifacts",
        "decision_records",
        "write_back_change_sets",
        "write_back_idempotency",
        "write_back_receipts",
        "write_back_receipt_heads",
    ],
    data_lost: "none; an explicit offline layout upgrade is required. Normal open refuses this predecessor.",
    file_name: "agent_library.redb",
};

/// An Agent Library owner file from before the learned capability reward rows
/// (MEDULLA-DECISION-ENGINE-R172.5.1): it already has the concept tables.
pub const AGENT_LIBRARY_BEFORE_CAPABILITY_REWARD: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::AgentLibrary,
    label: "Agent Library before learned capability rewards",
    owner_tables: &[
        "agent_library",
        "agent_library_heads",
        "agent_graph",
        "agent_graph_heads",
        "agent_component",
        "agent_component_heads",
        "agent_template",
        "agent_template_heads",
        "connector_pack_heads",
        "connector_pack_members",
        "connector_pack_imports",
        "connector_pack_body_holders",
        "connector_pack_bindings",
        "mcp_catalog_configs",
        "mcp_catalog_scopes",
        "concept_ids",
        "concept_lineage_edges",
        "decision_artifacts",
        "decision_records",
        "write_back_change_sets",
        "write_back_idempotency",
        "write_back_receipts",
        "write_back_receipt_heads",
    ],
    data_lost: "none; an explicit offline layout upgrade is required. Normal open refuses this predecessor.",
    file_name: "agent_library.redb",
};

/// `agent_library.redb` before the durable retry-allowance table.
pub const AGENT_LIBRARY_BEFORE_RETRY_ALLOWANCES: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::AgentLibrary,
    label: "Agent Library before durable retry allowances",
    owner_tables: AGENT_LIBRARY_TABLES_BEFORE_RETRY_ALLOWANCES,
    data_lost: "none; an explicit offline layout upgrade is required. Normal open refuses this predecessor.",
    file_name: "agent_library.redb",
};

/// `blob.redb` before holder rows, retention and the cursor high-water mark.
pub const BLOB_BEFORE_HOLDERS: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::Blob,
    label: "blob store from before holder-scoped references",
    owner_tables: &["cas_chunks", "cas_blobs", "cas_refcount", "cas_uploads"],
    data_lost: "its chunks, manifests, reference counts and uploads are not migrated, \
                so media blobs referenced by graphs must be uploaded again",
    file_name: "blob.redb",
};

/// `sql.redb` before durable SQL source checkpoints. Normal open refuses it;
/// the explicit offline upgrader can preserve its catalog and rows.
pub const SQL_BEFORE_SOURCE_CHECKPOINTS: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::Sql,
    label: "SQL catalog store before durable source checkpoints",
    owner_tables: SQL_TABLES_BEFORE_DURABLE_ANN.split_at(18).0,
    data_lost: SQL_DATA_LOST,
    file_name: "sql.redb",
};

/// `sql.redb` before the maintained ANN authority's durable generations and
/// changed-row log, and the durable edge-index registrations (RF-019 /
/// EH-351 / EH-352).
pub const SQL_BEFORE_DURABLE_ANN: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::Sql,
    label: "SQL catalog store before durable ANN and edge index generations",
    owner_tables: SQL_TABLES_BEFORE_DURABLE_ANN,
    data_lost: SQL_DATA_LOST,
    file_name: "sql.redb",
};

/// `sql.redb` before named sequences: a `SERIAL` column took its values from
/// the table's rowid counter, and a named sequence lived beside that counter
/// under reserved keys. The offline upgrade creates `<table>_<column>_seq` for
/// every serial column, seeds its high mark from the old counter and moves the
/// named sequences into `__sql_sequences__` (MEDULLA-ENGINE-PARITY-R013.2).
pub const SQL_BEFORE_NAMED_SEQUENCES: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::Sql,
    label: "SQL catalog store before named sequences",
    owner_tables: SQL_TABLES_BEFORE_NAMED_SEQUENCES,
    data_lost: SQL_DATA_LOST,
    file_name: "sql.redb",
};

/// `sql.redb` before the trigger reaction ledger. The offline upgrade creates
/// the empty ledger table (MEDULLA-ENGINE-PARITY-R012.2).
pub const SQL_BEFORE_TRIGGER_REACTIONS: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::Sql,
    label: "SQL catalog store before the trigger reaction ledger",
    owner_tables: SQL_TABLES_BEFORE_TRIGGER_REACTIONS,
    data_lost: SQL_DATA_LOST,
    file_name: "sql.redb",
};

/// `sql.redb` before the materialized-view catalog. The offline upgrade creates
/// the empty catalog table (MEDULLA-ENGINE-PARITY-R014.1).
pub const SQL_BEFORE_MATVIEWS: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::Sql,
    label: "SQL catalog store before the materialized-view catalog",
    owner_tables: SQL_TABLES_BEFORE_MATVIEWS,
    data_lost: SQL_DATA_LOST,
    file_name: "sql.redb",
};

pub const GRAPH_SHARD_BEFORE_CURRENT_PLANS: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::GraphShard,
    label: "graph shard before private current-plan snapshots",
    owner_tables: GRAPH_SHARD_TABLES_BEFORE_CURRENT_PLANS,
    data_lost: "none after the explicit offline current-plan layout upgrade. Normal open refuses this predecessor.",
    file_name: "graph-*.redb",
};

pub const GRAPH_SHARD_BEFORE_RUN_CHECKPOINTS: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::GraphShard,
    label: "graph shard before private run checkpoints",
    owner_tables: GRAPH_SHARD_TABLES_BEFORE_RUN_CHECKPOINTS,
    data_lost: "none; an explicit offline layout upgrade is required. Normal open refuses this predecessor.",
    file_name: "graph-*.redb",
};

pub const GRAPH_SHARD_BEFORE_EFFECT_RECEIPTS: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::GraphShard,
    label: "graph shard before work-item effect receipts and admitted requests",
    owner_tables: GRAPH_SHARD_TABLES_BEFORE_EFFECT_RECEIPTS,
    data_lost: "none; run `store-upgrade` (the explicit offline layout upgrade). Normal open refuses this predecessor.",
    file_name: "graph-*.redb",
};

pub const GRAPH_SHARD_BEFORE_DECISION_CERTIFICATES: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::GraphShard,
    label: "graph shard before sealed coordinator-decision certificates",
    owner_tables: GRAPH_SHARD_TABLES_BEFORE_DECISION_CERTIFICATES,
    data_lost: "none; run `store-upgrade` (the explicit offline layout upgrade). Normal open refuses this predecessor.",
    file_name: "graph-*.redb",
};

pub const GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::GraphShard,
    label: "graph shard before the reservation tombstone removal",
    owner_tables: GRAPH_SHARD_TABLES_BEFORE_RESERVATION_TOMBSTONE_REMOVAL,
    data_lost: "none; run `store-upgrade` (the explicit offline layout upgrade). Normal open refuses this predecessor.",
    file_name: "graph-*.redb",
};

/// The logical schema revision of the graph-shard reservation table that `predecessor` froze:
/// 1 for every predecessor up to and including
/// [`GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL`], 2 for every predecessor declared after
/// it (the later predecessors take the then-current census). Every other layout is revision 1.
pub fn frozen_reservation_revision(predecessor: &LayoutPredecessor) -> u32 {
    let declared = layout_predecessors(OwnerLayout::GraphShard);
    let boundary = declared
        .iter()
        .position(|candidate| candidate == &GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL);
    let at = declared
        .iter()
        .position(|candidate| candidate == predecessor);
    match (at, boundary) {
        (Some(at), Some(boundary)) if at > boundary => 2,
        _ => 1,
    }
}

/// A graph shard file from before the write ledger. The offline upgrade creates both tables
/// empty.
pub const GRAPH_SHARD_BEFORE_WRITE_LEDGER: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::GraphShard,
    label: "graph shard before the per-graph write ledger and creator tables",
    owner_tables: GRAPH_SHARD_TABLES_BEFORE_WRITE_LEDGER,
    data_lost: "none; run `store-upgrade` (the explicit offline layout upgrade). Normal open refuses this predecessor.",
    file_name: "graph-*.redb",
};

/// A graph shard file from before the WorkItem transition ledger. The offline upgrade creates the
/// table empty, so history starts at the first write after the upgrade.
pub const GRAPH_SHARD_BEFORE_WORK_ITEM_TRANSITIONS: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::GraphShard,
    label: "graph shard before the WorkItem transition ledger",
    owner_tables: GRAPH_SHARD_TABLES_BEFORE_WORK_ITEM_TRANSITIONS,
    data_lost: "none; run `store-upgrade` (the explicit offline layout upgrade). Normal open refuses this predecessor.",
    file_name: "graph-*.redb",
};

/// A graph shard file from before the observer event log. The offline upgrade creates the table
/// empty, so the log starts at the first event after the upgrade.
pub const GRAPH_SHARD_BEFORE_OBSERVER_EVENTS: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::GraphShard,
    label: "graph shard before the tenant observer event log",
    owner_tables: GRAPH_SHARD_TABLES_BEFORE_OBSERVER_EVENTS,
    data_lost: "none; run `store-upgrade` (the explicit offline layout upgrade). Normal open refuses this predecessor.",
    file_name: "graph-*.redb",
};

pub const GRAPH_SHARD_BEFORE_ENRICHMENT: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::GraphShard,
    label: "graph shard before repository enrichment budgets and supersession",
    owner_tables: GRAPH_SHARD_TABLES_BEFORE_ENRICHMENT,
    data_lost: "its graph rows require the explicit offline enrichment layout upgrade before normal open, or re-ingestion after moving the file aside",
    file_name: "graph-*.redb",
};

pub const GRAPH_SHARD_BEFORE_POLICY_REVISIONS: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::GraphShard,
    label: "graph shard before repository enrichment policy revisions",
    owner_tables: GRAPH_SHARD_TABLES_BEFORE_POLICY_REVISIONS,
    data_lost: "its graph rows require re-ingestion after moving the file aside; the offline enrichment upgrade only accepts the exact pre-enrichment layout",
    file_name: "graph-*.redb",
};

pub const GRAPH_SHARD_BEFORE_AUDIT_REQUESTS: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::GraphShard,
    label: "graph shard before the operation audit-append idempotency index",
    owner_tables: GRAPH_SHARD_TABLES_BEFORE_AUDIT_REQUESTS,
    data_lost: "its graph rows require the explicit offline audit-request-index layout upgrade before normal open, or re-ingestion after moving the file aside",
    file_name: "graph-*.redb",
};

/// A graph shard file from before the background node-payload scrub (EH-384;
/// operator ruling: existing graph data is disposable).
pub const GRAPH_SHARD_BEFORE_STORAGE_SCRUB: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::GraphShard,
    label: "graph shard store before the background node-payload scrub",
    owner_tables: GRAPH_SHARD_TABLES_BEFORE_STORAGE_SCRUB,
    data_lost: "its graphs are not migrated; re-ingest the sources",
    file_name: "graph-*.redb",
};

/// A semantic index owner file from before the promotion-gate records.
pub const SEMANTIC_INDEX_BEFORE_PROMOTION: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::SemanticIndex,
    label: "semantic index before promotion-gate records",
    owner_tables: SEMANTIC_INDEX_TABLES_BEFORE_PROMOTION,
    data_lost: "none; an explicit offline layout upgrade is required. Normal open refuses this predecessor.",
    file_name: "semantic_*.redb",
};

/// An Rbac owner file from before the profile-use grant records.
pub const RBAC_BEFORE_PROFILE_GRANTS: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::Rbac,
    label: "rbac before profile-use grant records",
    owner_tables: RBAC_TABLES_BEFORE_PROFILE_GRANTS,
    data_lost: "none; an explicit offline layout upgrade is required. Normal open refuses this predecessor.",
    file_name: "rbac.redb",
};

/// An Rbac owner file from before the data product records.
pub const RBAC_BEFORE_DATA_PRODUCTS: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::Rbac,
    label: "rbac before data product records",
    owner_tables: RBAC_TABLES_BEFORE_DATA_PRODUCTS,
    data_lost: "none; an explicit offline layout upgrade is required. Normal open refuses this predecessor.",
    file_name: "rbac.redb",
};

/// A Kv owner file from before the cache's cold rung became a `kv` namespace. The upgrade
/// deletes the `eg_kvcache_cold` table.
pub const KV_BEFORE_NAMESPACE_COLD: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::Kv,
    label: "kv store before the KV-cache cold rung moved into a kv namespace",
    owner_tables: KV_TABLES_BEFORE_NAMESPACE_COLD,
    data_lost: "the rows of the retired eg_kvcache_cold table, which only held cache bytes the cache rebuilds on a miss; an explicit offline layout upgrade is required. Normal open refuses this predecessor.",
    file_name: "kv.redb",
};

/// A Jobs owner file from before the analytics-job machine. The upgrade converts every record
/// of `analytics_jobs` to the machine shape and stores it in `analytics_job_records`.
pub const JOBS_BEFORE_JOB_MACHINE: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::Jobs,
    label: "jobs before the analytics job machine",
    owner_tables: JOBS_TABLES_BEFORE_JOB_MACHINE,
    data_lost: "none; an explicit offline layout upgrade is required. Normal open refuses this predecessor.",
    file_name: "jobs.redb",
};

/// A Jobs owner file from before the per-queue task totals and oldest-enqueue index. The
/// upgrade creates both tables empty; a task enqueued before them does not exist, because the
/// enqueue path refused without them.
pub const JOBS_BEFORE_TASK_QUEUE: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::Jobs,
    label: "jobs before the ingest task queue totals",
    owner_tables: JOBS_TABLES_BEFORE_TASK_QUEUE,
    data_lost: "none; an explicit offline layout upgrade is required. Normal open refuses this predecessor.",
    file_name: "jobs.redb",
};

/// A Jobs owner file from before the ingest dead-letter table. The upgrade creates it empty.
pub const JOBS_BEFORE_TASK_DEAD_LETTER: LayoutPredecessor = LayoutPredecessor {
    layout: OwnerLayout::Jobs,
    label: "jobs before the ingest dead-letter table",
    owner_tables: JOBS_TABLES_BEFORE_TASK_DEAD_LETTER,
    data_lost: "none; an explicit offline layout upgrade is required. Normal open refuses this predecessor.",
    file_name: "jobs.redb",
};

/// Every predecessor of `layout` this build refuses by name, oldest first.
///
/// Exhaustive on purpose: a new layout must state that it has none.
pub fn layout_predecessors(layout: OwnerLayout) -> &'static [LayoutPredecessor] {
    match layout {
        OwnerLayout::AgentLibrary => &[
            AGENT_LIBRARY_BEFORE_CONNECTOR_PACKS,
            AGENT_LIBRARY_BEFORE_MCP_CATALOG,
            AGENT_LIBRARY_BEFORE_CONCEPT_LINEAGE,
            AGENT_LIBRARY_BEFORE_CAPABILITY_REWARD,
            AGENT_LIBRARY_BEFORE_RETRY_ALLOWANCES,
        ],
        OwnerLayout::Blob => &[BLOB_BEFORE_HOLDERS],
        OwnerLayout::SemanticIndex => &[SEMANTIC_INDEX_BEFORE_PROMOTION],
        OwnerLayout::Sql => &[
            SQL_BEFORE_SOURCE_CHECKPOINTS,
            SQL_BEFORE_DURABLE_ANN,
            SQL_BEFORE_NAMED_SEQUENCES,
            SQL_BEFORE_TRIGGER_REACTIONS,
            SQL_BEFORE_MATVIEWS,
        ],
        OwnerLayout::Rbac => &[RBAC_BEFORE_PROFILE_GRANTS, RBAC_BEFORE_DATA_PRODUCTS],
        OwnerLayout::Kv => &[KV_BEFORE_NAMESPACE_COLD],
        OwnerLayout::Jobs => &[
            JOBS_BEFORE_JOB_MACHINE,
            JOBS_BEFORE_TASK_QUEUE,
            JOBS_BEFORE_TASK_DEAD_LETTER,
        ],
        OwnerLayout::LedgerOnly
        | OwnerLayout::Statechart
        | OwnerLayout::TimeSeries
        | OwnerLayout::PathIndex
        | OwnerLayout::RequestReplay
        | OwnerLayout::VizProvenance
        | OwnerLayout::ColdTier
        | OwnerLayout::TenantCatalog
        | OwnerLayout::NodeInfo
        | OwnerLayout::ClusterHierarchy
        | OwnerLayout::BranchRegistry
        | OwnerLayout::RetrievalState
        | OwnerLayout::SchedulerConfig
        | OwnerLayout::GraphSourceBindings
        | OwnerLayout::ObserveStartup => &[],
        OwnerLayout::GraphShard => &[
            GRAPH_SHARD_BEFORE_STORAGE_SCRUB,
            GRAPH_SHARD_BEFORE_ENRICHMENT,
            GRAPH_SHARD_BEFORE_POLICY_REVISIONS,
            GRAPH_SHARD_BEFORE_AUDIT_REQUESTS,
            GRAPH_SHARD_BEFORE_CURRENT_PLANS,
            GRAPH_SHARD_BEFORE_RUN_CHECKPOINTS,
            GRAPH_SHARD_BEFORE_EFFECT_RECEIPTS,
            GRAPH_SHARD_BEFORE_DECISION_CERTIFICATES,
            GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL,
            GRAPH_SHARD_BEFORE_WRITE_LEDGER,
            GRAPH_SHARD_BEFORE_WORK_ITEM_TRANSITIONS,
            GRAPH_SHARD_BEFORE_OBSERVER_EVENTS,
        ],
    }
}

/// The graph shard layouts of engines that kept no engine record in the data directory
/// (`MEDULLA-DURABLE-KERNEL-R862.20`). The list is closed: a layout that is declared a predecessor
/// from here on belongs to an engine that keeps the record.
pub const GRAPH_SHARDS_WITHOUT_ENGINE_RECORD: [&LayoutPredecessor; 12] = [
    &GRAPH_SHARD_BEFORE_STORAGE_SCRUB,
    &GRAPH_SHARD_BEFORE_ENRICHMENT,
    &GRAPH_SHARD_BEFORE_POLICY_REVISIONS,
    &GRAPH_SHARD_BEFORE_AUDIT_REQUESTS,
    &GRAPH_SHARD_BEFORE_CURRENT_PLANS,
    &GRAPH_SHARD_BEFORE_RUN_CHECKPOINTS,
    &GRAPH_SHARD_BEFORE_EFFECT_RECEIPTS,
    &GRAPH_SHARD_BEFORE_DECISION_CERTIFICATES,
    &GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL,
    &GRAPH_SHARD_BEFORE_WRITE_LEDGER,
    &GRAPH_SHARD_BEFORE_WORK_ITEM_TRANSITIONS,
    &GRAPH_SHARD_BEFORE_OBSERVER_EVENTS,
];

/// Every layout, in registry order.
pub const ALL_LAYOUTS: [OwnerLayout; 23] = [
    OwnerLayout::LedgerOnly,
    OwnerLayout::Rbac,
    OwnerLayout::Jobs,
    OwnerLayout::Statechart,
    OwnerLayout::TimeSeries,
    OwnerLayout::Kv,
    OwnerLayout::Blob,
    OwnerLayout::SemanticIndex,
    OwnerLayout::Sql,
    OwnerLayout::PathIndex,
    OwnerLayout::RequestReplay,
    OwnerLayout::VizProvenance,
    OwnerLayout::ColdTier,
    OwnerLayout::TenantCatalog,
    OwnerLayout::NodeInfo,
    OwnerLayout::ClusterHierarchy,
    OwnerLayout::GraphShard,
    OwnerLayout::AgentLibrary,
    OwnerLayout::BranchRegistry,
    OwnerLayout::RetrievalState,
    OwnerLayout::SchedulerConfig,
    OwnerLayout::GraphSourceBindings,
    OwnerLayout::ObserveStartup,
];

/// The digest each layout had when its lineage was last declared, hex.
///
/// A closed contract pin, not a baseline: when a layout changes, this pin and
/// that layout's [`layout_predecessors`] change together, in the commit that
/// changes the layout.
pub fn pinned_layout_digest(layout: OwnerLayout) -> &'static str {
    match layout {
        OwnerLayout::LedgerOnly => {
            "9faad03bf787a2a893618b7a8b386de30bdd5b4e09f3930448040c3e47c59e3e"
        }
        OwnerLayout::Rbac => "debb4879c476463b839ebefc1353e53e8af5649fe206f0e27a831b717239e6ca",
        OwnerLayout::Jobs => "313e863a75ffa34576a66f5e898d0c60970ea9662b59ff9f9b879c019083a077",
        OwnerLayout::Statechart => {
            "d8ab661d50af9249a342a101537f0ef92c13df6808b5fd149c037d8587cff8a7"
        }
        OwnerLayout::TimeSeries => {
            "5f2b379c6ea02f36f38bcfd2fd8f6277e5174467f3c81b309fffdf87ec1a1581"
        }
        OwnerLayout::Kv => "780b5f5043351e7ea9639fc74acfaf0d12f0ef5f3a98b0e33309d1d63ab482b0",
        OwnerLayout::Blob => "982e463fd13db3ec48fbdda77249ecaefed3b9174276c61ac7cd2eb206c47d6b",
        OwnerLayout::SemanticIndex => {
            "b2cdb28a67aab60a08142133a035765520c6ba94a1a2921aafca0ed9bc000bac"
        }
        OwnerLayout::Sql => "d42db6158014d1bb452531bcacc1896bbefe3f7e4f444ed3b085ff3b0272e16e",
        OwnerLayout::PathIndex => {
            "c79d89a41ad97d55cf35238ca8706db8c958923624de068a430c3bca72656df9"
        }
        OwnerLayout::RequestReplay => {
            "ccb7051fef1a624274939944f7af9ee0f3ee03eee062794eeaf105d1c6117809"
        }
        OwnerLayout::VizProvenance => {
            "57e566cd7fae6e67c83778cb50423130b8c250c2ce58dd3e93f5b203151661d3"
        }
        OwnerLayout::ColdTier => "9170bbb3960d0eddb71c4b080878abcb4440698472124911e78125aa6f3931ad",
        OwnerLayout::TenantCatalog => {
            "01b945d16fa187e69ca3dd5777a27066310b64a8b351380af1ba810f5dcd57aa"
        }
        OwnerLayout::NodeInfo => "02e5ca262822f4de0a1507780b2e908e605655d3a758e78c2a75f205ffa80347",
        OwnerLayout::ClusterHierarchy => {
            "0561a2a2ae13f067bf01a4c94d6cbaeb280aaefa56c68036a1f01da92cba8431"
        }
        OwnerLayout::GraphShard => {
            "29b88c15ed16006ab3807fa13910b02e0f4099d517db27705c6c76dee8fe16a9"
        }
        OwnerLayout::AgentLibrary => {
            "2c95246c25f5f9a59f05d2edff2b374c369b9260c4cd704ddfbc1837182ff3a5"
        }
        OwnerLayout::BranchRegistry => {
            "f8b3f0bc54cc11357787200c0091ebf8ccd7ae67af7fbea1930837e1d24019b4"
        }
        OwnerLayout::RetrievalState => {
            "3002bba378ed03980325c554c27a2f2dd410e9367372226db9173cf154d69575"
        }
        OwnerLayout::SchedulerConfig => {
            "97acfc221cd0d7749bf81e0e9231ae1fc56dd07e14a5face8568f646a066c589"
        }
        OwnerLayout::GraphSourceBindings => {
            "aa723edf2bfb1a030d21222486dcf1c950593a7a43fa155ff33fe8bf3e9b46f2"
        }
        OwnerLayout::ObserveStartup => {
            "fa72d8911718ceaac7b64a605cbc01bf027dd93980f79c5e845082ac52b0130b"
        }
    }
}

/// `layout`'s compiled digest, lowercase hex, as [`pinned_layout_digest`]
/// spells it.
pub fn layout_digest_hex(layout: OwnerLayout) -> String {
    layout
        .digest()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The lineage chokepoint: accept a current manifest, refuse a declared
/// predecessor by name, and report any other digest as unknown -- possibly
/// corrupt or written by another build -- rather than as a predecessor.
pub fn validate_against_lineage(manifest: &OwnerManifest) -> Result<(), String> {
    let Err(error) = manifest.validate_current() else {
        return Ok(());
    };
    if let Some(predecessor) = layout_predecessors(manifest.layout)
        .iter()
        .find(|predecessor| predecessor.matches(manifest))
    {
        return Err(predecessor.refusal(None));
    }
    if manifest.schema_version == STORAGE_KERNEL_SCHEMA_VERSION
        && manifest.layout_digest != manifest.layout.digest()
    {
        return Err(format!(
            "OWNER_STORE_FORMAT_UNKNOWN: the {} store's layout digest is not in this build's \
             lineage; the file may be corrupt or written by another build ({error})",
            manifest.layout.canonical_name()
        ));
    }
    Err(error)
}

/// Run the lineage check on a read-only open of `path` before anything opens
/// it for write. A file that cannot be inspected read-only is left to the
/// normal open, which is the authority on what is wrong with it.
pub(crate) fn refuse_lineage_file(path: &Path, layout: OwnerLayout) -> Result<(), String> {
    // A writable open changes bytes, so another store format, and a damaged one, is refused before
    // it.
    stored_format(path, false)?.map_or(Ok(()), admit_format)?;
    for predecessor in layout_predecessors(layout) {
        crate::owner::persisted_layout::refuse_known_predecessor(path, predecessor)?;
    }
    Ok(())
}

/// The operator documentation of every layout's format history, rendered from
/// this registry on demand and never committed (MEDULLA-SDLC-R020.1):
/// `cargo run -p medulla-storage --example gen_owner_store_formats` prints it.
pub fn render_owner_store_formats() -> String {
    let mut out = String::from(
        "# Owner-store formats\n\n\
         Rendered from `crates/medulla-storage/src/owner/lineage.rs` by \
         `cargo run -p medulla-storage --example gen_owner_store_formats`.\n\n\
         Every durable owner file records the digest of its exact table layout. A file whose \
         layout is a declared predecessor below is refused on ordinary open with the named \
         error. SQL and immediate pre-MCP Agent Library predecessors have explicit offline, data-preserving upgrades. \
         GraphShard also supports these upgrades for pre-enrichment, immediate pre-audit-request-index and pre-current-plan predecessors. \
         Other predecessors require moving files aside and recreating them. Any other digest is refused as `OWNER_STORE_FORMAT_UNKNOWN`.\n\n\
         | Store | Current layout digest | Refused predecessors |\n|---|---|---|\n",
    );
    for layout in ALL_LAYOUTS {
        let predecessors = layout_predecessors(layout);
        let refused = if predecessors.is_empty() {
            "none".to_string()
        } else {
            let codes: std::collections::BTreeSet<String> = predecessors
                .iter()
                .map(|predecessor| format!("`{}`", predecessor.error_code()))
                .collect();
            codes.into_iter().collect::<Vec<_>>().join(", ")
        };
        out.push_str(&format!(
            "| `{}` | `{}` | {} |\n",
            layout.canonical_name(),
            layout_digest_hex(layout),
            refused
        ));
    }
    for layout in ALL_LAYOUTS {
        let predecessors = layout_predecessors(layout);
        for (index, predecessor) in predecessors.iter().enumerate() {
            let previous = index.checked_sub(1).map(|index| &predecessors[index]);
            out.push_str(&format!(
                "\n## `{code}`: {label}\n\n- Store file: `{file}`\n- Refused generation: {label}\n\
                 - Data lost: {lost}\n- Tables: {tables}\n\
                 - Removal step: {removal}\n",
                code = predecessor.error_code(),
                file = predecessor.file_name,
                label = predecessor.label,
                lost = render_predecessor_prose(predecessor.data_lost),
                tables = render_predecessor_tables(predecessor, previous),
                removal = render_predecessor_prose(
                    &crate::owner::offline_upgrade::render_removal_step(predecessor),
                ),
            ));
        }
    }
    out.push_str(&crate::owner::offline_upgrade::render_offline_upgrade_procedure());
    out
}

/// Separate independent operator clauses without changing persisted lineage data.
pub fn render_predecessor_prose(text: &str) -> String {
    text.replace("; ", ". ")
        .replace(", or ", ". Alternatively, ")
        .replace(", so ", ". Thus, ")
}

/// Describe inherited table sets once; additions do not imply manifest ordering.
pub fn render_predecessor_tables(
    predecessor: &LayoutPredecessor,
    previous: Option<&LayoutPredecessor>,
) -> String {
    let shared = previous.filter(|previous| {
        previous.layout == predecessor.layout
            && previous
                .owner_tables
                .iter()
                .all(|table| predecessor.owner_tables.contains(table))
    });
    let tables = predecessor
        .owner_tables
        .iter()
        .filter(|table| shared.is_none_or(|previous| !previous.owner_tables.contains(table)))
        .map(|table| format!("`{table}`"))
        .collect::<Vec<_>>()
        .join(", ");
    match shared {
        Some(previous) if tables.is_empty() => {
            format!("Same table set as **{}** above.", previous.label)
        }
        Some(previous) => format!(
            "Same table set as **{}** above. Added tables: {tables}.",
            previous.label
        ),
        None => tables,
    }
}
