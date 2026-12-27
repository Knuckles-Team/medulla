//! The graph shard's table-name census and its per-table schema facts: the
//! redb key and value type, the logical codec, the derived-index flag and the
//! capability mask of each graph-shard table.
//!
//! `medulla-storage` declares the shard's `TableDefinition`s, its scope classes
//! and its visit order; this module holds only the names and the pure name to
//! schema mapping, so the owner manifest and the lineage census read one list.

use crate::{CAP_DELETE, CAP_INSERT, CAP_READ, CAP_UPDATE};

/// The frozen pre-enrichment census is shared with lineage; current layouts
/// insert only their new tables at the explicit enrichment slot. A change to
/// any common name must update the pinned predecessor digest deliberately.
///
/// The slot holds EVERY table added since that frozen census, in the order the
/// layouts added them -- the repository-enrichment tables, then the operation
/// audit-append idempotency index. A later table is therefore named by the
/// invocation of the layout that has it and never by this shared body, so a
/// historical table set cannot pick it up.
///
/// `current;` before the list names the current census, whose graph rows are sorted entries in
/// blocks (MEDULLA-FEDERATED-QUERY-R768.7), and `rows;` the one before it, with a row for each node
/// and edge. Both have no `ledger` table: the mutation ledger of a graph is kept in memory only
/// (MEDULLA-DURABLE-KERNEL-R064.8). Every census before them still has it.
#[macro_export]
macro_rules! graph_shard_table_names {
    (@census [$($rows:literal),*] $($enrichment:expr),* $(,)?) => { &[
    $($rows,)*
    "semantic_store",
    "audit_chain",
    "provenance_anchor_members",
    "graph_meta",
    "work_item_command_sequence",
    "resource_reservations",
    "resource_reservation_tenant_index",
    "resource_reservation_attempts",
    "resource_hosts",
    "resource_exclusivity",
    "resource_fairness",
    "resource_concurrency",
    "resource_anti_affinity",
    "resource_disk_policies",
    "change_envelopes",
    "content_versions",
    "change_cursors",
    "change_blobs",
    "change_features",
    "change_evidence",
    "change_policies",
    "change_lineage",
    "raft_log",
    "raft_meta",
    "xshard_prepare",
    "xshard_decision",
    "matviews",
    "plan_matviews",
    "matview_operator_state",
    "capacity_cells",
    "capacity_leases",
    "capacity_usage",
    "capacity_idempotency",
    $($enrichment,)*
    "work_item_claim_capabilities",
    "work_item_claim_capability_invocations",
    "native_work_item_authority",
    "development_lane_holds",
    "development_lane_tenant_index",
    "development_lane_lane_index",
    "development_lane_repository_branch_index",
    "development_lane_worktree_index",
    "development_lane_work_item_index",
    "development_lane_counters",
    "development_lane_pressure_index",
    "development_lane_policies",
    "development_lane_invocations",
    "encryption_canary",
    "series_chunks",
    "series_meta",
    "series_projection_state",
    "storage_scrub_cursor",
    ] };
    (current; $($enrichment:expr),* $(,)?) => {
        $crate::graph_shard_table_names!(
            @census ["graph_blocks", "graph_heads", "graph_pieces"] $($enrichment),*
        )
    };
    (rows; $($enrichment:expr),* $(,)?) => {
        $crate::graph_shard_table_names!(@census ["nodes", "edges"] $($enrichment),*)
    };
    ($($enrichment:expr),* $(,)?) => {
        $crate::graph_shard_table_names!(@census ["nodes", "edges", "ledger"] $($enrichment),*)
    };
}

/// The current census, in the same order `medulla-storage`'s visit macro walks it.
pub const GRAPH_SHARD_TABLES: &[&str] = graph_shard_table_names!(
    current;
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

/// The tables that only the contract of an earlier generation still names.
pub const RETIRED: [&str; 3] = ["nodes", "edges", "ledger"];

/// Whether this or an earlier generation has the table.
pub fn is_declared(name: &str) -> bool {
    RETIRED.contains(&name) || GRAPH_SHARD_TABLES.contains(&name)
}

/// Redb key type for one graph-shard table, or `None` when the name is not one. Split
/// into the two tiers below purely to keep each match's own arm count under the
/// complexity cap; the name → shape mapping itself is unchanged.
pub fn key_type(name: &str) -> Option<&'static str> {
    key_type_scalar_or_narrow_tuple(name).or_else(|| key_type_wide_tuple(name))
}

/// Bare `&str` keys, and the narrower tuple shapes (up to three scalars, one of them
/// possibly wide).
fn key_type_scalar_or_narrow_tuple(name: &str) -> Option<&'static str> {
    match name {
        "semantic_store"
        | "graph_meta"
        | "work_item_command_sequence"
        | "xshard_decision"
        | "xshard_decision_certificate"
        | "matviews"
        | "plan_matviews"
        | "matview_operator_state"
        | "repository_enrichment_parks"
        | "encryption_canary"
        | "storage_scrub_cursor"
        | "graph_creator" => Some("&str"),
        "write_days" => Some("(&str,&str,u32)"),
        "edges" => Some("(&str,&str,&str,u32)"),
        "graph_pieces" => Some("(&str,u64,u64)"),
        "ledger"
        | "graph_blocks"
        | "graph_heads"
        | "audit_chain"
        | "provenance_anchor_members"
        | "xshard_prepare"
        | "observer_events" => Some("(&str,u64)"),
        "raft_log" => Some("(u64,u64)"),
        "raft_meta" => Some("(u64,&str)"),
        "change_cursors" => Some("(&str,&str,&str,&str)"),
        "development_lane_pressure_index" => Some("(&str,&str,&str,&str,u64,&str)"),
        "resource_reservation_attempts"
        | "development_lane_work_item_index"
        | "work_item_effect_receipts"
        | "work_item_admitted_requests"
        | "work_item_transitions" => Some("(&str,&str,u64)"),
        _ => None,
    }
}

/// The two most common composite shapes: `(&str,&str,&str)` and `(&str,&str)`.
fn key_type_wide_tuple(name: &str) -> Option<&'static str> {
    match name {
        "resource_reservation_tenant_index"
        | "resource_anti_affinity"
        | "content_versions"
        | "change_blobs"
        | "change_features"
        | "change_evidence"
        | "change_policies"
        | "change_lineage"
        | "capacity_idempotency"
        | "development_lane_tenant_index"
        | "development_lane_lane_index"
        | "development_lane_repository_branch_index"
        | "development_lane_invocations" => Some("(&str,&str,&str)"),
        "nodes"
        | "audit_requests"
        | "resource_reservations"
        | "resource_hosts"
        | "resource_exclusivity"
        | "resource_fairness"
        | "resource_concurrency"
        | "resource_disk_policies"
        | "change_envelopes"
        | "capacity_cells"
        | "capacity_leases"
        | "capacity_usage"
        | "repository_enrichment_budgets"
        | "repository_enrichment_policy_revisions"
        | "repository_enrichment_supersessions"
        | "work_item_claim_capabilities"
        | "work_item_claim_capability_invocations"
        | "native_work_item_authority"
        | "work_item_current_plans"
        | "work_item_run_checkpoints"
        | "development_lane_holds"
        | "development_lane_counters"
        | "development_lane_policies"
        | "development_lane_worktree_index" => Some("(&str,&str)"),
        _ => None,
    }
}

/// Redb value type for one graph-shard table, or `None` when the name is not one.
pub fn value_type(name: &str) -> Option<&'static str> {
    match name {
        "work_item_command_sequence"
        | "resource_concurrency"
        | "resource_anti_affinity"
        | "write_days" => Some("u64"),
        "xshard_decision" | "development_lane_pressure_index" => Some("u8"),
        "ledger"
        | "resource_reservation_tenant_index"
        | "resource_reservation_attempts"
        | "resource_exclusivity"
        | "development_lane_tenant_index"
        | "development_lane_lane_index"
        | "development_lane_repository_branch_index"
        | "development_lane_worktree_index"
        | "development_lane_work_item_index"
        | "graph_creator" => Some("&str"),
        name if is_declared(name) => Some("&[u8]"),
        _ => None,
    }
}

/// Logical value codec for one graph-shard table.
pub fn logical_codec(name: &str) -> Option<&'static str> {
    match name {
        "work_item_command_sequence"
        | "resource_concurrency"
        | "resource_anti_affinity"
        | "xshard_decision"
        | "development_lane_pressure_index"
        | "ledger"
        | "resource_reservation_tenant_index"
        | "resource_reservation_attempts"
        | "resource_exclusivity"
        | "development_lane_tenant_index"
        | "development_lane_lane_index"
        | "development_lane_repository_branch_index"
        | "development_lane_worktree_index"
        | "development_lane_work_item_index"
        | "write_days"
        | "graph_creator" => Some("redb-scalar-v1"),
        // Opaque byte payloads the shard never interprets as a document: the
        // audit chain's `prev|entry|line` framing, replicated Raft bytes, and
        // the encryption-key canary.
        "audit_chain" | "raft_log" | "raft_meta" | "encryption_canary" => Some("raw-bytes-v1"),
        // Shared verbatim with `OwnerLayout::TimeSeries`: one table name has
        // one codec regardless of which layout's file it sits in.
        "series_chunks" => Some("packed-timeseries-chunk-v1"),
        "graph_blocks" | "graph_heads" | "graph_pieces" => Some("packed-entries-v1"),
        name if is_declared(name) => Some("msgpack-v1"),
        _ => None,
    }
}

/// True when this graph-shard table is a derived secondary index.
pub fn is_derived_index(name: &str) -> bool {
    matches!(
        name,
        "resource_reservation_tenant_index"
            | "development_lane_tenant_index"
            | "development_lane_lane_index"
            | "development_lane_repository_branch_index"
            | "development_lane_worktree_index"
            | "development_lane_work_item_index"
            | "development_lane_pressure_index"
    )
}

/// Capability mask for one graph-shard table.
///
/// Every shard table is inserted, overwritten in place and removed wholesale by
/// a graph purge, so the mask is uniform. `raft_log` is the one exception: a
/// replicated entry is never rewritten at its index -- a conflicting suffix is
/// truncated and re-appended -- so it carries no update bit.
pub fn capabilities(name: &str) -> Option<u16> {
    match name {
        "raft_log" => Some(CAP_READ | CAP_INSERT | CAP_DELETE),
        name if is_declared(name) => Some(CAP_READ | CAP_INSERT | CAP_UPDATE | CAP_DELETE),
        _ => None,
    }
}
