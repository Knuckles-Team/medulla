//! Sole physical-state authority for the medulla workspace.
//!
//! [`StorageKernel`] alone opens and identifies durable stores, owns the
//! closed physical owner-table registry, issues scoped read, snapshot and write
//! capabilities, and validates adoption, backup, restore and recovery. No
//! server handler, domain crate, provider, sidecar, or wrapper may open a
//! database or become a second physical authority.
//!
//! Writes are reachable only through [`MutationOwnerAuthority`], the move-once
//! token [`StorageKernel::into_read_and_mutation_authority`] issues exactly
//! once per kernel. No code outside this crate can name one otherwise, so no
//! domain crate can obtain a write capability.

#[cfg(feature = "object-archive")]
pub mod object;

#[cfg(not(any(test, feature = "test-support")))]
mod capability;
#[cfg(any(test, feature = "test-support"))]
pub mod capability;
#[cfg(not(any(test, feature = "test-support")))]
mod kernel;
#[cfg(any(test, feature = "test-support"))]
pub mod kernel;
#[cfg(not(any(test, feature = "test-support")))]
mod owner;
#[cfg(any(test, feature = "test-support"))]
pub mod owner;
#[cfg(not(any(test, feature = "test-support")))]
mod physical;
#[cfg(any(test, feature = "test-support"))]
pub mod physical;
#[cfg(not(any(test, feature = "test-support")))]
mod recovery;
#[cfg(any(test, feature = "test-support"))]
pub mod recovery;
#[cfg(not(any(test, feature = "test-support")))]
mod scoped;
#[cfg(any(test, feature = "test-support"))]
pub mod scoped;

/// Test-only forwarders for `medulla-storage-tests`; absent from production builds.
#[cfg(any(test, feature = "test-support"))]
pub mod test_access;

pub use capability::{OwnerPayloadRetirement, PhysicalWriteCapability, ScopedRead, ScopedSnapshot};
pub use kernel::{MutationOwnerAuthority, StorageKernel, StoreOpenOptions};
pub use owner::agent_library_upgrade::OwnerLayoutUpgradeReport;
pub use owner::agent_library_upgrade::{
    inspect_agent_library_concept_lineage_upgrade, inspect_agent_library_mcp_catalog_upgrade,
    inspect_graph_shard_upgrade, upgrade_agent_library_concept_lineage,
    upgrade_agent_library_mcp_catalog, upgrade_graph_shard, AgentLibraryInspectionOptions,
    AgentLibraryUpgradeReport, GraphShardInspectionOptions, GraphShardSource,
    GraphShardUpgradeReport, ValidatedAgentLibraryUpgrade, ValidatedGraphShardUpgrade,
};
pub use owner::blob_shared::{
    BlobSharedRead, BlobSharedServiceHandle, BlobSharedServiceVerifier, BlobSharedTable,
    BlobSharedWrite, CasChunkRows, CasRefcountRows,
};
pub use owner::domain::{
    AgentLibraryOwner, BlobOwner, BranchRegistryOwner, ClusterHierarchyOwner, ColdTierOwner,
    GraphShardOwner, GraphSourceBindingsOwner, JobsOwner, KvOwner, LedgerOnlyOwner, NodeInfoOwner,
    ObserveStartupOwner, OwnerDomain, PathIndexOwner, RbacOwner, RequestReplayOwner,
    RetrievalStateOwner, SchedulerConfigOwner, SemanticIndexOwner, SqlOwner, StatechartOwner,
    TenantCatalogOwner, TimeSeriesOwner, VizProvenanceOwner,
};
pub use owner::grant::{AuthenticatedScopeGrant, ScopeGrantVerifier};
pub use owner::graph_rows::{
    export_graph_table_rows, visit_graph_scoped_tables, GraphTableVisitor, TableRows,
    PAGED_GRAPH_TABLES,
};
pub use owner::graph_shard::{
    MATVIEWS, MATVIEW_OPERATOR_STATE, PLAN_MATVIEWS, SERIES_CHUNKS, SERIES_META,
    SERIES_PROJECTION_STATE,
};
pub use owner::graph_source_bindings::GRAPH_SOURCE_BINDINGS;
pub use owner::handle::OwnedStoreHandle;
pub use owner::identity::PhysicalStoreIdentity;
pub use owner::layout::OwnerLayout;
pub use owner::lineage::{
    layout_digest_hex, layout_predecessors, pinned_layout_digest, render_owner_store_formats,
    AGENT_LIBRARY_BEFORE_CAPABILITY_REWARD, AGENT_LIBRARY_BEFORE_CONCEPT_LINEAGE,
    AGENT_LIBRARY_BEFORE_CONNECTOR_PACKS, AGENT_LIBRARY_BEFORE_MCP_CATALOG,
    AGENT_LIBRARY_BEFORE_RETRY_ALLOWANCES, ALL_LAYOUTS, BLOB_BEFORE_HOLDERS,
    GRAPH_SHARD_BEFORE_AUDIT_REQUESTS, GRAPH_SHARD_BEFORE_DECISION_CERTIFICATES,
    GRAPH_SHARD_BEFORE_EFFECT_RECEIPTS, GRAPH_SHARD_BEFORE_ENRICHMENT, JOBS_BEFORE_JOB_MACHINE,
    KV_BEFORE_NAMESPACE_COLD, RBAC_BEFORE_DATA_PRODUCTS, RBAC_BEFORE_PROFILE_GRANTS,
    SEMANTIC_INDEX_BEFORE_PROMOTION, SQL_BEFORE_MATVIEWS, SQL_BEFORE_NAMED_SEQUENCES,
    SQL_BEFORE_SOURCE_CHECKPOINTS, SQL_BEFORE_TRIGGER_REACTIONS,
};
pub use owner::offline_upgrade::problems::Problems;
pub use owner::offline_upgrade::{
    classify_owner_store_format, classify_recovered_owner_store_format, graph_shard_holds_nodes,
    offline_upgrades_for, registered_offline_upgrade, InspectedStoreUpgrade, OfflineStoreUpgrade,
    OfflineUpgradeInspectionOptions, OwnerStoreFormat, RecoveredFormat, UnreadStore,
    OFFLINE_STORE_UPGRADES, OFFLINE_UPGRADE_APPLY_COMMAND, OFFLINE_UPGRADE_INSPECT_COMMAND,
};
pub use owner::persisted_layout::{
    create_predecessor_owner_file, reduce_to_predecessor, refuse_known_predecessor,
    write_fixture_rows, LayoutPredecessor,
};
pub use owner::registry::{
    declared_table_names, owner_table_names, AGENT_COMPONENT_HEADS, AGENT_COMPONENT_REVISIONS,
    AGENT_GRAPH_HEADS, AGENT_GRAPH_REVISIONS, AGENT_LIBRARY_HEADS, AGENT_LIBRARY_REVISIONS,
    AGENT_TEMPLATE_HEADS, AGENT_TEMPLATE_REVISIONS, ANN_CODES, CAPABILITY_REWARD, CONCEPT_IDS,
    CONCEPT_LINEAGE_EDGES, CONNECTOR_PACK_BINDINGS, CONNECTOR_PACK_BODY_HOLDERS,
    CONNECTOR_PACK_HEADS, CONNECTOR_PACK_IMPORTS, CONNECTOR_PACK_MEMBERS, DECISION_ARTIFACTS,
    DECISION_RECORDS, DECISION_RETRY_ALLOWANCES, MCP_CATALOG_CONFIGS, MCP_CATALOG_SCOPES,
    SEMANTIC_ANN, SEMANTIC_AUTH_RECEIPTS, SEMANTIC_BINDINGS, SEMANTIC_CHECKPOINTS,
    SEMANTIC_CHECKPOINT_HEADS, SEMANTIC_DEAD_LETTERS, SEMANTIC_EMBEDDING_VERSION_TAGS,
    SEMANTIC_GRAPH_PROJECTIONS, SEMANTIC_HEADS, SEMANTIC_LEXICAL, SEMANTIC_MODALITY_CHECKS,
    SEMANTIC_POINTERS, SEMANTIC_PROMOTION_VERDICTS, SEMANTIC_SOURCE_PROGRESS, SEMANTIC_SQL_SOURCES,
    SEMANTIC_STAGES, SEMANTIC_STAGE_RECEIPTS, SEMANTIC_STATES, SEMANTIC_TOMBSTONES,
    SEMANTIC_VECTORS, SERIAL_SEQUENCE_CACHE, SERIAL_SEQUENCE_INCREMENT, SERIAL_SEQUENCE_START,
    SQL_ANN_DIRTY, SQL_ANN_GENERATIONS, SQL_BOOTSTRAP_RESOURCE, SQL_EDGE_INDEXES, SQL_MATVIEWS,
    SQL_SEQUENCES, SQL_SOURCE_AUTHORITY, SQL_SOURCE_CHECKPOINTS, SQL_TRIGGER_REACTIONS,
    WRITE_BACK_CHANGE_SETS, WRITE_BACK_IDEMPOTENCY, WRITE_BACK_RECEIPTS, WRITE_BACK_RECEIPT_HEADS,
};
pub use owner::retrieval_state::DOC_STATE;
pub use owner::row_key::{
    is_control_scope, owner_row_key, reserved_control_graph, OwnerRowScope, OwnerRowScopeStart,
    RowKey, GRAPH_SHARD_CONTROL_GRAPH, GRAPH_SHARD_TENANT,
};
pub use owner::scheduler_config::SCHEDULER_CONFIG;
pub use owner::sql_checkpoint_upgrade::{
    inspect_sql_ann_dirty_upgrade, inspect_sql_ann_generation_upgrade, inspect_sql_matview_upgrade,
    inspect_sql_named_sequence_upgrade, inspect_sql_source_checkpoint_upgrade,
    inspect_sql_trigger_reaction_upgrade, upgrade_sql_ann_dirty, upgrade_sql_ann_generations,
    upgrade_sql_matviews, upgrade_sql_named_sequences, upgrade_sql_source_checkpoints,
    upgrade_sql_trigger_reactions, SqlSourceCheckpointInspectionOptions,
    SqlSourceCheckpointUpgradeReport, ValidatedSqlSourceCheckpointUpgrade,
};
pub use owner::table_api::*;
pub use physical::binding::ledger_scope_key;
pub use physical::manifest::OwnerManifestDigest;
pub use physical::open_stores::{open_stores, unclosed_stores, OpenStore};
pub use physical::root::OpenReport;
pub use recovery::adopt::{
    adopt_recovery, adopt_staged_mutation_store, classify_recovery_store,
    inspect_staged_mutation_store, open_recovery, ClassifiedRecoveryStore, RecoveryExpectation,
    ValidatedPlainRecoveryStore, ValidatedRecoveryStore, ValidatedStagedMutationStore,
};
#[cfg(feature = "object-archive")]
pub use recovery::archiver::{
    archive_store_pass, last_committed_sequences, ArchivePassReport, ArchivePolicy, ArchiveSegment,
};
pub use recovery::authority::{
    rebind_copied_store, rebind_verified_copy, store_closed_cleanly, store_open_skips_the_scan,
    store_root_is_current,
};
pub use recovery::backup::{
    backup_recovery_store, recovery_store_data_fingerprint, recovery_store_fingerprint,
};
pub use recovery::contents::{ShardContents, TABLES_NOT_MOVED};
pub use recovery::evidence::{
    backup_strict_recovery_store, prove_scope_bindings_reanchored_read_only,
    strict_recovery_evidence, strict_recovery_evidence_read_only, StrictRecoveryEvidence,
    StrictTableEvidence,
};
pub use recovery::receipts::receipts_no_earlier_release_reads;
pub use recovery::semantic_merge::{
    merge_semantic_owner_files, prove_semantic_owner_partition_read_only,
    prove_semantic_owner_union_read_only, SemanticOwnerMergeEvidence,
};
pub use recovery::validate::{
    validate_bundle_file_read_only, validate_recovery_store, validate_recovery_store_read_only,
};
pub use scoped::{
    OwnerReadTable, ScopeRow, ScopedOwnerTable, ScopedOwnerTableMut, ScopedTable, ScopedTableMut,
};
