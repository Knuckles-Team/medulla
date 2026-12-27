//! The frozen facts of earlier owner-store layouts: the table names each
//! declared and the layout digest it was written under. Pure data;
//! `medulla-storage` builds its lineage registry from it.

/// The previous Agent Library layout, before served MCP catalog authority rows.
pub const AGENT_LIBRARY_PRE_MCP_CATALOG_DIGEST: [u8; 32] = [
    0x7e, 0xa9, 0xbc, 0xde, 0x54, 0xe8, 0x96, 0x1c, 0xed, 0xaa, 0x58, 0x6b, 0x35, 0x20, 0xf8, 0x90,
    0x10, 0x0c, 0x5f, 0x53, 0xf9, 0xf5, 0xf9, 0x57, 0x4a, 0x30, 0xde, 0xa0, 0x2c, 0x88, 0x24, 0x45,
];

/// The frozen layout digest of [`AGENT_LIBRARY_BEFORE_CONCEPT_LINEAGE`]: the
/// Agent Library pin before the `concept_ids` and `concept_lineage_edges` tables.
pub const AGENT_LIBRARY_PRE_CONCEPT_LINEAGE_DIGEST: [u8; 32] = [
    0xe1, 0x12, 0xd8, 0x11, 0x8e, 0x4e, 0x62, 0xb0, 0x02, 0x79, 0x9b, 0x84, 0xbb, 0xa8, 0xc6, 0x91,
    0x62, 0xe4, 0x77, 0x07, 0x18, 0x61, 0xa8, 0x1d, 0x38, 0x93, 0x27, 0x77, 0x36, 0x72, 0x7e, 0xa0,
];

/// The frozen layout digest of [`AGENT_LIBRARY_BEFORE_CAPABILITY_REWARD`]: the
/// Agent Library pin before the `capability_reward` table: the layout with the
/// concept tables and no reward table.
pub const AGENT_LIBRARY_PRE_CAPABILITY_REWARD_DIGEST: [u8; 32] = [
    0x71, 0x0c, 0xe7, 0x43, 0xbc, 0x15, 0xde, 0x6a, 0x15, 0xe7, 0x65, 0x3e, 0x87, 0x3c, 0xa2, 0xbc,
    0xfd, 0xa3, 0x7d, 0x60, 0x02, 0x80, 0x70, 0x6b, 0x33, 0xc0, 0x0f, 0x8b, 0xdb, 0x90, 0x9e, 0x88,
];

/// The Agent Library table set immediately before the durable retry-allowance
/// table (MEDULLA-DECISION-ENGINE-R113.3.1.1).
pub const AGENT_LIBRARY_TABLES_BEFORE_RETRY_ALLOWANCES: &[&str] = &[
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
    "capability_reward",
];

/// The frozen layout digest of `agent_library.redb` before the durable
/// retry-allowance table: the digest of the layout that has the concept tables
/// and the capability reward table and no retry-allowance table.
pub const AGENT_LIBRARY_PRE_RETRY_ALLOWANCES_DIGEST: [u8; 32] = [
    0xab, 0x99, 0xeb, 0x3e, 0x0a, 0xc4, 0xdc, 0xa9, 0xcc, 0x78, 0x2d, 0xab, 0xc8, 0xea, 0x9c, 0x92,
    0xf9, 0xf9, 0xe0, 0x43, 0x67, 0x8c, 0xf1, 0xa2, 0x5c, 0x8c, 0x8d, 0x34, 0xc6, 0x7c, 0x3f, 0x64,
];

/// The SQL owner tables of the layout before durable ANN generations, oldest
/// first. The layout before source checkpoints is exactly its first 18.
pub const SQL_TABLES_BEFORE_DURABLE_ANN: &[&str] = &[
    "__sql_catalog__",
    "__sql_functions__",
    "__sql_ann_indexes__",
    "__sql_secondary_indexes__",
    "__sql_secondary_index_entries__",
    "__sql_hypertables__",
    "__sql_source_authority__",
    "__sql_views__",
    "__sql_extensions__",
    "__sql_rows__",
    "__sql_seq__",
    "__sql_schema_catalog_versions__",
    "__sql_schema_versions__",
    "__sql_schema_migrations__",
    "__sql_schema_migration_order__",
    "__sql_schema_catalog_order__",
    "__sql_property_graphs__",
    "__sql_property_graph_seq__",
    "__sql_source_checkpoints__",
];

/// The SQL owner tables of the layout before named sequences: everything the
/// current layout declares except `__sql_sequences__`.
pub const SQL_TABLES_BEFORE_NAMED_SEQUENCES: &[&str] = &[
    "__sql_catalog__",
    "__sql_functions__",
    "__sql_ann_indexes__",
    "__sql_secondary_indexes__",
    "__sql_secondary_index_entries__",
    "__sql_hypertables__",
    "__sql_source_authority__",
    "__sql_views__",
    "__sql_extensions__",
    "__sql_rows__",
    "__sql_seq__",
    "__sql_schema_catalog_versions__",
    "__sql_schema_versions__",
    "__sql_schema_migrations__",
    "__sql_schema_migration_order__",
    "__sql_schema_catalog_order__",
    "__sql_property_graphs__",
    "__sql_property_graph_seq__",
    "__sql_source_checkpoints__",
    "__sql_ann_generations__",
    "__sql_ann_dirty__",
    "__sql_edge_indexes__",
];

/// The SQL owner tables of the layout before the trigger reaction ledger:
/// everything the current layout declares except `__sql_trigger_reactions__`.
pub const SQL_TABLES_BEFORE_TRIGGER_REACTIONS: &[&str] = &[
    "__sql_catalog__",
    "__sql_functions__",
    "__sql_ann_indexes__",
    "__sql_secondary_indexes__",
    "__sql_secondary_index_entries__",
    "__sql_hypertables__",
    "__sql_source_authority__",
    "__sql_views__",
    "__sql_extensions__",
    "__sql_rows__",
    "__sql_seq__",
    "__sql_schema_catalog_versions__",
    "__sql_schema_versions__",
    "__sql_schema_migrations__",
    "__sql_schema_migration_order__",
    "__sql_schema_catalog_order__",
    "__sql_property_graphs__",
    "__sql_property_graph_seq__",
    "__sql_source_checkpoints__",
    "__sql_ann_generations__",
    "__sql_ann_dirty__",
    "__sql_edge_indexes__",
    "__sql_sequences__",
];

/// The SQL owner tables of the layout before materialized views: everything the
/// current layout declares except `__sql_matviews__`.
pub const SQL_TABLES_BEFORE_MATVIEWS: &[&str] = &[
    "__sql_catalog__",
    "__sql_functions__",
    "__sql_ann_indexes__",
    "__sql_secondary_indexes__",
    "__sql_secondary_index_entries__",
    "__sql_hypertables__",
    "__sql_source_authority__",
    "__sql_views__",
    "__sql_extensions__",
    "__sql_rows__",
    "__sql_seq__",
    "__sql_schema_catalog_versions__",
    "__sql_schema_versions__",
    "__sql_schema_migrations__",
    "__sql_schema_migration_order__",
    "__sql_schema_catalog_order__",
    "__sql_property_graphs__",
    "__sql_property_graph_seq__",
    "__sql_source_checkpoints__",
    "__sql_ann_generations__",
    "__sql_ann_dirty__",
    "__sql_edge_indexes__",
    "__sql_sequences__",
    "__sql_trigger_reactions__",
];

/// Frozen operator text of an earlier layout.
pub const SQL_DATA_LOST: &str = "its SQL catalog and rows require an explicit offline upgrade \
                             before normal open, or re-ingestion after moving the file aside";

/// Frozen GraphShard census before the EH-557 enrichment budget authority.
/// The shared macro has an explicit insertion slot, so later current-layout
/// tables cannot silently enter this historical predecessor. The pinned
/// predecessor digest test catches edits to any common name or order.
pub const GRAPH_SHARD_TABLES_BEFORE_ENRICHMENT: &[&str] = crate::graph_shard_table_names!();

/// The formerly pinned `95ef...` GraphShard layout had three enrichment
/// tables but lacked `repository_enrichment_policy_revisions`. Keep this
/// exact intermediate table set in lineage so an existing file is refused by
/// name instead of being misclassified as corrupt.
pub const GRAPH_SHARD_TABLES_BEFORE_POLICY_REVISIONS: &[&str] = crate::graph_shard_table_names!(
    "repository_enrichment_budgets",
    "repository_enrichment_supersessions",
    "repository_enrichment_parks",
);

/// The formerly pinned `01c2...` GraphShard layout: all four enrichment
/// tables, before the operation audit-append idempotency index
/// `audit_requests`. Every graph shard written before that index existed has
/// exactly this table set.
pub const GRAPH_SHARD_TABLES_BEFORE_AUDIT_REQUESTS: &[&str] = crate::graph_shard_table_names!(
    "repository_enrichment_budgets",
    "repository_enrichment_policy_revisions",
    "repository_enrichment_supersessions",
    "repository_enrichment_parks",
);

/// Frozen table set of an earlier layout.
pub const GRAPH_SHARD_TABLES_BEFORE_CURRENT_PLANS: &[&str] = crate::graph_shard_table_names!(
    "repository_enrichment_budgets",
    "repository_enrichment_policy_revisions",
    "repository_enrichment_supersessions",
    "repository_enrichment_parks",
    "audit_requests",
);

/// Frozen digest of an earlier layout.
pub const GRAPH_SHARD_PRE_CURRENT_PLANS_DIGEST: [u8; 32] = [
    0x95, 0x2e, 0xa7, 0x29, 0xe0, 0x26, 0xde, 0xee, 0x49, 0xd9, 0x92, 0x2d, 0xd2, 0x57, 0x7c, 0xd1,
    0xf7, 0x89, 0x86, 0x0b, 0xe0, 0x6b, 0x19, 0xe9, 0x81, 0xcb, 0xb2, 0x94, 0x9c, 0xf2, 0xa2, 0x17,
];

// Frozen census of the last layout before sealed run checkpoints.
/// Frozen table set of an earlier layout.
pub const GRAPH_SHARD_TABLES_BEFORE_RUN_CHECKPOINTS: &[&str] = crate::graph_shard_table_names!(
    "repository_enrichment_budgets",
    "repository_enrichment_policy_revisions",
    "repository_enrichment_supersessions",
    "repository_enrichment_parks",
    "audit_requests",
    "work_item_current_plans",
);

/// Frozen digest of an earlier layout.
pub const GRAPH_SHARD_PRE_RUN_CHECKPOINTS_DIGEST: [u8; 32] = [
    0xcf, 0xc4, 0x7e, 0x43, 0x65, 0x4a, 0xbc, 0x32, 0xfb, 0xf6, 0x3c, 0xf3, 0xd9, 0xd7, 0xff, 0xd4,
    0xe0, 0x4c, 0x74, 0x2e, 0x3c, 0x95, 0x5c, 0x25, 0x9d, 0x2d, 0x05, 0xf5, 0x31, 0x6e, 0x0a, 0x27,
];

// Frozen census of the last layout before work-item effect receipts and
// admitted requests (MEDULLA-DURABLE-KERNEL-R820.1).
/// Frozen table set of an earlier layout.
pub const GRAPH_SHARD_TABLES_BEFORE_EFFECT_RECEIPTS: &[&str] = crate::graph_shard_table_names!(
    "repository_enrichment_budgets",
    "repository_enrichment_policy_revisions",
    "repository_enrichment_supersessions",
    "repository_enrichment_parks",
    "audit_requests",
    "work_item_current_plans",
    "work_item_run_checkpoints",
);

/// The `3d32...` digest every graph shard carried before the effect tables.
pub const GRAPH_SHARD_PRE_EFFECT_RECEIPTS_DIGEST: [u8; 32] = [
    0x3d, 0x32, 0xd0, 0x52, 0xbb, 0xa3, 0x44, 0xa0, 0x0e, 0xcd, 0xb4, 0xbd, 0x0a, 0xed, 0xed, 0xaa,
    0xdf, 0x6d, 0x55, 0xe8, 0x6f, 0xe0, 0xd1, 0xe4, 0x35, 0x75, 0xe1, 0x70, 0x5c, 0x78, 0xfc, 0x51,
];

// Frozen census of the last layout before the sealed coordinator-decision
// certificate table (MEDULLA-DECISION-ENGINE-R036.105.1).
/// Frozen table set of an earlier layout.
pub const GRAPH_SHARD_TABLES_BEFORE_DECISION_CERTIFICATES: &[&str] = crate::graph_shard_table_names!(
    "repository_enrichment_budgets",
    "repository_enrichment_policy_revisions",
    "repository_enrichment_supersessions",
    "repository_enrichment_parks",
    "audit_requests",
    "work_item_current_plans",
    "work_item_run_checkpoints",
    "work_item_effect_receipts",
    "work_item_admitted_requests",
);

/// The `f836...` digest every graph shard carried before the certificate table.
pub const GRAPH_SHARD_PRE_DECISION_CERTIFICATES_DIGEST: [u8; 32] = [
    0xf8, 0x36, 0x39, 0x59, 0xe3, 0xfb, 0xa4, 0x82, 0xe9, 0x8b, 0xe4, 0xe5, 0xcd, 0xa9, 0x1b, 0x82,
    0xb2, 0x6e, 0x19, 0x58, 0xd2, 0x15, 0xbe, 0x02, 0x3a, 0x2a, 0xbe, 0xf6, 0x94, 0x4f, 0x71, 0xed,
];

// Frozen census of the last layout before the reservation record lost its `tombstone` field
// (MEDULLA-PLACEMENT-R781.4): the same table names as the layout after it, with the reservation
// table at logical schema revision 1. Only the stored row shape differs, so the offline upgrade
// converts the rows of `resource_reservations`.
/// Frozen table set of an earlier layout.
pub const GRAPH_SHARD_TABLES_BEFORE_RESERVATION_TOMBSTONE_REMOVAL: &[&str] = crate::graph_shard_table_names!(
    "repository_enrichment_budgets",
    "repository_enrichment_policy_revisions",
    "repository_enrichment_supersessions",
    "repository_enrichment_parks",
    "audit_requests",
    "work_item_current_plans",
    "work_item_run_checkpoints",
    "work_item_effect_receipts",
    "work_item_admitted_requests",
    "xshard_decision_certificate",
);

/// The `c613...` digest every graph shard carried before the reservation tombstone removal: the
/// GraphShard pin of the parent commit.
pub const GRAPH_SHARD_PRE_RESERVATION_TOMBSTONE_REMOVAL_DIGEST: [u8; 32] = [
    0xc6, 0x13, 0xd4, 0x8a, 0xf8, 0x64, 0x9e, 0x05, 0xa3, 0xa0, 0x73, 0x7c, 0xe6, 0xab, 0xa8, 0xd4,
    0xed, 0xd5, 0x8c, 0x88, 0xc0, 0xca, 0x24, 0x4d, 0x05, 0xfc, 0x11, 0xdd, 0x9e, 0xdc, 0x52, 0xa5,
];

// Frozen census of the last layout before the per-graph write ledger and creator tables
// (MEDULLA-IDENTITY-R700.7).
/// Frozen table set of an earlier layout.
pub const GRAPH_SHARD_TABLES_BEFORE_WRITE_LEDGER: &[&str] = crate::graph_shard_table_names!(
    "repository_enrichment_budgets",
    "repository_enrichment_policy_revisions",
    "repository_enrichment_supersessions",
    "repository_enrichment_parks",
    "audit_requests",
    "work_item_current_plans",
    "work_item_run_checkpoints",
    "work_item_effect_receipts",
    "work_item_admitted_requests",
    "xshard_decision_certificate",
);

/// The digest every graph shard carried before the write ledger: the frozen census at the
/// reservation-row revision the tombstone removal introduced, measured by the lineage test. It
/// is not the `c613...` pin of that commit, which still named the layout from before the
/// tombstone removal (`GRAPH_SHARD_PRE_RESERVATION_TOMBSTONE_REMOVAL_DIGEST`).
pub const GRAPH_SHARD_PRE_WRITE_LEDGER_DIGEST: [u8; 32] = [
    0x5b, 0x66, 0x6f, 0x73, 0x7a, 0x54, 0x2a, 0x5f, 0x59, 0xac, 0x27, 0xdf, 0x93, 0xb0, 0x19, 0x7f,
    0xce, 0x0f, 0xe4, 0x67, 0xfe, 0xf9, 0x0c, 0x6e, 0x2f, 0x0e, 0x8b, 0xb3, 0x57, 0xcd, 0x7e, 0x79,
];

// Frozen census of the last layout before the WorkItem transition ledger
// (MEDULLA-DURABLE-KERNEL-R028.2.1).
/// Frozen table set of an earlier layout.
pub const GRAPH_SHARD_TABLES_BEFORE_WORK_ITEM_TRANSITIONS: &[&str] = crate::graph_shard_table_names!(
    "repository_enrichment_budgets",
    "repository_enrichment_policy_revisions",
    "repository_enrichment_supersessions",
    "repository_enrichment_parks",
    "audit_requests",
    "work_item_current_plans",
    "work_item_run_checkpoints",
    "work_item_effect_receipts",
    "work_item_admitted_requests",
    "xshard_decision_certificate",
    "write_days",
    "graph_creator",
);

/// The digest every graph shard carried before the transition ledger: the GraphShard digest of
/// the parent commit, measured from the frozen census by the lineage test.
pub const GRAPH_SHARD_PRE_WORK_ITEM_TRANSITIONS_DIGEST: [u8; 32] = [
    0x3a, 0x2b, 0xfd, 0x29, 0xe4, 0xdc, 0xa0, 0xc5, 0xce, 0xc6, 0xfd, 0x4a, 0x81, 0x78, 0xc2, 0x26,
    0x8d, 0x82, 0x35, 0x4d, 0x46, 0x13, 0x72, 0x7d, 0x43, 0xbe, 0x53, 0x1f, 0x78, 0x49, 0x7b, 0xa1,
];

// Frozen census of the last layout before the tenant observer event log
// (MEDULLA-IDENTITY-R023.16).
/// Frozen table set of an earlier layout.
pub const GRAPH_SHARD_TABLES_BEFORE_OBSERVER_EVENTS: &[&str] = crate::graph_shard_table_names!(
    "repository_enrichment_budgets",
    "repository_enrichment_policy_revisions",
    "repository_enrichment_supersessions",
    "repository_enrichment_parks",
    "audit_requests",
    "work_item_current_plans",
    "work_item_run_checkpoints",
    "work_item_effect_receipts",
    "work_item_admitted_requests",
    "xshard_decision_certificate",
    "write_days",
    "graph_creator",
    "work_item_transitions",
);

/// The digest every graph shard carried before the observer event log: the pinned GraphShard
/// digest of the parent commit.
pub const GRAPH_SHARD_PRE_OBSERVER_EVENTS_DIGEST: [u8; 32] = [
    0xfc, 0x65, 0x8e, 0x48, 0x14, 0x5d, 0x77, 0xe8, 0x3d, 0x31, 0xb5, 0xe0, 0x9b, 0xc1, 0x1a, 0xb8,
    0x6f, 0x9f, 0x79, 0x1f, 0xbf, 0x71, 0x02, 0x3f, 0x31, 0xa3, 0xa3, 0x63, 0xfa, 0xd2, 0x71, 0x63,
];

/// Frozen census of the last layout with a row for each node and edge
/// (MEDULLA-FEDERATED-QUERY-R768.7).
pub const GRAPH_SHARD_TABLES_BEFORE_BLOCKS: &[&str] = crate::graph_shard_table_names!(
    rows;
    "repository_enrichment_budgets",
    "repository_enrichment_policy_revisions",
    "repository_enrichment_supersessions",
    "repository_enrichment_parks",
    "audit_requests",
    "work_item_current_plans",
    "work_item_run_checkpoints",
    "work_item_effect_receipts",
    "work_item_admitted_requests",
    "xshard_decision_certificate",
    "write_days",
    "graph_creator",
    "work_item_transitions",
    "observer_events",
);

/// The digest every graph shard carried before the blocks: the pinned GraphShard digest of the
/// parent commit.
pub const GRAPH_SHARD_PRE_BLOCKS_DIGEST: [u8; 32] = [
    0x29, 0xb8, 0x8c, 0x15, 0xed, 0x16, 0x00, 0x6a, 0xb3, 0x80, 0x7f, 0xa1, 0x39, 0x10, 0xb0, 0x2e,
    0x0f, 0x40, 0x99, 0xd5, 0x17, 0xdb, 0x27, 0x70, 0x5c, 0x6c, 0x76, 0xde, 0xe8, 0xfe, 0x16, 0xa9,
];

/// Earlier graph-shard layout before the node-payload scrub cursor (EH-384).
pub const GRAPH_SHARD_TABLES_BEFORE_STORAGE_SCRUB: &[&str] = GRAPH_SHARD_TABLES_BEFORE_ENRICHMENT
    .split_at(GRAPH_SHARD_TABLES_BEFORE_ENRICHMENT.len() - 1)
    .0;

/// Frozen digest of an earlier layout.
pub const GRAPH_SHARD_PRE_ENRICHMENT_DIGEST: [u8; 32] = [
    0x34, 0x3e, 0xbe, 0x5b, 0xe2, 0x2f, 0xa5, 0x4d, 0xfe, 0x5e, 0xb8, 0x28, 0x4d, 0xd8, 0xbd, 0xee,
    0x37, 0x1a, 0xe5, 0x7b, 0x34, 0x6a, 0xde, 0x11, 0xa7, 0x6e, 0x4c, 0xd8, 0x3e, 0x0c, 0x84, 0x2d,
];

/// The layout digest every graph shard carried immediately before the
/// operation audit-append idempotency index. Frozen: it is what existing
/// files have on disk, so it is never recomputed from the current tables.
pub const GRAPH_SHARD_PRE_AUDIT_REQUESTS_DIGEST: [u8; 32] = [
    0x01, 0xc2, 0x19, 0xac, 0xd2, 0xbb, 0x2f, 0x1d, 0x52, 0x3a, 0x1b, 0xd8, 0x5e, 0xb0, 0x84, 0x42,
    0xcc, 0xa0, 0x3b, 0xfc, 0x97, 0x5d, 0x60, 0xde, 0x2e, 0xff, 0x2b, 0x91, 0xe3, 0x42, 0x57, 0x93,
];

/// The SemanticIndex owner tables before the promotion-gate records
/// (MEDULLA-UNIFIED-DATA-PLANE-R040.3), in registry order.
pub const SEMANTIC_INDEX_TABLES_BEFORE_PROMOTION: &[&str] = &[
    "semantic_bindings",
    "semantic_binding_heads",
    "semantic_stage_transitions",
    "semantic_binding_state_transitions",
    "semantic_source_progress",
    "semantic_active_pointers",
    "semantic_dead_letters",
    "semantic_tombstones",
    "semantic_sql_source_manifests",
    "semantic_graph_projection_manifests",
    "semantic_authorization_receipts",
    "semantic_generation_checkpoints",
    "semantic_generation_checkpoint_heads",
    "semantic_lexical_manifests",
    "semantic_ann_manifests",
    "semantic_vectors",
    "eg_ann",
];

/// The frozen layout digest of [`SEMANTIC_INDEX_BEFORE_PROMOTION`]: the
/// SemanticIndex pin before the promotion-gate tables.
pub const SEMANTIC_INDEX_PRE_PROMOTION_DIGEST: [u8; 32] = [
    0x30, 0x08, 0xd8, 0x72, 0x6d, 0x15, 0xa8, 0x64, 0xda, 0xf6, 0xc7, 0x23, 0x00, 0x41, 0x52, 0xfc,
    0x61, 0xbb, 0x40, 0xbc, 0x8d, 0xe0, 0xfe, 0xa4, 0x86, 0xdf, 0xda, 0xac, 0xe0, 0xc9, 0x85, 0xd8,
];

/// The Rbac owner tables before the profile-use grant records
/// (MEDULLA-DECISION-ENGINE-R036.106), in registry order.
pub const RBAC_TABLES_BEFORE_PROFILE_GRANTS: &[&str] = &["rbac"];

/// The frozen layout digest of [`RBAC_BEFORE_PROFILE_GRANTS`]: the Rbac pin
/// before the `rbac_profile_use_grant` table.
pub const RBAC_PRE_PROFILE_GRANTS_DIGEST: [u8; 32] = [
    0x3c, 0x89, 0xb3, 0x20, 0x7f, 0xaa, 0x96, 0x2a, 0x94, 0xeb, 0x1c, 0xe7, 0x24, 0xf9, 0x44, 0xdd,
    0xe5, 0xa4, 0xac, 0xf9, 0x48, 0x41, 0xa2, 0x3d, 0x9c, 0x41, 0x68, 0x55, 0x86, 0x6d, 0x4c, 0x8e,
];

/// The Rbac owner tables before the data product, contract and access request records
/// (MEDULLA-TYPED-PACKS-R805.3), in registry order.
pub const RBAC_TABLES_BEFORE_DATA_PRODUCTS: &[&str] = &["rbac", "rbac_profile_use_grant"];

/// The frozen layout digest of [`RBAC_BEFORE_DATA_PRODUCTS`]: the Rbac pin before the
/// `rbac_data_product` table.
pub const RBAC_PRE_DATA_PRODUCTS_DIGEST: [u8; 32] = [
    0xc3, 0x0f, 0x57, 0xc1, 0x12, 0x29, 0xb6, 0x29, 0xfe, 0xfb, 0x44, 0x70, 0xbf, 0x9b, 0x7a, 0xfb,
    0x50, 0x10, 0xc0, 0x6c, 0x24, 0x54, 0x2d, 0x25, 0xcd, 0x20, 0xea, 0x61, 0x3d, 0x72, 0x9d, 0xbd,
];

/// The Kv owner tables before the KV-cache cold rung moved into a namespace of the `kv`
/// table (MEDULLA-DURABLE-KERNEL-R083.5), in registry order.
pub const KV_TABLES_BEFORE_NAMESPACE_COLD: &[&str] = &["kv", "eg_kvcache_cold"];

/// The frozen layout digest of [`KV_BEFORE_NAMESPACE_COLD`]: the Kv pin while the cache's
/// cold rung had its own `eg_kvcache_cold` table.
pub const KV_PRE_NAMESPACE_COLD_DIGEST: [u8; 32] = [
    0x48, 0xb6, 0x46, 0x4a, 0xd5, 0x96, 0x0b, 0xd1, 0x4f, 0xc0, 0x97, 0x61, 0x19, 0xb6, 0x89, 0xc0,
    0x01, 0x6b, 0xe6, 0x3e, 0x8c, 0xc8, 0xbe, 0x72, 0xdf, 0x4e, 0x70, 0x30, 0xed, 0x59, 0x3f, 0x9e,
];

/// The Jobs owner tables before the analytics-job machine (MEDULLA-CQ-ORCH-R811.4): the frozen
/// 13-table census, whose record table is `analytics_jobs`.
pub const JOBS_TABLES_BEFORE_JOB_MACHINE: &[&str] = &[
    "analytics_jobs",
    "analytics_job_committed_results",
    "job_intents",
    "job_idempotency_ledger",
    "analytics_job_knowledge_batches",
    "analytics_job_scheduler_meta",
    "analytics_job_ready_by_priority",
    "analytics_job_ready_by_capability",
    "analytics_job_lease_by_worker",
    "analytics_job_lease_by_expiry",
    "analytics_job_active_totals_by_tenant",
    "analytics_job_by_deadline",
    "analytics_job_cancellation_reconcile",
];

/// The frozen layout digest of [`JOBS_BEFORE_JOB_MACHINE`]: the Jobs pin while the job record
/// table was `analytics_jobs` and a record carried `cancel_requested`, `lease` and
/// `not_before_ms` beside a six-variant state.
pub const JOBS_PRE_JOB_MACHINE_DIGEST: [u8; 32] = [
    0x64, 0xeb, 0x7f, 0xfd, 0x32, 0x79, 0x80, 0xa8, 0x26, 0x9b, 0xc8, 0xcf, 0x61, 0x14, 0x7b, 0xc2,
    0x69, 0xb4, 0xee, 0x8e, 0xab, 0x1a, 0xe0, 0xf5, 0xde, 0x3a, 0x24, 0x4b, 0xbe, 0xc9, 0xda, 0xd4,
];

/// The Jobs owner tables before the ingest task queue totals (MEDULLA-INGEST-WORKER-R001.4.1):
/// the 13-table census whose record table is `analytics_job_records`.
pub const JOBS_TABLES_BEFORE_TASK_QUEUE: &[&str] = &[
    "analytics_job_records",
    "analytics_job_committed_results",
    "job_intents",
    "job_idempotency_ledger",
    "analytics_job_knowledge_batches",
    "analytics_job_scheduler_meta",
    "analytics_job_ready_by_priority",
    "analytics_job_ready_by_capability",
    "analytics_job_lease_by_worker",
    "analytics_job_lease_by_expiry",
    "analytics_job_active_totals_by_tenant",
    "analytics_job_by_deadline",
    "analytics_job_cancellation_reconcile",
];

/// The frozen layout digest of [`JOBS_BEFORE_TASK_QUEUE`]: the Jobs layout with the
/// `analytics_job_records` record table and without `analytics_job_task_queue_totals` and
/// `analytics_job_task_queue_oldest`.
pub const JOBS_PRE_TASK_QUEUE_DIGEST: [u8; 32] = [
    0x48, 0x4d, 0x6f, 0xc8, 0x2b, 0xf7, 0xaa, 0x8f, 0x3b, 0xab, 0x2e, 0x74, 0x71, 0x3e, 0xdc, 0x72,
    0x03, 0x1b, 0xa8, 0x5e, 0x5d, 0x22, 0x19, 0xdc, 0xee, 0x67, 0x19, 0xd2, 0x96, 0x5d, 0x40, 0xd8,
];

/// The Jobs owner tables before the ingest dead-letter table (MEDULLA-INGEST-WORKER-R001.9):
/// the 15-table census with the task-queue totals and oldest-enqueue tables.
pub const JOBS_TABLES_BEFORE_TASK_DEAD_LETTER: &[&str] = &[
    "analytics_job_records",
    "analytics_job_committed_results",
    "job_intents",
    "job_idempotency_ledger",
    "analytics_job_knowledge_batches",
    "analytics_job_scheduler_meta",
    "analytics_job_ready_by_priority",
    "analytics_job_ready_by_capability",
    "analytics_job_lease_by_worker",
    "analytics_job_lease_by_expiry",
    "analytics_job_active_totals_by_tenant",
    "analytics_job_by_deadline",
    "analytics_job_cancellation_reconcile",
    "analytics_job_task_queue_totals",
    "analytics_job_task_queue_oldest",
];

/// The frozen layout digest of [`JOBS_BEFORE_TASK_DEAD_LETTER`]: the Jobs layout with the
/// task-queue tables and without `analytics_job_task_dead_letters`.
pub const JOBS_PRE_TASK_DEAD_LETTER_DIGEST: [u8; 32] = [
    0xc4, 0x9b, 0x1c, 0x73, 0xe2, 0x1a, 0xb9, 0x0c, 0x50, 0x91, 0x53, 0xa0, 0x65, 0x31, 0xf4, 0x7c,
    0x29, 0x8b, 0x04, 0xbb, 0xc4, 0xc5, 0x1e, 0xf4, 0x45, 0xdb, 0x88, 0xbc, 0xcd, 0xf5, 0x33, 0xce,
];
