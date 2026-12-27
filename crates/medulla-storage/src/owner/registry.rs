use crate::owner::contract::expected_owner_table_contract;
use crate::owner::layout::OwnerLayout;
use crate::physical::manifest::TableContract;
use crate::physical::root::is_retired_prototype_table;
use crate::recovery::evidence::{
    copy_table, HashSnapshot, StrictRecoveryEvidence, StrictTableEvidence,
};
use medulla_storage_recovery::tables::open_declared_ledger_tables;
use redb::{
    Key, ReadTransaction, ReadableTable, TableDefinition, TableHandle, Value, WriteTransaction,
};
use sha2::{Digest, Sha256};

// Closed owner-table registry. These names and types are the manifest contract.
const RBAC: TableDefinition<'static, &str, &[u8]> = TableDefinition::new("rbac");
/// MEDULLA-DECISION-ENGINE-R036.106: one durable profile-use grant per grant id.
pub const RBAC_PROFILE_USE_GRANT: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("rbac_profile_use_grant");
/// MEDULLA-TYPED-PACKS-R805.3: data products, their contracts and access requests, one JSON row
/// each, keyed `product:<tenant>:<id>`, `contract:<tenant>:<id>` and
/// `request:<tenant>:<product>:<principal>`.
pub const RBAC_DATA_PRODUCT: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("rbac_data_product");
const JOB_TABLES_BYTES: [TableDefinition<'static, &str, &[u8]>; 3] = [
    TableDefinition::new("analytics_job_records"),
    TableDefinition::new("job_intents"),
    TableDefinition::new("analytics_job_knowledge_batches"),
];
const JOB_TABLES_STR: [TableDefinition<'static, &str, &str>; 3] = [
    TableDefinition::new("analytics_job_committed_results"),
    TableDefinition::new("job_idempotency_ledger"),
    TableDefinition::new("analytics_job_lease_by_worker"),
];
/// The retired analytics-job record table. Its records carried `cancel_requested`, `lease` and
/// `not_before_ms` beside a six-variant `state`; the records of the current layout are one
/// state with its data (`analytics_job_records`). The definition stays only so the offline
/// upgrade can hash, convert and delete the table of a `JOBS_BEFORE_JOB_MACHINE` file.
pub const ANALYTICS_JOBS_BEFORE_JOB_MACHINE: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("analytics_jobs");
/// The current analytics-job record table.
pub const ANALYTICS_JOB_RECORDS: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("analytics_job_records");
const JOB_META: TableDefinition<'static, &str, u64> =
    TableDefinition::new("analytics_job_scheduler_meta");
const READY_PRIORITY: TableDefinition<'static, (u32, i64, &str), ()> =
    TableDefinition::new("analytics_job_ready_by_priority");
const READY_CAPABILITY: TableDefinition<'static, (&str, u32, i64, &str), ()> =
    TableDefinition::new("analytics_job_ready_by_capability");
const LEASE_EXPIRY: TableDefinition<'static, (i64, &str), ()> =
    TableDefinition::new("analytics_job_lease_by_expiry");
const ACTIVE_TOTALS: TableDefinition<'static, &str, (u64, u64)> =
    TableDefinition::new("analytics_job_active_totals_by_tenant");
const BY_DEADLINE: TableDefinition<'static, (i64, &str), ()> =
    TableDefinition::new("analytics_job_by_deadline");
const CANCELLATION: TableDefinition<'static, &str, ()> =
    TableDefinition::new("analytics_job_cancellation_reconcile");
/// (tenant, queue) to (queued, running) task counts (MEDULLA-INGEST-WORKER-R001.4.1).
pub const TASK_QUEUE_TOTALS: TableDefinition<'static, (&str, &str), (u64, u64)> =
    TableDefinition::new("analytics_job_task_queue_totals");
/// (tenant, queue, created_at_ms, job id) of every non-terminal task.
/// One parked ingest task per task id: the canonical JSON of its `DeadLetterItem`
/// (MEDULLA-INGEST-WORKER-R001.9).
pub const TASK_DEAD_LETTERS: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("analytics_job_task_dead_letters");
pub const TASK_QUEUE_OLDEST: TableDefinition<'static, (&str, &str, i64, &str), ()> =
    TableDefinition::new("analytics_job_task_queue_oldest");
const STATECHARTS: [TableDefinition<'static, &str, &[u8]>; 2] = [
    TableDefinition::new("statechart_defs"),
    TableDefinition::new("statechart_instances"),
];
const TS_CHUNKS: TableDefinition<'static, (&str, u64), &[u8]> =
    TableDefinition::new("series_chunks");
const TS_ROWS: [TableDefinition<'static, &str, &[u8]>; 2] = [
    TableDefinition::new("series_meta"),
    TableDefinition::new("series_projection_state"),
];
pub const KV: TableDefinition<'static, (&str, &str), &[u8]> = TableDefinition::new("kv");
/// The retired KV-cache cold table. No current layout declares it: the cache's cold rung
/// is a namespace of the `kv` table. The definition stays only so the offline upgrade can
/// hash and delete the table of a `KV_BEFORE_NAMESPACE_COLD` file.
pub const KV_COLD: TableDefinition<'static, &[u8], &[u8]> = TableDefinition::new("eg_kvcache_cold");
/// The retired tables of a graph shard: the nodes and the edges, which are entries of sorted
/// blocks now (MEDULLA-FEDERATED-QUERY-R768.7), and the ledger, which is kept in memory only
/// (MEDULLA-DURABLE-KERNEL-R064.8). The definitions make the files of earlier generations that
/// the tests of their refusal read.
pub(crate) const GRAPH_SHARD_NODES: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("nodes");
pub(crate) const GRAPH_SHARD_EDGES: TableDefinition<'static, (&str, &str, &str, u32), &[u8]> =
    TableDefinition::new("edges");
pub(crate) const GRAPH_SHARD_LEDGER: TableDefinition<'static, (&str, u64), &str> =
    TableDefinition::new("ledger");
const PATH_INDEX: TableDefinition<'static, &str, &[u8]> = TableDefinition::new("path_index");
/// The ANN code buffers of one semantic index generation.
///
/// Keyed `(tenant, binding, generation, part)` -- the generation component is
/// what lets two generations of one binding coexist in the file while `N+1` is
/// built and `N` is still serving. A flat key could not: the previous durable
/// form wrote the fixed names `meta`/`codes`/`refine`, so a second generation
/// overwrote the serving one in place. The `part` component bounds a single
/// stored value, so a code buffer is chunked rather than written as one
/// multi-hundred-megabyte row.
///
/// Public because it is the one declaration of this table: the semantic domain
/// addresses it through the layout-bounded owner write/read handles, and a
/// second hand-written `TableDefinition` in a consumer crate is exactly the
/// drift `validate_owner_registry_equality` exists to refuse.
pub const ANN_CODES: TableDefinition<'static, (&str, &str, u64, &str), &[u8]> =
    TableDefinition::new("eg_ann");
// The SQL catalog/row store owned by `medulla-query`. Declared here because
// RF-RULING-004 puts the complete physical table registry in the storage
// kernel: a consumer crate that declares its own tables is a second physical
// authority.
//
// There is no `__sql_mutation_*__` table in this set. RF-RULING-006 retired
// `medulla-query`'s private admit/idempotency/OCC/fence/outbox ledger onto
// `MutationKernel`'s: a second mutation ledger inside one kernel-owned file
// is exactly what RF-RULING-004 forbids. The SQL layout is owner rows only.
/// The one tenant-wide SQL source identity/epoch row. It lives in the same
/// owner file as the catalog and rows so a fresh catalog mutation can advance
/// the source epoch in the same owner write; it is not a second ledger.
pub const SQL_SOURCE_AUTHORITY: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("__sql_source_authority__");
/// Provider progress owned by SQL, not another mutation ledger. Keys are
/// `(verified tenant, source, partition)`; values are bounded typed MessagePack
/// checkpoint records supplied by the SQL source adapter.
pub const SQL_SOURCE_CHECKPOINTS: TableDefinition<'static, (&str, &str, &str), &[u8]> =
    TableDefinition::new("__sql_source_checkpoints__");
/// Durable generations of the maintained SQL ANN authority (RF-019, EH-352).
/// Keyed `(index key, generation, part)`: part 0 of a generation is its
/// manifest and parts 1.. are its bounded payload chunks, so two generations of
/// one index coexist while the next is written. Generation 0 is the live
/// pointer row naming the generation reopen serves.
pub const SQL_ANN_GENERATIONS: TableDefinition<'static, (&str, u64, u64), &[u8]> =
    TableDefinition::new("__sql_ann_generations__");
/// The changed-row log of every ANN-indexed SQL table: `(table, row id) ->
/// source epoch` of the row's last change, written in the same owner write as
/// the change. Row id `u64::MAX` (never allocated) holds the table's last
/// change epoch, which is what per-table ANN staleness compares against.
pub const SQL_ANN_DIRTY: TableDefinition<'static, (&str, u64), u64> =
    TableDefinition::new("__sql_ann_dirty__");
/// User-managed edge-native indexes (EH-351/EH-352): `(graph, index name) ->
/// msgpack spec`. Their generations share `__sql_ann_generations__`.
pub const SQL_EDGE_INDEXES: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("__sql_edge_indexes__");
/// The table catalog: table name -> MessagePack `TableSchema`.
pub const SQL_CATALOG: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("__sql_catalog__");
const SQL_STR_BYTES: [TableDefinition<'static, &str, &[u8]>; 7] = [
    SQL_CATALOG,
    TableDefinition::new("__sql_functions__"),
    TableDefinition::new("__sql_ann_indexes__"),
    TableDefinition::new("__sql_secondary_indexes__"),
    TableDefinition::new("__sql_secondary_index_entries__"),
    TableDefinition::new("__sql_hypertables__"),
    SQL_SOURCE_AUTHORITY,
];
const SQL_STR_STR: [TableDefinition<'static, &str, &str>; 2] = [
    TableDefinition::new("__sql_views__"),
    TableDefinition::new("__sql_extensions__"),
];
const SQL_ROWS: TableDefinition<'static, (&str, u64), &[u8]> = TableDefinition::new("__sql_rows__");
/// The per-table physical rowid allocator: table name -> next rowid.
pub const SQL_SEQ: TableDefinition<'static, &str, u64> = TableDefinition::new("__sql_seq__");
/// Named sequences (MEDULLA-ENGINE-PARITY-R013.1/R013.2): four `u64` entries per
/// sequence (`start`, `increment`, `cache`, `high_mark`) under
/// [`medulla_storage_schema::sql_names::sequence_row_key`]. A `SERIAL` column draws its values from
/// `<table>_<column>_seq` here; the rowid allocator in `__sql_seq__` is only the
/// physical row key.
pub const SQL_SEQUENCES: TableDefinition<'static, &str, u64> =
    TableDefinition::new("__sql_sequences__");

/// The trigger reaction ledger (MEDULLA-ENGINE-PARITY-R012.2): append-only
/// `TriggerReaction` records under [`medulla_storage_schema::sql_names::trigger_reaction_key`], plus one statement
/// counter per scope under [`medulla_storage_schema::sql_names::trigger_statement_counter_key`].
pub const SQL_TRIGGER_REACTIONS: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("__sql_trigger_reactions__");

/// The materialized-view catalog (MEDULLA-ENGINE-PARITY-R014.1): view name ->
/// MessagePack `MatViewSpec`. The result rows live in a user table of the same name.
pub const SQL_MATVIEWS: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("__sql_matviews__");

/// Logical resource name of the bootstrap scope every catalog read and every
/// one-shot DDL/DML write of one SQL store runs under. Its tenant half is the
/// store's own owner scope, which is how an offline upgrade recovers the scopes
/// a file has served.
pub const SQL_BOOTSTRAP_RESOURCE: &str = "sql-user-tables";

/// `SERIAL` sequence defaults: first value, step and values reserved per write.
pub const SERIAL_SEQUENCE_START: u64 = 1;
/// See [`SERIAL_SEQUENCE_START`].
pub const SERIAL_SEQUENCE_INCREMENT: u64 = 1;
/// See [`SERIAL_SEQUENCE_START`].
pub const SERIAL_SEQUENCE_CACHE: u64 = 32;
const SQL_CATALOG_VERSIONS: TableDefinition<'static, &str, u64> =
    TableDefinition::new("__sql_schema_catalog_versions__");
const SQL_SCHEMA_VERSIONS: TableDefinition<'static, (&str, &str), u64> =
    TableDefinition::new("__sql_schema_versions__");
const SQL_SCHEMA_MIGRATIONS: TableDefinition<'static, (&str, &str, &str), &[u8]> =
    TableDefinition::new("__sql_schema_migrations__");
const SQL_SCHEMA_MIGRATION_ORDER: TableDefinition<'static, (&str, &str, u64), &str> =
    TableDefinition::new("__sql_schema_migration_order__");
const SQL_SCHEMA_CATALOG_ORDER: TableDefinition<'static, (&str, u64), &str> =
    TableDefinition::new("__sql_schema_catalog_order__");
// The SQL/PGQ property-graph catalog, persisted in the same catalog transaction
// as the relations it depends on. It was written by `medulla-query` without ever
// being declared here, so it was invisible to the manifest digest, the strict
// backup and the recovery census; the SQL kernel cutover made that reachable
// and it is declared now.
const SQL_PROPERTY_GRAPHS: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("__sql_property_graphs__");
const SQL_PROPERTY_GRAPH_SEQ: TableDefinition<'static, &str, u64> =
    TableDefinition::new("__sql_property_graph_seq__");
const BLOB_CHUNKS: TableDefinition<'static, &str, &[u8]> = TableDefinition::new("cas_chunks");
const BLOB_OBJECTS: TableDefinition<'static, &str, &[u8]> = TableDefinition::new("cas_blobs");
const BLOB_REFS: TableDefinition<'static, &str, u64> = TableDefinition::new("cas_refcount");
const BLOB_UPLOADS: TableDefinition<'static, u64, &[u8]> = TableDefinition::new("cas_uploads");
// Holder-scoped blob references: one row per (digest, holder), the only rows
// `cas_refcount` counts. Retention records each manifest's latest commit time
// for the GC grace period; counters hold the never-reused upload cursor
// high-water mark.
const BLOB_HOLDERS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("cas_holders");
const BLOB_RETENTION: TableDefinition<'static, &str, u64> = TableDefinition::new("cas_retention");
const BLOB_COUNTERS: TableDefinition<'static, &str, u64> = TableDefinition::new("cas_counters");
pub const SEMANTIC_BINDINGS: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("semantic_bindings");
pub const SEMANTIC_HEADS: TableDefinition<'static, (&str, &str), u64> =
    TableDefinition::new("semantic_binding_heads");
pub const SEMANTIC_STAGES: TableDefinition<'static, (&str, &str, &str), &[u8]> =
    TableDefinition::new("semantic_stage_transitions");
/// The binding's durable authority record (model identity and dimensions),
/// keyed `(tenant, binding)` -- one per binding, not per generation.
///
/// Public because the semantic domain addresses it through the layout-bounded
/// owner handles; a second hand-written declaration in a consumer crate is the
/// drift `validate_owner_registry_equality` exists to refuse.
pub const SEMANTIC_STATES: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("semantic_binding_state_transitions");
pub const SEMANTIC_SOURCE_PROGRESS: TableDefinition<'static, (&str, &str, u64, &str), &[u8]> =
    TableDefinition::new("semantic_source_progress");
/// The binding's live-generation pointer, keyed `(tenant, binding)`. One row,
/// so two live generations of one binding are structurally impossible.
///
/// Public because the semantic domain addresses it through the layout-bounded
/// owner handles; a second hand-written declaration in a consumer crate is the
/// drift `validate_owner_registry_equality` exists to refuse.
pub const SEMANTIC_POINTERS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("semantic_active_pointers");
pub const SEMANTIC_DEAD_LETTERS: TableDefinition<'static, (&str, &str, &str, u32), &[u8]> =
    TableDefinition::new("semantic_dead_letters");
pub const SEMANTIC_TOMBSTONES: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("semantic_tombstones");
pub const SEMANTIC_SQL_SOURCES: TableDefinition<'static, (&str, &str, u64, &str), &[u8]> =
    TableDefinition::new("semantic_sql_source_manifests");
pub const SEMANTIC_GRAPH_PROJECTIONS: TableDefinition<'static, (&str, &str, u64, &str), &[u8]> =
    TableDefinition::new("semantic_graph_projection_manifests");
pub const SEMANTIC_AUTH_RECEIPTS: TableDefinition<'static, (&str, &str, u64, &str), &[u8]> =
    TableDefinition::new("semantic_authorization_receipts");
pub const SEMANTIC_CHECKPOINTS: TableDefinition<'static, (&str, &str, u64, &str), &[u8]> =
    TableDefinition::new("semantic_generation_checkpoints");
/// The exact current checkpoint for one `(tenant, binding, generation,
/// source_revision, stage)`. The value is the canonical checkpoint bytes;
/// the semantic owner cross-checks it against `SEMANTIC_CHECKPOINTS` before
/// treating the row as authority.
pub const SEMANTIC_CHECKPOINT_HEADS: TableDefinition<
    'static,
    (&str, &str, u64, &str, &str),
    &[u8],
> = TableDefinition::new("semantic_generation_checkpoint_heads");
pub const SEMANTIC_LEXICAL: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("semantic_lexical_manifests");
pub const SEMANTIC_ANN: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("semantic_ann_manifests");
pub const SEMANTIC_VECTORS: TableDefinition<'static, (&str, &str, u64, &str), &[u8]> =
    TableDefinition::new("semantic_vectors");
/// MEDULLA-UNIFIED-DATA-PLANE-R040.3: one `ModalityCheckRecord` per model,
/// binding and modality, keyed `(tenant, binding, model_version, model_id,
/// modality)`. Written by the S4 and S5 stages.
pub const SEMANTIC_MODALITY_CHECKS: TableDefinition<'static, (&str, &str, u64, &str, &str), &[u8]> =
    TableDefinition::new("modality_check_records");
/// MEDULLA-UNIFIED-DATA-PLANE-R040.3: the measured recall at k of one stage
/// and modality, keyed `(tenant, binding, generation, stage, modality)`.
pub const SEMANTIC_STAGE_RECEIPTS: TableDefinition<'static, (&str, &str, u64, &str, &str), &[u8]> =
    TableDefinition::new("stage_receipts");
/// MEDULLA-UNIFIED-DATA-PLANE-R040.5: the stored `PromotionVerdict` of one
/// gated activation, keyed `(tenant, binding, generation)`.
pub const SEMANTIC_PROMOTION_VERDICTS: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("promotion_verdicts");
/// MEDULLA-UNIFIED-DATA-PLANE-R040.3: the per-binding embedding-version tag of
/// one stored vector, keyed `(tenant, binding, vector_id)`.
pub const SEMANTIC_EMBEDDING_VERSION_TAGS: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("embedding_version_tags");
// Root-binary sidecar owner files. Each is one physical file with one fixed
// native `ControlPlane` serving scope, so each declares its own layout rather
// than sharing one: the census is exact, and a shared layout would force every
// one of these files to carry every other's table.
const REQUEST_REPLAY: TableDefinition<'static, &str, u64> =
    TableDefinition::new("verified_request_replay");
const VIZ_PROVENANCE: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("viz_provenance");
const COLD_GRAPHS: TableDefinition<'static, &str, &[u8]> = TableDefinition::new("cold_graphs");
const TENANT_CATALOG: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("tenant_catalog");
const NODE_INFO: TableDefinition<'static, u64, &[u8]> = TableDefinition::new("node_info");
const NODE_INFO_META: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("node_info_meta");
const CLUSTER_HIERARCHY: TableDefinition<'static, &str, &[u8]> =
    TableDefinition::new("cluster_hierarchy");
/// Append-only Agent Library revisions. The revision is part of the key so
/// retained definitions and tombstones remain available after the head moves.
pub const AGENT_LIBRARY_REVISIONS: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("agent_library");
/// Current head revision for each `(tenant, agent)` pair.
pub const AGENT_LIBRARY_HEADS: TableDefinition<'static, (&str, &str), u64> =
    TableDefinition::new("agent_library_heads");
/// Append-only agent GRAPH revisions (RF-ADR-008), in the SAME owner as the
/// entries they compose. A graph is a composition of Agent Library entries, not
/// a separate entity family, so a second physical owner would split one
/// authority in two (RF-RULING-004) -- and its revision/replay/receipt/outbox
/// evidence would then have to be reconciled across two files to answer a
/// single question.
pub const AGENT_GRAPH_REVISIONS: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("agent_graph");
/// Current head revision for each `(tenant, graph)` pair.
pub const AGENT_GRAPH_HEADS: TableDefinition<'static, (&str, &str), u64> =
    TableDefinition::new("agent_graph_heads");
/// Append-only agent COMPONENT revisions (RF-ADR-008 layer 1): the model
/// profiles, prompts, tools, MCP servers/prompts/resources, skills, schemas
/// and predicates that agents are assembled from. Same owner as the agents and
/// graphs that reference them, so one question about an agent system is one
/// file (RF-RULING-004).
pub const AGENT_COMPONENT_REVISIONS: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("agent_component");
/// Current head revision for each `(tenant, component)` pair.
pub const AGENT_COMPONENT_HEADS: TableDefinition<'static, (&str, &str), u64> =
    TableDefinition::new("agent_component_heads");
/// Every component head by what it is: `(tenant, kind, component)` to the head revision
/// (MEDULLA-DECISION-ENGINE-R127.2.1). Written with the head in one transaction, so a read of one
/// kind passes over nothing else however many components the tenant holds.
pub const AGENT_COMPONENT_KINDS: TableDefinition<'static, (&str, &str, &str), u64> =
    TableDefinition::new("agent_component_kinds");
/// Append-only agent TEMPLATE revisions (RF-ADR-008 item C): a published agent
/// plus its declared axes of variation. Same owner as the components, agents
/// and graphs its base is assembled from -- a template is a generator of
/// ordinary library entries, not a separate entity family, so a fourth
/// physical store would split one authority (RF-RULING-004).
pub const AGENT_TEMPLATE_REVISIONS: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("agent_template");
/// Current head revision for each `(tenant, template)` pair.
pub const AGENT_TEMPLATE_HEADS: TableDefinition<'static, (&str, &str), u64> =
    TableDefinition::new("agent_template_heads");
/// Current ConnectorPack head and last receipt per tenant and connector.
pub const CONNECTOR_PACK_HEADS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("connector_pack_heads");
/// What the current ConnectorPack head is compared and judged by, per tenant and connector: a row
/// that grows with the tools of the pack, beside a head that does not.
pub const CONNECTOR_PACK_RELEASES: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("connector_pack_releases");
/// Current ConnectorPack membership per tenant, connector and entry URI.
pub const CONNECTOR_PACK_MEMBERS: TableDefinition<'static, (&str, &str, &str), &[u8]> =
    TableDefinition::new("connector_pack_members");
/// Immutable import provenance per tenant, connector and binding revision.
pub const CONNECTOR_PACK_IMPORTS: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("connector_pack_imports");
/// Revision-scoped liveness links to engine-owned component bodies.
pub const CONNECTOR_PACK_BODY_HOLDERS: TableDefinition<'static, (&str, &str, &str, u64), &[u8]> =
    TableDefinition::new("connector_pack_body_holders");
/// Administrative importer binding per tenant and connector.
pub const CONNECTOR_PACK_BINDINGS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("connector_pack_bindings");
/// One durable joined configuration revision per tenant and MCP server.
pub const MCP_CATALOG_CONFIGS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("mcp_catalog_configs");
/// One durable catalog generation per tenant, server and authorization scope.
pub const MCP_CATALOG_SCOPES: TableDefinition<'static, (&str, &str, &str), &[u8]> =
    TableDefinition::new("mcp_catalog_scopes");
/// MEDULLA-DURABLE-KERNEL-R094.7.1: the known concept ids, one row per
/// `(tenant, concept id)`, valued with the claiming repository and admission time.
pub const CONCEPT_IDS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("concept_ids");
/// MEDULLA-DURABLE-KERNEL-R094.7.1: one `superseded_by` edge per
/// `(tenant, superseded id, successor id)`, valued with repository and admission time.
pub const CONCEPT_LINEAGE_EDGES: TableDefinition<'static, (&str, &str, &str), &[u8]> =
    TableDefinition::new("concept_lineage_edges");
/// One durable learned reward per tenant and designated entity
/// (MEDULLA-DECISION-ENGINE-R172.5.1).
pub const CAPABILITY_REWARD: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("capability_reward");
/// Decide-layer job rows, evaluation receipts and fit drafts, keyed
/// `(tenant, "job:<id>" | "receipt:<digest>" | "draft:<sha256>")`. Written once,
/// never updated: a job runs to a terminal state inside its submit.
pub const DECISION_ARTIFACTS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("decision_artifacts");
/// Committed decision records, verbatim, per tenant and record id. Written in
/// the same Agent Library transaction as the `DecisionRecord` component
/// revision that names it, and never deleted: a record is immutable evidence
/// a published graph may pin (DECIDE-LAYER-DESIGN §4.5).
pub const DECISION_RECORDS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("decision_records");
/// D18 source change sets are immutable after creation.
pub const WRITE_BACK_CHANGE_SETS: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("write_back_change_sets");
/// One tenant-scoped idempotency binding per source effect.
pub const WRITE_BACK_IDEMPOTENCY: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("write_back_idempotency");
/// Append-only write-back and reconciliation receipt stream.
pub const WRITE_BACK_RECEIPTS: TableDefinition<'static, (&str, &str, u64), &[u8]> =
    TableDefinition::new("write_back_receipts");
/// Next append position for one change set's receipt stream.
pub const WRITE_BACK_RECEIPT_HEADS: TableDefinition<'static, (&str, &str), u64> =
    TableDefinition::new("write_back_receipt_heads");
/// MEDULLA-DECISION-ENGINE-R113.3.1.1: one retry allowance per tenant and
/// denied decision, keyed `(tenant, denied_decision_id)`. The value is the
/// typed `RetryAllowance` state (`issued`, then `consumed`). A `consumed` row
/// is the tombstone: it is retained forever and never deleted or reset.
pub const DECISION_RETRY_ALLOWANCES: TableDefinition<'static, (&str, &str), &[u8]> =
    TableDefinition::new("decision_retry_allowance");

macro_rules! visit_owner_tables {
    ($layout:expr, $visit:ident) => {{
        match $layout {
            OwnerLayout::LedgerOnly => {}
            OwnerLayout::Rbac => {
                $visit!(RBAC);
                $visit!(RBAC_PROFILE_USE_GRANT);
                $visit!(RBAC_DATA_PRODUCT);
            }
            OwnerLayout::Jobs => {
                for table in JOB_TABLES_BYTES {
                    $visit!(table);
                }
                for table in JOB_TABLES_STR {
                    $visit!(table);
                }
                $visit!(JOB_META);
                $visit!(READY_PRIORITY);
                $visit!(READY_CAPABILITY);
                $visit!(LEASE_EXPIRY);
                $visit!(ACTIVE_TOTALS);
                $visit!(BY_DEADLINE);
                $visit!(CANCELLATION);
                $visit!(TASK_QUEUE_TOTALS);
                $visit!(TASK_QUEUE_OLDEST);
                $visit!(TASK_DEAD_LETTERS);
            }
            OwnerLayout::Statechart => {
                for table in STATECHARTS {
                    $visit!(table);
                }
            }
            OwnerLayout::TimeSeries => {
                $visit!(TS_CHUNKS);
                for table in TS_ROWS {
                    $visit!(table);
                }
            }
            OwnerLayout::Kv => {
                $visit!(KV);
            }
            OwnerLayout::PathIndex => $visit!(PATH_INDEX),
            OwnerLayout::Sql => {
                for table in SQL_STR_BYTES {
                    $visit!(table);
                }
                for table in SQL_STR_STR {
                    $visit!(table);
                }
                $visit!(SQL_ROWS);
                $visit!(SQL_SEQ);
                $visit!(SQL_CATALOG_VERSIONS);
                $visit!(SQL_SCHEMA_VERSIONS);
                $visit!(SQL_SCHEMA_MIGRATIONS);
                $visit!(SQL_SCHEMA_MIGRATION_ORDER);
                $visit!(SQL_SCHEMA_CATALOG_ORDER);
                $visit!(SQL_PROPERTY_GRAPHS);
                $visit!(SQL_PROPERTY_GRAPH_SEQ);
                $visit!(SQL_SOURCE_CHECKPOINTS);
                $visit!(SQL_ANN_GENERATIONS);
                $visit!(SQL_ANN_DIRTY);
                $visit!(SQL_EDGE_INDEXES);
                $visit!(SQL_SEQUENCES);
                $visit!(SQL_TRIGGER_REACTIONS);
                $visit!(SQL_MATVIEWS);
            }
            OwnerLayout::Blob => {
                $visit!(BLOB_CHUNKS);
                $visit!(BLOB_OBJECTS);
                $visit!(BLOB_REFS);
                $visit!(BLOB_UPLOADS);
                $visit!(BLOB_HOLDERS);
                $visit!(BLOB_RETENTION);
                $visit!(BLOB_COUNTERS);
            }
            OwnerLayout::SemanticIndex => {
                $visit!(SEMANTIC_BINDINGS);
                $visit!(SEMANTIC_HEADS);
                $visit!(SEMANTIC_STAGES);
                $visit!(SEMANTIC_STATES);
                $visit!(SEMANTIC_SOURCE_PROGRESS);
                $visit!(SEMANTIC_POINTERS);
                $visit!(SEMANTIC_DEAD_LETTERS);
                $visit!(SEMANTIC_TOMBSTONES);
                $visit!(SEMANTIC_SQL_SOURCES);
                $visit!(SEMANTIC_GRAPH_PROJECTIONS);
                $visit!(SEMANTIC_AUTH_RECEIPTS);
                $visit!(SEMANTIC_CHECKPOINTS);
                $visit!(SEMANTIC_CHECKPOINT_HEADS);
                $visit!(SEMANTIC_LEXICAL);
                $visit!(SEMANTIC_ANN);
                $visit!(SEMANTIC_VECTORS);
                $visit!(ANN_CODES);
                $visit!(SEMANTIC_MODALITY_CHECKS);
                $visit!(SEMANTIC_STAGE_RECEIPTS);
                $visit!(SEMANTIC_PROMOTION_VERDICTS);
                $visit!(SEMANTIC_EMBEDDING_VERSION_TAGS);
            }
            OwnerLayout::RequestReplay => $visit!(REQUEST_REPLAY),
            OwnerLayout::VizProvenance => $visit!(VIZ_PROVENANCE),
            OwnerLayout::ColdTier => $visit!(COLD_GRAPHS),
            OwnerLayout::TenantCatalog => $visit!(TENANT_CATALOG),
            OwnerLayout::NodeInfo => {
                $visit!(NODE_INFO);
                $visit!(NODE_INFO_META);
            }
            OwnerLayout::ClusterHierarchy => $visit!(CLUSTER_HIERARCHY),
            OwnerLayout::GraphShard => {
                crate::owner::graph_shard::visit_graph_shard_tables!($visit)
            }
            OwnerLayout::AgentLibrary => {
                $visit!(AGENT_LIBRARY_REVISIONS);
                $visit!(AGENT_LIBRARY_HEADS);
                $visit!(AGENT_GRAPH_REVISIONS);
                $visit!(AGENT_GRAPH_HEADS);
                $visit!(AGENT_COMPONENT_REVISIONS);
                $visit!(AGENT_COMPONENT_HEADS);
                $visit!(AGENT_COMPONENT_KINDS);
                $visit!(AGENT_TEMPLATE_REVISIONS);
                $visit!(AGENT_TEMPLATE_HEADS);
                $visit!(CONNECTOR_PACK_HEADS);
                $visit!(CONNECTOR_PACK_RELEASES);
                $visit!(CONNECTOR_PACK_MEMBERS);
                $visit!(CONNECTOR_PACK_IMPORTS);
                $visit!(CONNECTOR_PACK_BODY_HOLDERS);
                $visit!(CONNECTOR_PACK_BINDINGS);
                $visit!(MCP_CATALOG_CONFIGS);
                $visit!(MCP_CATALOG_SCOPES);
                $visit!(CONCEPT_IDS);
                $visit!(CONCEPT_LINEAGE_EDGES);
                $visit!(DECISION_ARTIFACTS);
                $visit!(DECISION_RECORDS);
                $visit!(WRITE_BACK_CHANGE_SETS);
                $visit!(WRITE_BACK_IDEMPOTENCY);
                $visit!(WRITE_BACK_RECEIPTS);
                $visit!(WRITE_BACK_RECEIPT_HEADS);
                $visit!(CAPABILITY_REWARD);
                $visit!(DECISION_RETRY_ALLOWANCES);
            }
            OwnerLayout::BranchRegistry => {
                $visit!(medulla_storage_recovery::owner::branch_registry::BRANCH_REGISTRY)
            }
            OwnerLayout::RetrievalState => $visit!(crate::owner::retrieval_state::DOC_STATE),
            OwnerLayout::SchedulerConfig => {
                $visit!(crate::owner::scheduler_config::SCHEDULER_CONFIG)
            }
            OwnerLayout::GraphSourceBindings => {
                $visit!(crate::owner::graph_source_bindings::GRAPH_SOURCE_BINDINGS)
            }
            OwnerLayout::ObserveStartup => {
                $visit!(medulla_storage_recovery::owner::observe_startup::OBSERVE_STARTUP_REPORT)
            }
        }
    }};
}

pub(crate) fn open_declared_owner_tables(
    wtx: &WriteTransaction,
    layout: OwnerLayout,
) -> Result<(), String> {
    validate_owner_registry_equality()?;
    macro_rules! open {
        ($table:expr) => {{
            open_table(wtx, $table)?;
        }};
    }
    visit_owner_tables!(layout, open);
    Ok(())
}

/// Prove every declared owner table of `layout` opens under `rtx`, after checking the owner
/// registry agrees with the table contract. The white-box storage suite calls this across
/// the crate edge.
pub fn validate_declared_owner_tables(
    rtx: &ReadTransaction,
    layout: OwnerLayout,
) -> Result<(), String> {
    validate_owner_registry_equality()?;
    macro_rules! validate {
        ($table:expr) => {{
            validate_table(rtx, $table)?;
        }};
    }
    visit_owner_tables!(layout, validate);
    validate_table_census(
        rtx.list_tables().map_err(|error| error.to_string())?,
        rtx.list_multimap_tables()
            .map_err(|error| error.to_string())?,
        layout,
    )
}

/// Validate the complete closed declaration before opening any table through a
/// write transaction. This ordering prevents a missing table from being
/// recreated as an accidental repair path by `WriteTransaction::open_table`.
pub(crate) fn validate_declared_tables_write(
    wtx: &WriteTransaction,
    layout: OwnerLayout,
) -> Result<(), String> {
    validate_table_census(
        wtx.list_tables().map_err(|error| error.to_string())?,
        wtx.list_multimap_tables()
            .map_err(|error| error.to_string())?,
        layout,
    )?;
    open_declared_ledger_tables(wtx)?;
    open_declared_owner_tables(wtx, layout)
}

fn validate_table_census<N, M>(normal: N, multimap: M, layout: OwnerLayout) -> Result<(), String>
where
    N: IntoIterator,
    N::Item: redb::TableHandle,
    M: IntoIterator,
    M::Item: redb::MultimapTableHandle,
{
    let expected = medulla_storage_recovery::tables::ledger_table_names()
        .into_iter()
        .chain(owner_table_names(layout).iter().copied())
        .map(str::to_string)
        .collect::<std::collections::BTreeSet<_>>();
    let actual = normal
        .into_iter()
        .map(|table| table.name().to_string())
        .collect::<std::collections::BTreeSet<_>>();
    if actual != expected {
        let names = |left: &std::collections::BTreeSet<String>, right| {
            left.difference(right)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        };
        return Err(format!(
            "mutation store table census differs from its closed manifest: unknown tables [{}], \
             missing tables [{}]",
            names(&actual, &expected),
            names(&expected, &actual)
        ));
    }
    if multimap.into_iter().next().is_some() {
        return Err("mutation store contains an undeclared multimap table".to_string());
    }
    Ok(())
}

pub(crate) fn copy_declared_owner_tables(
    source: &ReadTransaction,
    target: &WriteTransaction,
    layout: OwnerLayout,
) -> Result<u64, String> {
    let mut rows = 0;
    macro_rules! copy {
        ($table:expr) => {{
            rows += copy_table(source, target, $table)?;
        }};
    }
    visit_owner_tables!(layout, copy);
    Ok(rows)
}

pub(crate) fn prove_declared_owner_rows(
    source: &ReadTransaction,
    target: &ReadTransaction,
    layout: OwnerLayout,
    proof: &mut Sha256,
) -> Result<(), String> {
    macro_rules! prove {
        ($table:expr) => {{
            crate::recovery::semantic_merge::prove_table_rows(source, target, $table, proof)?;
        }};
    }
    visit_owner_tables!(layout, prove);
    Ok(())
}

/// A v2 semantic owner for one binding cannot contribute rows for another
/// tenant or binding to a tenant-owned merge. Every SemanticIndex owner-table
/// key begins with the same `(tenant, binding)` pair.
pub(crate) fn prove_semantic_partition(
    source: &ReadTransaction,
    tenant: &str,
    binding: &str,
) -> Result<(), String> {
    macro_rules! partition {
        ($table:expr) => {{
            let table = source
                .open_table($table)
                .map_err(|error| error.to_string())?;
            for row in table.iter().map_err(|error| error.to_string())? {
                let (key, _) = row.map_err(|error| error.to_string())?;
                if key.value().0 != tenant || key.value().1 != binding {
                    return Err("semantic owner row escaped its tenant binding".to_string());
                }
            }
        }};
    }
    partition!(SEMANTIC_BINDINGS);
    partition!(SEMANTIC_HEADS);
    partition!(SEMANTIC_STAGES);
    partition!(SEMANTIC_STATES);
    partition!(SEMANTIC_SOURCE_PROGRESS);
    partition!(SEMANTIC_POINTERS);
    partition!(SEMANTIC_DEAD_LETTERS);
    partition!(SEMANTIC_TOMBSTONES);
    partition!(SEMANTIC_SQL_SOURCES);
    partition!(SEMANTIC_GRAPH_PROJECTIONS);
    partition!(SEMANTIC_AUTH_RECEIPTS);
    partition!(SEMANTIC_CHECKPOINTS);
    partition!(SEMANTIC_CHECKPOINT_HEADS);
    partition!(SEMANTIC_LEXICAL);
    partition!(SEMANTIC_ANN);
    partition!(SEMANTIC_VECTORS);
    partition!(ANN_CODES);
    partition!(SEMANTIC_MODALITY_CHECKS);
    partition!(SEMANTIC_STAGE_RECEIPTS);
    partition!(SEMANTIC_PROMOTION_VERDICTS);
    partition!(SEMANTIC_EMBEDDING_VERSION_TAGS);
    Ok(())
}

pub(crate) fn hash_declared_owner_tables(
    source: HashSnapshot<'_>,
    layout: OwnerLayout,
    hasher: &mut Sha256,
    tables: &mut Vec<StrictTableEvidence>,
) -> Result<u64, String> {
    let mut rows = 0;
    macro_rules! hash {
        ($table:expr) => {{
            let (count, fingerprint) = source.hash_table(hasher, $table)?;
            rows += count;
            tables.push(StrictTableEvidence {
                table_id: $table.name().to_string(),
                rows: count,
                fingerprint,
            });
        }};
    }
    visit_owner_tables!(layout, hash);
    Ok(rows)
}

/// Hash precisely the typed tables named by an inspected SQL predecessor.
/// Omitted tables have not yet been created, so a current-layout hash would
/// either create authority by accident or fail before the offline upgrade.
pub(crate) fn predecessor_evidence(
    source: HashSnapshot<'_>,
    layout: OwnerLayout,
    owner_tables: &[&str],
) -> Result<StrictRecoveryEvidence, String> {
    let mut hasher = Sha256::new();
    let mut tables = Vec::new();
    let mut rows = 0;
    macro_rules! hash_predecessor {
        ($table:expr) => {{
            if medulla_storage_recovery::tables::ledger_table_names().contains(&$table.name())
                || owner_tables.contains(&$table.name())
            {
                let (count, fingerprint) = source.hash_table(&mut hasher, $table)?;
                rows += count;
                tables.push(StrictTableEvidence {
                    table_id: $table.name().to_string(),
                    rows: count,
                    fingerprint,
                });
            }
        }};
    }
    medulla_storage_recovery::visit_ledger_tables!(hash_predecessor);
    let ledger_rows = rows;
    visit_owner_tables!(layout, hash_predecessor);
    // A predecessor may still carry a table the current layout retired.
    if layout == OwnerLayout::Kv {
        hash_predecessor!(KV_COLD);
    }
    if layout == OwnerLayout::Jobs {
        hash_predecessor!(ANALYTICS_JOBS_BEFORE_JOB_MACHINE);
    }
    Ok(StrictRecoveryEvidence {
        ledger_rows,
        owner_rows: rows - ledger_rows,
        fingerprint: hasher.finalize().into(),
        tables,
    })
}

pub(crate) fn sql_predecessor_evidence(
    source: HashSnapshot<'_>,
    owner_tables: &[&str],
) -> Result<StrictRecoveryEvidence, String> {
    predecessor_evidence(source, OwnerLayout::Sql, owner_tables)
}

/// Every owner table a declared predecessor of `layout` carries that the current layout no
/// longer declares, including a table renamed in place (see [`renamed_owner_table_names`]).
/// Their definitions serve predecessor validation and the offline upgrade only; nothing
/// opens them at a normal open. This is the census the durable-table registration gate
/// reads for a defined table the current layout does not declare.
pub(crate) fn retired_owner_table_names(layout: OwnerLayout) -> &'static [&'static str] {
    match layout {
        OwnerLayout::Kv => &["eg_kvcache_cold"],
        OwnerLayout::Jobs => &["analytics_jobs"],
        OwnerLayout::GraphShard => &medulla_storage_schema::graph_shard::RETIRED,
        _ => &[],
    }
}

/// Put the contract of the dropped table `name` where the earlier generations had it. The
/// layout digest hashes the contracts in order, so a frozen digest needs the old position: the
/// nodes, the edges and the ledger of a graph shard stood before `semantic_store`, any other
/// dropped table at the end.
pub(crate) fn insert_dropped_contract(
    contracts: &mut Vec<TableContract>,
    layout: OwnerLayout,
    name: &str,
) {
    let at = (layout == OwnerLayout::GraphShard)
        .then(|| {
            contracts
                .iter()
                .position(|contract| contract.table_id == "semantic_store")
        })
        .flatten()
        .unwrap_or(contracts.len());
    contracts.insert(at, super::contract::table_contract(name, Some(layout)));
}

/// The retired tables a predecessor carries in addition to its contract list's current
/// positions: [`retired_owner_table_names`] without the tables renamed in place, whose
/// predecessor contract already sits in the position of the table that replaced them.
pub(crate) fn dropped_owner_table_names(layout: OwnerLayout) -> Vec<&'static str> {
    let renamed = renamed_owner_table_names(layout);
    retired_owner_table_names(layout)
        .iter()
        .copied()
        .filter(|name| !renamed.iter().any(|(retired, _)| retired == name))
        .collect()
}

/// The owner tables a layout renamed in place, as `(retired name, current name)`. A
/// predecessor's contract list keeps the retired table in the position of the table that
/// replaced it, because the layout digest hashes the contracts in order and a predecessor's
/// frozen digest has to be reproduced exactly.
pub(crate) fn renamed_owner_table_names(
    layout: OwnerLayout,
) -> &'static [(&'static str, &'static str)] {
    match layout {
        OwnerLayout::Jobs => &[("analytics_jobs", "analytics_job_records")],
        _ => &[],
    }
}

/// Exact sorted physical table names for a closed owner layout.
///
/// Snapshot providers use this projection to bind their static section
/// manifest without duplicating the mutation-store registry.
pub fn declared_table_names(layout: OwnerLayout) -> Vec<&'static str> {
    let mut names = medulla_storage_recovery::tables::ledger_table_names();
    names.extend_from_slice(owner_table_names(layout));
    names.sort_unstable();
    names
}

/// Whether `name` is one of [`declared_table_names`]. Every table open of a
/// capability asks this, so it builds no list.
pub fn is_declared_table_name(layout: OwnerLayout, name: &str) -> bool {
    static LEDGER: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    owner_table_names(layout).contains(&name)
        || LEDGER
            .get_or_init(medulla_storage_recovery::tables::ledger_table_names)
            .contains(&name)
}

/// Exactly the owner tables one layout declares -- the ledger and the three
/// physical-identity tables are never in this set.
///
/// Public because the mutation kernel needs it to bound an owner-row write to
/// its own layout (`AdmittedOwnerWrite::open_table`).
pub fn owner_table_names(layout: OwnerLayout) -> &'static [&'static str] {
    match layout {
        OwnerLayout::LedgerOnly => &[],
        OwnerLayout::Rbac => &["rbac", "rbac_profile_use_grant", "rbac_data_product"],
        OwnerLayout::Jobs => &[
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
            "analytics_job_task_dead_letters",
        ],
        OwnerLayout::Statechart => &["statechart_defs", "statechart_instances"],
        OwnerLayout::TimeSeries => &["series_chunks", "series_meta", "series_projection_state"],
        OwnerLayout::Kv => &["kv"],
        OwnerLayout::PathIndex => &["path_index"],
        OwnerLayout::Sql => &[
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
            "__sql_matviews__",
        ],
        OwnerLayout::Blob => &[
            "cas_chunks",
            "cas_blobs",
            "cas_refcount",
            "cas_uploads",
            "cas_holders",
            "cas_retention",
            "cas_counters",
        ],
        OwnerLayout::SemanticIndex => &[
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
            "modality_check_records",
            "stage_receipts",
            "promotion_verdicts",
            "embedding_version_tags",
        ],
        OwnerLayout::RequestReplay => &["verified_request_replay"],
        OwnerLayout::VizProvenance => &["viz_provenance"],
        OwnerLayout::ColdTier => &["cold_graphs"],
        OwnerLayout::TenantCatalog => &["tenant_catalog"],
        OwnerLayout::NodeInfo => &["node_info", "node_info_meta"],
        OwnerLayout::ClusterHierarchy => &["cluster_hierarchy"],
        OwnerLayout::GraphShard => medulla_storage_schema::graph_shard::GRAPH_SHARD_TABLES,
        OwnerLayout::AgentLibrary => &[
            "agent_library",
            "agent_library_heads",
            "agent_graph",
            "agent_graph_heads",
            "agent_component",
            "agent_component_heads",
            "agent_component_kinds",
            "agent_template",
            "agent_template_heads",
            "connector_pack_heads",
            "connector_pack_releases",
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
            "decision_retry_allowance",
        ],
        OwnerLayout::BranchRegistry => &["branch_registry"],
        OwnerLayout::RetrievalState => &["doc_state"],
        OwnerLayout::SchedulerConfig => &["scheduler_config"],
        OwnerLayout::GraphSourceBindings => &["graph_source_bindings"],
        OwnerLayout::ObserveStartup => &["observe_startup_report"],
    }
}

pub(crate) fn is_mutation_authority_marker(name: &str) -> bool {
    is_known_mutation_table(name) || is_retired_prototype_table(name)
}

pub fn is_known_mutation_table(name: &str) -> bool {
    medulla_storage_recovery::tables::ledger_table_names().contains(&name)
        || owner_layouts()
            .iter()
            .any(|layout| owner_table_names(*layout).contains(&name))
}

/// The owner table registry is compiled in, so its equality with the canonical
/// manifest contract cannot change while the process runs. Every scoped read and
/// write validates it; compute it once rather than on every point read (the
/// durable cold read of MEDULLA-DURABLE-KERNEL-R086.9 paid it per call).
fn validate_owner_registry_equality() -> Result<(), String> {
    static RESULT: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();
    RESULT
        .get_or_init(validate_owner_registry_equality_uncached)
        .clone()
}

fn validate_owner_registry_equality_uncached() -> Result<(), String> {
    validate_ledger_registry_types()?;
    for layout in owner_layouts() {
        let mut declared = Vec::new();
        macro_rules! record {
            ($table:expr) => {{
                validate_registry_type(layout, $table)?;
                declared.push($table.name().to_string());
            }};
        }
        visit_owner_tables!(layout, record);
        let declared = declared
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>();
        let canonical = owner_table_names(layout)
            .iter()
            .copied()
            .map(str::to_string)
            .collect::<std::collections::BTreeSet<_>>();
        if declared != canonical {
            return Err("owner table definitions differ from the canonical registry".to_string());
        }
    }
    Ok(())
}

/// The ledger tables get the same K/V-vs-contract cross-check the owner tables
/// already had. Without it, a wrong `key_type_id`/`value_type_id` string in
/// `contract.rs` silently shifts the layout digest instead of failing.
pub fn validate_ledger_registry_types() -> Result<(), String> {
    macro_rules! check {
        ($table:expr) => {{
            validate_ledger_type($table)?;
        }};
    }
    medulla_storage_recovery::visit_ledger_tables!(check);
    Ok(())
}

fn validate_ledger_type<K, V>(table: TableDefinition<'static, K, V>) -> Result<(), String>
where
    K: Key + 'static,
    V: Value + 'static,
{
    let contract = crate::owner::contract::ledger_table_contract(table.name());
    if contract.key_type_id != K::type_name().name()
        || contract.value_type_id != V::type_name().name()
    {
        return Err(format!(
            "ledger table {} Redb type differs from its manifest contract",
            table.name()
        ));
    }
    Ok(())
}

fn validate_registry_type<K, V>(
    layout: OwnerLayout,
    table: TableDefinition<'static, K, V>,
) -> Result<(), String>
where
    K: Key + 'static,
    V: Value + 'static,
{
    let contract = expected_owner_table_contract(table.name(), layout);
    if contract.key_type_id != K::type_name().name()
        || contract.value_type_id != V::type_name().name()
    {
        return Err("owner table Redb type differs from its manifest contract".to_string());
    }
    Ok(())
}

/// Every layout, in registry order (the lineage module's one list).
pub fn owner_layouts() -> [OwnerLayout; 23] {
    crate::owner::lineage::ALL_LAYOUTS
}

fn open_table<K, V>(
    wtx: &WriteTransaction,
    table: TableDefinition<'static, K, V>,
) -> Result<(), String>
where
    K: Key + 'static,
    V: Value + 'static,
{
    wtx.open_table(table)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn validate_table<K, V>(
    rtx: &ReadTransaction,
    table: TableDefinition<'static, K, V>,
) -> Result<(), String>
where
    K: Key + 'static,
    V: Value + 'static,
{
    rtx.open_table(table)
        .map(|_| ())
        .map_err(|error| error.to_string())
}
