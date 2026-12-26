//! The graph shard's closed physical table census.
//!
//! `graph-N.redb` is the engine's authoritative graph store. One shard file
//! hosts many graphs, so its serving scope is a [`MutationScope::Graph`] rather
//! than a native domain scope: a graph scope binds to the shard file of its
//! graph, and `OwnerLayout::accepts` admits it because the layout's declared
//! domain (`DurabilityDomain::GraphRows`) is graph-authoritative and may own no
//! native scope of its own.
//!
//! The census here is exact and is the manifest contract. Two deliberate
//! omissions, each with its reason:
//!
//! * The eight `mutation_*` tables the shard declared for its own private
//!   admit/idempotency/OCC/fence/outbox/projection ledger are **not** here.
//!   RF-RULING-004 makes `medulla-transaction::MutationKernel` the sole mutation
//!   owner, so declaring them as owner tables would put a second mutation
//!   ledger in a kernel-owned file. They retire onto the kernel ledger and are
//!   quarantined by name; no layout declares them again.
//! * Every table is declared unconditionally, with no `cfg` gate, even though
//!   `audit_chain`, `provenance_anchor_members`, `matviews`, `plan_matviews`
//!   and `matview_operator_state` are written only under `security`,
//!   `compute-dist` or `matview`. The physical registry is the file's format
//!   identity: a shard written by an all-features build must stay openable by a
//!   narrower one, and `validate_table_census` is exact equality, so a
//!   feature-dependent census would make the same file valid or invalid
//!   depending on the reader's build.
//!
//! `graph_meta` is declared `StorePrivate`, not `Serving`, even though its key
//! is the graph name: it is the file's catalog of which graphs it hosts, and
//! the shard's boot scan has to read it to learn those names before any graph
//! scope can be bound. See [`scope`] for the full reason.
//!
//! The three `series_*` tables are declared here as well as on
//! `OwnerLayout::TimeSeries`: a cross-modal atomic commit writes measurements
//! into the SAME shard transaction as the graph, vector and blob modalities
//! (CONCEPT:MEDULLA-KG.backend.cross-modal-atomic-commit), so the shard layout must
//! declare them for `medulla-tsdb`'s `GraphShardSeriesOwner` seam to reach them.

use crate::physical::manifest::TableScope;
use medulla_storage_schema::graph_shard::GRAPH_SHARD_TABLES;

/// Visit every declared graph-shard table exactly once, in census order.
macro_rules! visit_graph_shard_tables {
    ($visit:ident) => {{
        use medulla_storage_recovery::shard_tables as shard;
        $visit!(shard::NODES);
        $visit!(shard::EDGES);
        $visit!(shard::SEMANTIC_STORE);
        $visit!(shard::AUDIT_CHAIN);
        $visit!(shard::PROVENANCE_ANCHOR_MEMBERS);
        $visit!(shard::GRAPH_META);
        $visit!(shard::WORK_ITEM_COMMAND_SEQUENCE);
        $visit!(shard::RESOURCE_RESERVATIONS);
        $visit!(shard::RESOURCE_RESERVATION_TENANT_INDEX);
        $visit!(shard::RESOURCE_RESERVATION_ATTEMPTS);
        $visit!(shard::RESOURCE_HOSTS);
        $visit!(shard::RESOURCE_EXCLUSIVITY);
        $visit!(shard::RESOURCE_FAIRNESS);
        $visit!(shard::RESOURCE_CONCURRENCY);
        $visit!(shard::RESOURCE_ANTI_AFFINITY);
        $visit!(shard::RESOURCE_DISK_POLICIES);
        $visit!(shard::CHANGE_ENVELOPES);
        $visit!(shard::CONTENT_VERSIONS);
        $visit!(shard::CHANGE_CURSORS);
        $visit!(shard::CHANGE_BLOBS);
        $visit!(shard::CHANGE_FEATURES);
        $visit!(shard::CHANGE_EVIDENCE);
        $visit!(shard::CHANGE_POLICIES);
        $visit!(shard::CHANGE_LINEAGE);
        $visit!(shard::RAFT_LOG);
        $visit!(shard::RAFT_META);
        $visit!(shard::XSHARD_PREPARE);
        $visit!(shard::XSHARD_DECISION);
        $visit!(shard::MATVIEWS);
        $visit!(shard::PLAN_MATVIEWS);
        $visit!(shard::MATVIEW_OPERATOR_STATE);
        $visit!(shard::CAPACITY_CELLS);
        $visit!(shard::CAPACITY_LEASES);
        $visit!(shard::CAPACITY_USAGE);
        $visit!(shard::CAPACITY_IDEMPOTENCY);
        $visit!(shard::REPOSITORY_ENRICHMENT_BUDGETS);
        $visit!(shard::REPOSITORY_ENRICHMENT_POLICY_REVISIONS);
        $visit!(shard::REPOSITORY_ENRICHMENT_SUPERSESSIONS);
        $visit!(shard::REPOSITORY_ENRICHMENT_PARKS);
        $visit!(shard::AUDIT_REQUESTS);
        $visit!(shard::CURRENT_PLANS);
        $visit!(shard::RUN_CHECKPOINTS);
        $visit!(shard::EFFECT_RECEIPTS);
        $visit!(shard::ADMITTED_REQUESTS);
        $visit!(shard::XSHARD_DECISION_CERTIFICATE);
        $visit!(shard::WRITE_DAYS);
        $visit!(shard::GRAPH_CREATOR);
        $visit!(shard::WORK_ITEM_TRANSITIONS);
        $visit!(shard::OBSERVER_EVENTS);
        $visit!(shard::WORK_ITEM_CLAIM_CAPABILITIES);
        $visit!(shard::WORK_ITEM_CLAIM_CAPABILITY_INVOCATIONS);
        $visit!(shard::NATIVE_WORK_ITEM_AUTHORITY);
        $visit!(shard::DEVELOPMENT_LANE_HOLDS);
        $visit!(shard::DEVELOPMENT_LANE_TENANT_INDEX);
        $visit!(shard::DEVELOPMENT_LANE_LANE_INDEX);
        $visit!(shard::DEVELOPMENT_LANE_REPOSITORY_BRANCH_INDEX);
        $visit!(shard::DEVELOPMENT_LANE_WORKTREE_INDEX);
        $visit!(shard::DEVELOPMENT_LANE_WORK_ITEM_INDEX);
        $visit!(shard::DEVELOPMENT_LANE_COUNTERS);
        $visit!(shard::DEVELOPMENT_LANE_PRESSURE_INDEX);
        $visit!(shard::DEVELOPMENT_LANE_POLICIES);
        $visit!(shard::DEVELOPMENT_LANE_INVOCATIONS);
        $visit!(shard::ENCRYPTION_CANARY);
        $visit!(shard::SERIES_CHUNKS);
        $visit!(shard::SERIES_META);
        $visit!(shard::SERIES_PROJECTION_STATE);
        $visit!(shard::STORAGE_SCRUB_CURSOR);
    }};
}
pub(crate) use visit_graph_shard_tables;

/// The eight tables of the shard's retired private mutation ledger.
///
/// Test-only for now: it is the census the registry test asserts is absent from
/// every layout. It becomes a production quarantine entry when the shard's
/// ledger code is deleted and these names join `RETIRED_PROTOTYPE_TABLES`.
///
/// RF-RULING-004 gives `medulla-transaction::MutationKernel` sole ownership of
/// admission, idempotency, ordering, fencing, outbox and projection cursors, so
/// these are not owner tables of any layout. They are named here so the
/// quarantine list and its test have one source.
#[cfg(any(test, feature = "test-support"))]
pub const RETIRED_SHARD_LEDGER_TABLES: &[&str] = &[
    "mutation_batches",
    "mutation_idempotency",
    "mutation_outbox",
    "mutation_lifecycle_head",
    "mutation_graph_version",
    "mutation_fence",
    "mutation_outbox_delivery",
    "mutation_projection_cursor",
];

/// Scope class for one graph-shard table.
///
/// `Serving` means the key's leading component is the graph name -- the shard's
/// serving scope -- so a row is addressable within one graph. The rest are
/// keyed by Raft group, cross-shard transaction id, view name, series id, a
/// fixed file-wide key, or (for `graph_meta`) the graph name used as a catalog
/// entry rather than as a serving scope, and belong to the file rather than to
/// any one graph.
///
/// `graph_meta` is `StorePrivate` even though its key IS the graph name,
/// because it is the file's **catalog of which graphs it hosts**, not one
/// graph's rows. A `Serving` classification makes it reachable only through
/// [`crate::ScopedOwnerTable`], which binds every key to one already-known
/// graph and which the control scope may not open at all -- and the shard's
/// boot path has to enumerate this table to LEARN the graph names before any
/// graph scope can be bound. That circularity has no resolution while the
/// catalog is per-graph, so the catalog belongs to the control scope, and a
/// graph's meta row is written by the control member of the same admitted
/// group that writes the graph's rows.
pub fn scope(name: &str) -> Option<TableScope> {
    match name {
        "graph_meta"
        | "raft_log"
        | "raft_meta"
        | "xshard_prepare"
        | "xshard_decision"
        | "xshard_decision_certificate"
        | "matviews"
        | "plan_matviews"
        | "matview_operator_state"
        | "encryption_canary"
        | "storage_scrub_cursor"
        | "series_chunks"
        | "series_meta"
        | "series_projection_state" => Some(TableScope::StorePrivate),
        // `ledger` is retired; only the contract of an earlier generation still names it.
        name if name == "ledger" || GRAPH_SHARD_TABLES.contains(&name) => Some(TableScope::Serving),
        _ => None,
    }
}
