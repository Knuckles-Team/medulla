//! The table definitions of a graph shard file: names and redb key and value
//! types. A definition gives no access; only the storage authority opens a file.

use redb::TableDefinition;

// -- graph rows -----------------------------------------------------------
/// The `graph_blocks` table of a graph shard file: the sorted entries of a graph in sealed blocks,
/// and the directories of the blocks.
pub const GRAPH_BLOCKS: TableDefinition<'static, (&str, u64), &[u8]> =
    TableDefinition::new("graph_blocks");
/// The `graph_heads` table of a graph shard file: where the entries of a graph begin, and how
/// much waits at each part of them.
pub const GRAPH_HEADS: TableDefinition<'static, (&str, u64), &[u8]> =
    TableDefinition::new("graph_heads");
/// The `graph_pieces` table of a graph shard file: the last writes of each part, sealed.
pub const GRAPH_PIECES: TableDefinition<'static, (&str, u64, u64), &[u8]> =
    TableDefinition::new("graph_pieces");
/// The `semantic_store` table of a graph shard file.
pub const SEMANTIC_STORE: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("semantic_store");
/// The `audit_chain` table of a graph shard file.
pub const AUDIT_CHAIN: TableDefinition<'static, (&str, u64), &[u8]> =
    TableDefinition::new("audit_chain");
/// The `audit_requests` table of a graph shard file.
pub const AUDIT_REQUESTS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("audit_requests");
/// The `provenance_anchor_members` table of a graph shard file.
pub const PROVENANCE_ANCHOR_MEMBERS: TableDefinition<'static, (&str, u64), &[u8]> =
    TableDefinition::new("provenance_anchor_members");
/// The `graph_meta` table of a graph shard file.
pub const GRAPH_META: TableDefinition<'static, &str, &[u8]> = TableDefinition::new("graph_meta");
/// The `work_item_command_sequence` table of a graph shard file.
pub const WORK_ITEM_COMMAND_SEQUENCE: TableDefinition<'static, &str, u64> =
    TableDefinition::new("work_item_command_sequence");

// -- resource reservation -------------------------------------------------
/// The `resource_reservations` table of a graph shard file.
pub const RESOURCE_RESERVATIONS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("resource_reservations");
/// The `resource_reservation_tenant_index` table of a graph shard file.
pub const RESOURCE_RESERVATION_TENANT_INDEX: TableDefinition<'static, (&str, &str, &str), &str> =
    TableDefinition::new("resource_reservation_tenant_index");
/// The `resource_reservation_attempts` table of a graph shard file.
pub const RESOURCE_RESERVATION_ATTEMPTS: TableDefinition<'static, (&str, &str, u64), &str> =
    TableDefinition::new("resource_reservation_attempts");
/// The `resource_hosts` table of a graph shard file.
pub const RESOURCE_HOSTS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("resource_hosts");
/// The `resource_exclusivity` table of a graph shard file.
pub const RESOURCE_EXCLUSIVITY: TableDefinition<'static, (&str, &str), &str> =
    TableDefinition::new("resource_exclusivity");
/// The `resource_fairness` table of a graph shard file.
pub const RESOURCE_FAIRNESS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("resource_fairness");
/// The `resource_concurrency` table of a graph shard file.
pub const RESOURCE_CONCURRENCY: TableDefinition<'static, (&str, &str), u64> =
    TableDefinition::new("resource_concurrency");
/// The `resource_anti_affinity` table of a graph shard file.
pub const RESOURCE_ANTI_AFFINITY: TableDefinition<'static, (&str, &str, &str), u64> =
    TableDefinition::new("resource_anti_affinity");
/// The `resource_disk_policies` table of a graph shard file.
pub const RESOURCE_DISK_POLICIES: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("resource_disk_policies");

// -- change feed ----------------------------------------------------------
/// The `change_envelopes` table of a graph shard file.
pub const CHANGE_ENVELOPES: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("change_envelopes");
/// The `content_versions` table of a graph shard file.
pub const CONTENT_VERSIONS: TableDefinition<'static, (&str, &str, &str), &[u8]> =
    TableDefinition::new("content_versions");
/// The `change_cursors` table of a graph shard file.
pub const CHANGE_CURSORS: TableDefinition<'static, (&str, &str, &str, &str), &[u8]> =
    TableDefinition::new("change_cursors");
/// The `change_blobs` table of a graph shard file.
pub const CHANGE_BLOBS: TableDefinition<'static, (&str, &str, &str), &[u8]> =
    TableDefinition::new("change_blobs");
/// The `change_features` table of a graph shard file.
pub const CHANGE_FEATURES: TableDefinition<'static, (&str, &str, &str), &[u8]> =
    TableDefinition::new("change_features");
/// The `change_evidence` table of a graph shard file.
pub const CHANGE_EVIDENCE: TableDefinition<'static, (&str, &str, &str), &[u8]> =
    TableDefinition::new("change_evidence");
/// The `change_policies` table of a graph shard file.
pub const CHANGE_POLICIES: TableDefinition<'static, (&str, &str, &str), &[u8]> =
    TableDefinition::new("change_policies");
/// The `change_lineage` table of a graph shard file.
pub const CHANGE_LINEAGE: TableDefinition<'static, (&str, &str, &str), &[u8]> =
    TableDefinition::new("change_lineage");

// -- consensus and replication (store-private: keyed by group or txn) ------
/// The `raft_log` table of a graph shard file.
pub const RAFT_LOG: TableDefinition<'static, (u64, u64), &[u8]> = TableDefinition::new("raft_log");
/// The `raft_meta` table of a graph shard file.
pub const RAFT_META: TableDefinition<'static, (u64, &str), &[u8]> =
    TableDefinition::new("raft_meta");
/// The `xshard_prepare` table of a graph shard file.
pub const XSHARD_PREPARE: TableDefinition<'static, (&str, u64), &[u8]> =
    TableDefinition::new("xshard_prepare");
/// The `xshard_decision` table of a graph shard file.
pub const XSHARD_DECISION: TableDefinition<'static, &str, u8> =
    TableDefinition::new("xshard_decision");
/// The sealed coordinator-decision certificate of one cross-shard transaction,
/// keyed by `txn_id`. A table of its own, never a reserved key of
/// `xshard_prepare` or `xshard_decision`: a reserved key would leak into the
/// prepare scan, backup and shard migration.
pub const XSHARD_DECISION_CERTIFICATE: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("xshard_decision_certificate");

// -- materialized views (store-private: keyed by view name) ----------------
/// The `matviews` table of a graph shard file.
pub const MATVIEWS: TableDefinition<'static, &str, &[u8]> = TableDefinition::new("matviews");
/// The `plan_matviews` table of a graph shard file.
pub const PLAN_MATVIEWS: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("plan_matviews");
/// The `matview_operator_state` table of a graph shard file.
pub const MATVIEW_OPERATOR_STATE: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("matview_operator_state");

// -- capacity leases ------------------------------------------------------
/// The `capacity_cells` table of a graph shard file.
pub const CAPACITY_CELLS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("capacity_cells");
/// The `capacity_leases` table of a graph shard file.
pub const CAPACITY_LEASES: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("capacity_leases");
/// The `capacity_usage` table of a graph shard file.
pub const CAPACITY_USAGE: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("capacity_usage");
/// The `capacity_idempotency` table of a graph shard file.
pub const CAPACITY_IDEMPOTENCY: TableDefinition<'static, (&str, &str, &str), &[u8]> =
    TableDefinition::new("capacity_idempotency");
/// The `repository_enrichment_budgets` table of a graph shard file.
pub const REPOSITORY_ENRICHMENT_BUDGETS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("repository_enrichment_budgets");
/// The `repository_enrichment_policy_revisions` table of a graph shard file.
pub const REPOSITORY_ENRICHMENT_POLICY_REVISIONS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("repository_enrichment_policy_revisions");
/// The `repository_enrichment_supersessions` table of a graph shard file.
pub const REPOSITORY_ENRICHMENT_SUPERSESSIONS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("repository_enrichment_supersessions");
/// The `repository_enrichment_parks` table of a graph shard file.
pub const REPOSITORY_ENRICHMENT_PARKS: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("repository_enrichment_parks");

// -- work-item claim capability -------------------------------------------
/// The `work_item_claim_capabilities` table of a graph shard file.
pub const WORK_ITEM_CLAIM_CAPABILITIES: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("work_item_claim_capabilities");
/// The `work_item_claim_capability_invocations` table of a graph shard file.
pub const WORK_ITEM_CLAIM_CAPABILITY_INVOCATIONS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("work_item_claim_capability_invocations");
/// The `native_work_item_authority` table of a graph shard file.
pub const NATIVE_WORK_ITEM_AUTHORITY: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("native_work_item_authority");

/// The `current_plans` table of a graph shard file.
pub const CURRENT_PLANS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("work_item_current_plans");

/// The `run_checkpoints` table of a graph shard file.
pub const RUN_CHECKPOINTS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("work_item_run_checkpoints");

/// The one effect receipt per `(graph, work_item_id, attempt)` (MEDULLA-DURABLE-KERNEL-R820.1).
pub const EFFECT_RECEIPTS: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("work_item_effect_receipts");

/// The admitted request per `(graph, work_item_id, attempt)` (MEDULLA-DURABLE-KERNEL-R820.1).
pub const ADMITTED_REQUESTS: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("work_item_admitted_requests");

/// Writes per `(graph, principal, day)`, `day` = whole days since the epoch
/// (MEDULLA-IDENTITY-R700.7). The source of `writes_30d` for the ownership plan.
pub const WRITE_DAYS: TableDefinition<'static, (&str, &str, u32), u64> =
    TableDefinition::new("write_days");

/// The principal that created each graph, keyed by graph name
/// (MEDULLA-IDENTITY-R700.7).
pub const GRAPH_CREATOR: TableDefinition<'static, &str, &str> =
    TableDefinition::new("graph_creator");

/// The WorkItem state-transition ledger, one sealed entry per
/// `(graph, work_item_id, lifecycle_revision)` (MEDULLA-DURABLE-KERNEL-R028.2.1).
pub const WORK_ITEM_TRANSITIONS: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("work_item_transitions");

/// The tenant observer event log, one sealed event per `(observer scope, seq)`
/// (MEDULLA-IDENTITY-R023.16). The scope is `observer-log:<tenant>`; the table is not
/// hash-chained.
pub const OBSERVER_EVENTS: TableDefinition<'static, (&str, u64), &[u8]> =
    TableDefinition::new("observer_events");

// -- development lane -----------------------------------------------------
/// The `development_lane_holds` table of a graph shard file.
pub const DEVELOPMENT_LANE_HOLDS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("development_lane_holds");
/// The `development_lane_tenant_index` table of a graph shard file.
pub const DEVELOPMENT_LANE_TENANT_INDEX: TableDefinition<'static, (&str, &str, &str), &str> =
    TableDefinition::new("development_lane_tenant_index");
/// The `development_lane_lane_index` table of a graph shard file.
pub const DEVELOPMENT_LANE_LANE_INDEX: TableDefinition<'static, (&str, &str, &str), &str> =
    TableDefinition::new("development_lane_lane_index");
/// The `development_lane_repository_branch_index` table of a graph shard file.
pub const DEVELOPMENT_LANE_REPOSITORY_BRANCH_INDEX: TableDefinition<
    'static,
    (&str, &str, &str),
    &str,
> = TableDefinition::new("development_lane_repository_branch_index");
/// The `development_lane_worktree_index` table of a graph shard file.
pub const DEVELOPMENT_LANE_WORKTREE_INDEX: TableDefinition<'static, (&str, &str), &str> =
    TableDefinition::new("development_lane_worktree_index");
/// The `development_lane_work_item_index` table of a graph shard file.
pub const DEVELOPMENT_LANE_WORK_ITEM_INDEX: TableDefinition<'static, (&str, &str, u64), &str> =
    TableDefinition::new("development_lane_work_item_index");
/// The `development_lane_counters` table of a graph shard file.
pub const DEVELOPMENT_LANE_COUNTERS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("development_lane_counters");
/// The `development_lane_pressure_index` table of a graph shard file.
pub const DEVELOPMENT_LANE_PRESSURE_INDEX: TableDefinition<
    'static,
    (&str, &str, &str, &str, u64, &str),
    u8,
> = TableDefinition::new("development_lane_pressure_index");
/// The `development_lane_policies` table of a graph shard file.
pub const DEVELOPMENT_LANE_POLICIES: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("development_lane_policies");
/// The `development_lane_invocations` table of a graph shard file.
pub const DEVELOPMENT_LANE_INVOCATIONS: TableDefinition<'static, (&str, &str, &str), &[u8]> =
    TableDefinition::new("development_lane_invocations");

// -- encryption-at-rest key binding ---------------------------------------
/// The `encryption_canary` table of a graph shard file.
pub const ENCRYPTION_CANARY: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("encryption_canary");

// -- background node-payload scrub (EH-384) --------------------------------
/// The scrub's resumable key cursor, one row per scrub kind. File-wide: the
/// cursor walks every graph the file hosts, so it belongs to no one graph.
pub const STORAGE_SCRUB_CURSOR: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("storage_scrub_cursor");

// -- cross-modal series rows (also declared by `OwnerLayout::TimeSeries`) --
/// The `series_chunks` table of a graph shard file.
pub const SERIES_CHUNKS: TableDefinition<'static, (&str, u64), &[u8]> =
    TableDefinition::new("series_chunks");
/// The `series_meta` table of a graph shard file.
pub const SERIES_META: TableDefinition<'static, &str, &[u8]> = TableDefinition::new("series_meta");
/// The `series_projection_state` table of a graph shard file.
pub const SERIES_PROJECTION_STATE: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("series_projection_state");
