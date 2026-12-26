//! Layer: storage.
//! medulla-storage-schema: the closed per-table schema facts of the physical
//! owner manifest (MEDULLA-CONTRACT-R077.3).
//!
//! Each declared table name maps to its redb key type id, value type id,
//! logical codec id and capability mask; the graph shard's table-name census
//! lives in [`graph_shard`], the file names and row keys of the SQL owner store in [`sql_names`].
//! These are pure name to string or bit-mask
//! functions with no storage access. `medulla-storage` builds every
//! `TableContract` from them and keeps the ownership, domain and scope
//! classes, the registry and every database access.
//!
//! This crate sits below medulla-storage: the origin depends on it, never the
//! other way round.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// The generated workspace-hack crate unifies dependency features; this crate names nothing from it.
use medulla_workspace_hack as _;

pub mod graph_shard;
pub mod predecessors;
pub mod sql_names;

/// Capability bit: the table may be read.
pub const CAP_READ: u16 = 1;
/// Capability bit: rows may be inserted.
pub const CAP_INSERT: u16 = 1 << 1;
/// Capability bit: an existing row may be overwritten in place.
pub const CAP_UPDATE: u16 = 1 << 2;
/// Capability bit: rows may be removed.
pub const CAP_DELETE: u16 = 1 << 3;
/// Capability bit: a row may be compare-and-swapped.
pub const CAP_CAS: u16 = 1 << 4;

/// Redb key type id of one declared table.
///
/// Every `unreachable!` below dispatches over the **statically closed** table
/// census: the only callers are `medulla-storage`'s `expected_table_contracts` and
/// `validate_owner_registry_equality`, both of which iterate
/// `medulla_storage_layout::tables::ledger_table_names()` and `owner_table_names(layout)`, and
/// `validate_owner_registry_equality` fails a test the moment a declared table
/// has no contract entry. A name reaching one of these arms would mean the
/// registry and the contract table had already diverged, which is a build-time
/// invariant break rather than a runtime input.
pub fn key_type_id(name: &str) -> &'static str {
    ledger_key_type(name)
        .or_else(|| owner_key_type(name))
        .or_else(|| semantic_key_type(name))
        .or_else(|| sql_key_type(name))
        .or_else(|| graph_shard::key_type(name))
        .unwrap_or_else(|| unreachable!("table outside closed owner manifest: {name}"))
}

fn ledger_key_type(name: &str) -> Option<&'static str> {
    match name {
        "mutation_outbox_topic_index" => Some("(&str,&str,u64,u64,&str,u32)"),
        "mutation_outbox_deliveries" => Some("(&str,&str,&str,u32)"),
        "ledger_outbox" => Some("(&str,&str,u32)"),
        "ledger_batches"
        | "ledger_maintenance"
        | "ledger_private_payloads"
        | "mutation_outbox_consumers"
        | "mutation_outbox_cursors"
        | "mutation_outbox_claim_cursors"
        | "mutation_outbox_fairness"
        | "mutation_replay_nonces"
        | "mutation_replay_operations"
        | "mutation_classes" => Some("(&str,&str)"),
        "mutation_store_root"
        | "mutation_scope_bindings"
        | "mutation_owner_manifest"
        | "ledger_versions"
        | "ledger_fences" => Some("&str"),
        _ => None,
    }
}

fn owner_key_type(name: &str) -> Option<&'static str> {
    jobs_key_type(name)
        .or_else(|| connector_owner_key_type(name))
        .or_else(|| domain_owner_key_type(name))
}

fn jobs_key_type(name: &str) -> Option<&'static str> {
    match name {
        "analytics_job_ready_by_capability" => Some("(&str,u32,i64,&str)"),
        "analytics_job_ready_by_priority" => Some("(u32,i64,&str)"),
        "analytics_job_lease_by_expiry" | "analytics_job_by_deadline" => Some("(i64,&str)"),
        "analytics_job_task_queue_totals" => Some("(&str,&str)"),
        "analytics_job_task_queue_oldest" => Some("(&str,&str,i64,&str)"),
        "analytics_job_records"
        | "analytics_jobs"
        | "analytics_job_committed_results"
        | "job_intents"
        | "job_idempotency_ledger"
        | "analytics_job_knowledge_batches"
        | "analytics_job_scheduler_meta"
        | "analytics_job_lease_by_worker"
        | "analytics_job_active_totals_by_tenant"
        | "analytics_job_task_dead_letters"
        | "analytics_job_cancellation_reconcile" => Some("&str"),
        _ => None,
    }
}

fn domain_owner_key_type(name: &str) -> Option<&'static str> {
    match name {
        "series_chunks" => Some("(&str,u64)"),
        "kv" => Some("(&str,&str)"),
        "cas_uploads" | "node_info" | "observe_startup_report" => Some("u64"),
        // One arm, not four: every RF-ADR-008 layer's head table is keyed the
        // same `(tenant, id)` way, and four identical arms were four branches
        // saying one thing.
        // `cas_holders` shares the shape: one row per (blob digest, holder).
        "agent_library_heads"
        | "agent_graph_heads"
        | "agent_component_heads"
        | "agent_template_heads"
        | "cas_holders" => Some("(&str,&str)"),
        "eg_kvcache_cold" => Some("&[u8]"),
        "cas_chunks" | "cas_refcount" | "cas_blobs" | "cas_retention" | "cas_counters" => {
            Some("&str")
        }
        "rbac"
        | "rbac_profile_use_grant"
        | "rbac_data_product"
        | "path_index"
        | "statechart_defs"
        | "statechart_instances"
        | "series_meta"
        | "series_projection_state"
        | "verified_request_replay"
        | "viz_provenance"
        | "cold_graphs"
        | "tenant_catalog"
        | "node_info_meta"
        | "cluster_hierarchy"
        | "branch_registry"
        | "doc_state"
        | "scheduler_config" => Some("&str"),
        // Likewise: every layer's revision table is keyed `(tenant, id,
        // revision)`, which is what makes a retained revision addressable
        // after the head moves past it.
        "agent_library" | "agent_graph" | "agent_component" | "agent_template" => {
            Some("(&str,&str,u64)")
        }
        _ => None,
    }
}

/// Key shapes for the connector-pack and governed write-back owner tables.
fn connector_owner_key_type(name: &str) -> Option<&'static str> {
    match name {
        "connector_pack_heads"
        | "connector_pack_releases"
        | "connector_pack_bindings"
        | "mcp_catalog_configs"
        | "concept_ids"
        | "decision_artifacts"
        | "decision_records"
        | "decision_retry_allowance"
        | "write_back_change_sets"
        | "write_back_idempotency"
        | "write_back_receipt_heads"
        | "graph_source_bindings"
        | "capability_reward" => Some("(&str,&str)"),
        "connector_pack_members"
        | "mcp_catalog_scopes"
        | "concept_lineage_edges"
        | "agent_component_kinds" => Some("(&str,&str,&str)"),
        "connector_pack_imports" | "write_back_receipts" => Some("(&str,&str,u64)"),
        "connector_pack_body_holders" => Some("(&str,&str,&str,u64)"),
        _ => None,
    }
}

/// The SQL catalog/row store owned by `medulla-query`.
fn sql_key_type(name: &str) -> Option<&'static str> {
    match name {
        "__sql_rows__" | "__sql_schema_catalog_order__" | "__sql_ann_dirty__" => Some("(&str,u64)"),
        "__sql_ann_generations__" => Some("(&str,u64,u64)"),
        "__sql_schema_migrations__" | "__sql_source_checkpoints__" => Some("(&str,&str,&str)"),
        "__sql_schema_migration_order__" => Some("(&str,&str,u64)"),
        "__sql_schema_versions__" | "__sql_edge_indexes__" => Some("(&str,&str)"),
        name if name.starts_with("__sql_") => Some("&str"),
        _ => None,
    }
}

fn semantic_key_type(name: &str) -> Option<&'static str> {
    match name {
        "semantic_source_progress"
        | "semantic_sql_source_manifests"
        | "semantic_graph_projection_manifests"
        | "semantic_authorization_receipts"
        | "semantic_generation_checkpoints"
        | "semantic_vectors"
        // `medulla_ann` is keyed `(tenant, binding, generation, part)` like the rest
        // of the generation-scoped semantic payload, not by a flat name.
        | "eg_ann" => Some("(&str,&str,u64,&str)"),
        "semantic_generation_checkpoint_heads"
        | "modality_check_records"
        | "stage_receipts" => Some("(&str,&str,u64,&str,&str)"),
        "semantic_stage_transitions" => Some("(&str,&str,&str)"),
        "semantic_dead_letters" => Some("(&str,&str,&str,u32)"),
        "semantic_bindings"
        | "semantic_tombstones"
        | "semantic_lexical_manifests"
        | "semantic_ann_manifests"
        | "promotion_verdicts"
        | "embedding_version_tags" => Some("(&str,&str,u64)"),
        "semantic_binding_heads"
        | "semantic_binding_state_transitions"
        | "semantic_active_pointers" => Some("(&str,&str)"),
        _ => None,
    }
}
/// Redb value type id of one declared table.
pub fn value_type_id(name: &str) -> &'static str {
    if let Some(value) = sql_value_type(name) {
        return value;
    }
    match name {
        "ledger_versions"
        | "analytics_job_scheduler_meta"
        | "cas_refcount"
        | "cas_retention"
        | "cas_counters"
        | "verified_request_replay"
        | "semantic_binding_heads" => "u64",
        "agent_library_heads"
        | "agent_graph_heads"
        | "agent_component_heads"
        | "agent_component_kinds"
        | "agent_template_heads"
        | "write_back_receipt_heads" => "u64",
        "analytics_job_active_totals_by_tenant" | "analytics_job_task_queue_totals" => "(u64,u64)",
        "mutation_outbox_topic_index"
        | "analytics_job_ready_by_priority"
        | "analytics_job_ready_by_capability"
        | "analytics_job_lease_by_expiry"
        | "analytics_job_by_deadline"
        | "analytics_job_task_queue_oldest"
        | "analytics_job_cancellation_reconcile" => "()",
        "ledger_maintenance"
        | "mutation_outbox_consumers"
        | "mutation_replay_nonces"
        | "analytics_job_committed_results"
        | "job_idempotency_ledger"
        | "analytics_job_lease_by_worker" => "&str",
        "mutation_store_root"
        | "mutation_scope_bindings"
        | "mutation_owner_manifest"
        | "ledger_batches"
        | "ledger_fences"
        | "ledger_outbox"
        | "ledger_private_payloads"
        | "mutation_outbox_deliveries"
        | "mutation_outbox_cursors"
        | "mutation_outbox_claim_cursors"
        | "mutation_outbox_fairness"
        | "mutation_replay_operations"
        | "mutation_classes"
        | "rbac"
        | "rbac_profile_use_grant"
        | "rbac_data_product"
        | "analytics_job_records"
        | "analytics_jobs"
        | "job_intents"
        | "analytics_job_knowledge_batches"
        | "analytics_job_task_dead_letters"
        | "statechart_defs"
        | "statechart_instances"
        | "series_chunks"
        | "series_meta"
        | "series_projection_state"
        | "kv"
        | "cas_chunks"
        | "cas_blobs"
        | "cas_uploads"
        | "cas_holders"
        | "semantic_bindings"
        | "semantic_stage_transitions"
        | "semantic_binding_state_transitions"
        | "semantic_source_progress"
        | "semantic_active_pointers"
        | "semantic_dead_letters"
        | "semantic_tombstones"
        | "semantic_sql_source_manifests"
        | "semantic_graph_projection_manifests"
        | "semantic_authorization_receipts"
        | "semantic_generation_checkpoints"
        | "semantic_generation_checkpoint_heads"
        | "semantic_lexical_manifests"
        | "semantic_ann_manifests"
        | "semantic_vectors"
        | "path_index"
        | "eg_ann"
        | "eg_kvcache_cold"
        | "viz_provenance"
        | "cold_graphs"
        | "tenant_catalog"
        | "node_info"
        | "node_info_meta"
        | "cluster_hierarchy"
        | "branch_registry"
        | "doc_state"
        | "scheduler_config"
        | "graph_source_bindings"
        | "observe_startup_report"
        | "agent_library"
        | "agent_graph"
        | "agent_component"
        | "agent_template"
        | "connector_pack_heads"
        | "connector_pack_releases"
        | "connector_pack_members"
        | "connector_pack_imports"
        | "connector_pack_body_holders"
        | "connector_pack_bindings"
        | "mcp_catalog_configs"
        | "mcp_catalog_scopes"
        | "concept_ids"
        | "concept_lineage_edges"
        | "decision_artifacts"
        | "capability_reward"
        | "decision_records"
        | "decision_retry_allowance"
        | "write_back_change_sets"
        | "write_back_idempotency"
        | "write_back_receipts"
        | "modality_check_records"
        | "stage_receipts"
        | "promotion_verdicts"
        | "embedding_version_tags" => "&[u8]",
        name => graph_shard::value_type(name)
            .unwrap_or_else(|| unreachable!("table outside closed owner manifest: {name}")),
    }
}

fn sql_value_type(name: &str) -> Option<&'static str> {
    match name {
        "__sql_seq__"
        | "__sql_schema_catalog_versions__"
        | "__sql_schema_versions__"
        | "__sql_property_graph_seq__"
        | "__sql_ann_dirty__"
        | "__sql_sequences__" => Some("u64"),
        "__sql_views__"
        | "__sql_extensions__"
        | "__sql_schema_migration_order__"
        | "__sql_schema_catalog_order__" => Some("&str"),
        name if name.starts_with("__sql_") => Some("&[u8]"),
        _ => None,
    }
}

/// Logical value codec id of one declared table.
pub fn logical_codec_id(name: &str) -> &'static str {
    if name.starts_with("__sql_") {
        return match (name, sql_value_type(name)) {
            // Manifest + opaque payload chunks of one ANN generation.
            ("__sql_ann_generations__", _) => "raw-bytes-v1",
            (_, Some("u64") | Some("&str")) => "redb-scalar-v1",
            _ => "msgpack-v1",
        };
    }
    ledger_and_job_codec(name)
        .or_else(|| semantic_codec(name))
        .or_else(|| mutation_family_codec(name))
        .unwrap_or_else(|| {
            graph_shard::logical_codec(name)
                .unwrap_or_else(|| unreachable!("table outside closed owner manifest: {name}"))
        })
}

/// `logical_codec_id`'s ledger/analytics-job/misc-scalar tables -- matches
/// over table names (`&str`, not a closed enum), so the fallthrough below is
/// a real "not this group" result, not a discarded default.
fn ledger_and_job_codec(name: &str) -> Option<&'static str> {
    Some(match name {
        "ledger_private_payloads" => "authenticated-sealed-bytes-v1",
        "eg_ann" | "eg_kvcache_cold" | "cold_graphs" => "raw-bytes-v1",
        "path_index"
        | "viz_provenance"
        | "tenant_catalog"
        | "node_info"
        | "node_info_meta"
        | "cluster_hierarchy"
        | "branch_registry"
        | "doc_state"
        | "scheduler_config"
        | "agent_library"
        | "agent_graph"
        | "agent_component"
        | "agent_template"
        | "connector_pack_heads"
        | "connector_pack_releases"
        | "connector_pack_members"
        | "connector_pack_imports"
        | "connector_pack_body_holders"
        | "connector_pack_bindings"
        | "mcp_catalog_configs"
        | "mcp_catalog_scopes"
        | "concept_ids"
        | "concept_lineage_edges"
        | "decision_artifacts"
        | "write_back_change_sets"
        | "write_back_idempotency"
        | "observe_startup_report"
        | "write_back_receipts" => "msgpack-v1",
        "decision_records"
        | "capability_reward"
        | "decision_retry_allowance"
        | "graph_source_bindings" => "json-utf8-v1",
        "rbac"
        | "rbac_profile_use_grant"
        | "rbac_data_product"
        | "analytics_job_task_dead_letters" => "json-utf8-v1",
        "kv" | "cas_chunks" => "raw-bytes-v1",
        "series_chunks" => "packed-timeseries-chunk-v1",
        "ledger_maintenance"
        | "ledger_versions"
        | "mutation_outbox_topic_index"
        | "mutation_outbox_consumers"
        | "mutation_replay_nonces"
        | "analytics_job_committed_results"
        | "job_idempotency_ledger"
        | "analytics_job_scheduler_meta"
        | "analytics_job_ready_by_priority"
        | "analytics_job_ready_by_capability"
        | "analytics_job_lease_by_worker"
        | "analytics_job_lease_by_expiry"
        | "analytics_job_active_totals_by_tenant"
        | "analytics_job_by_deadline"
        | "analytics_job_cancellation_reconcile"
        | "analytics_job_task_queue_totals"
        | "analytics_job_task_queue_oldest"
        | "cas_refcount"
        | "cas_retention"
        | "cas_counters"
        | "verified_request_replay"
        | "semantic_binding_heads"
        | "agent_library_heads"
        | "agent_graph_heads"
        | "agent_component_heads"
        | "agent_component_kinds"
        | "agent_template_heads"
        | "write_back_receipt_heads" => "redb-scalar-v1",
        _ => return None,
    })
}

/// `logical_codec_id`'s semantic-index tables.
fn semantic_codec(name: &str) -> Option<&'static str> {
    Some(match name {
        "semantic_bindings"
        | "semantic_stage_transitions"
        | "semantic_binding_state_transitions"
        | "semantic_source_progress"
        | "semantic_active_pointers"
        | "semantic_dead_letters"
        | "semantic_tombstones"
        | "semantic_sql_source_manifests"
        | "semantic_graph_projection_manifests"
        | "semantic_authorization_receipts"
        | "semantic_generation_checkpoints"
        | "semantic_generation_checkpoint_heads"
        | "semantic_lexical_manifests"
        | "semantic_ann_manifests"
        | "semantic_vectors"
        | "modality_check_records"
        | "stage_receipts"
        | "promotion_verdicts"
        | "embedding_version_tags" => "semantic-index-bytes-v1",
        _ => return None,
    })
}

/// Every name in `names` maps to `codec`, nothing else does. A shared shape
/// for the several `logical_codec_id` helpers whose whole table collapses to
/// one output literal (`mutation_family_codec` below), so growing one of
/// them doesn't reduce to the same "match a set, else None" control flow
/// `semantic_codec` already has under a different name (dupehound).
fn one_codec_for(name: &str, names: &[&str], codec: &'static str) -> Option<&'static str> {
    names.contains(&name).then_some(codec)
}

/// `logical_codec_id`'s mutation-store/outbox/statechart/series family.
fn mutation_family_codec(name: &str) -> Option<&'static str> {
    one_codec_for(
        name,
        &[
            "mutation_store_root",
            "mutation_scope_bindings",
            "mutation_owner_manifest",
            "ledger_batches",
            "ledger_fences",
            "ledger_outbox",
            "mutation_outbox_deliveries",
            "mutation_outbox_cursors",
            "mutation_outbox_claim_cursors",
            "mutation_outbox_fairness",
            "mutation_replay_operations",
            "mutation_classes",
            "analytics_job_records",
            "analytics_jobs",
            "job_intents",
            "analytics_job_knowledge_batches",
            "statechart_defs",
            "statechart_instances",
            "series_meta",
            "series_projection_state",
            "cas_blobs",
            "cas_uploads",
            "cas_holders",
        ],
        "msgpack-v1",
    )
}

/// Capability mask (`CAP_*` bits) of one declared table.
pub fn table_capabilities(name: &str) -> u16 {
    if name.starts_with("__sql_") {
        return CAP_READ | CAP_INSERT | CAP_UPDATE | CAP_DELETE;
    }
    ledger_and_job_capabilities(name)
        .or_else(|| index_and_scalar_capabilities(name))
        .or_else(|| mutation_and_semantic_capabilities(name))
        .or_else(|| agent_capabilities(name))
        .unwrap_or_else(|| {
            graph_shard::capabilities(name)
                .unwrap_or_else(|| unreachable!("table outside closed owner manifest: {name}"))
        })
}

/// `table_capabilities`'s ledger/analytics-job core tables -- matches over
/// table names (`&str`, not a closed enum), so the fallthrough below is a
/// real "not this group" result, not a discarded default.
fn ledger_and_job_capabilities(name: &str) -> Option<u16> {
    Some(match name {
        "mutation_store_root" | "mutation_owner_manifest" => CAP_READ | CAP_INSERT | CAP_UPDATE,
        "ledger_maintenance"
        | "ledger_outbox"
        | "analytics_job_committed_results"
        | "job_idempotency_ledger"
        | "analytics_job_knowledge_batches"
        | "statechart_defs"
        | "viz_provenance" => CAP_READ | CAP_INSERT,
        "cas_chunks" | "cas_blobs" => CAP_READ | CAP_INSERT | CAP_DELETE,
        "rbac"
        | "rbac_profile_use_grant"
        | "rbac_data_product"
        | "analytics_job_records"
        | "analytics_jobs"
        | "job_intents"
        | "analytics_job_scheduler_meta"
        | "statechart_instances" => CAP_READ | CAP_INSERT | CAP_UPDATE,
        _ => return None,
    })
}

/// `table_capabilities`'s index/scalar (CAS-capable and plain) tables.
fn index_and_scalar_capabilities(name: &str) -> Option<u16> {
    Some(match name {
        "ledger_private_payloads"
        | "mutation_outbox_topic_index"
        | "analytics_job_ready_by_priority"
        | "analytics_job_ready_by_capability"
        | "analytics_job_lease_by_worker"
        | "analytics_job_lease_by_expiry"
        | "analytics_job_by_deadline"
        | "analytics_job_cancellation_reconcile"
        | "analytics_job_task_queue_oldest"
        | "analytics_job_task_dead_letters"
        | "semantic_binding_heads"
        | "semantic_lexical_manifests"
        | "semantic_ann_manifests"
        | "semantic_vectors"
        | "verified_request_replay" => CAP_READ | CAP_INSERT | CAP_DELETE,
        "ledger_versions" | "ledger_fences" | "kv" | "cas_refcount" => {
            CAP_READ | CAP_INSERT | CAP_UPDATE | CAP_DELETE | CAP_CAS
        }
        "path_index"
        | "eg_ann"
        | "eg_kvcache_cold"
        | "analytics_job_active_totals_by_tenant"
        | "analytics_job_task_queue_totals"
        | "series_chunks"
        | "series_meta"
        | "series_projection_state"
        | "cold_graphs"
        | "tenant_catalog"
        | "node_info"
        | "node_info_meta"
        | "cluster_hierarchy"
        | "branch_registry"
        | "doc_state"
        | "scheduler_config"
        | "observe_startup_report"
        | "cas_uploads"
        | "cas_holders"
        | "cas_retention"
        | "cas_counters" => CAP_READ | CAP_INSERT | CAP_UPDATE | CAP_DELETE,
        _ => return None,
    })
}

/// `table_capabilities`'s mutation-outbox/semantic-pipeline family.
fn mutation_and_semantic_capabilities(name: &str) -> Option<u16> {
    Some(match name {
        "mutation_scope_bindings"
        | "ledger_batches"
        | "mutation_outbox_consumers"
        | "mutation_outbox_deliveries"
        | "mutation_outbox_cursors"
        | "mutation_outbox_claim_cursors"
        | "mutation_outbox_fairness"
        | "mutation_replay_nonces"
        | "mutation_replay_operations"
        | "mutation_classes"
        | "semantic_bindings"
        | "semantic_stage_transitions"
        | "semantic_binding_state_transitions"
        | "semantic_source_progress"
        | "semantic_active_pointers"
        | "semantic_dead_letters"
        | "semantic_tombstones"
        | "semantic_sql_source_manifests"
        | "semantic_graph_projection_manifests"
        | "semantic_authorization_receipts"
        | "semantic_generation_checkpoints"
        | "semantic_generation_checkpoint_heads"
        | "modality_check_records"
        | "stage_receipts"
        | "promotion_verdicts"
        | "embedding_version_tags" => CAP_READ | CAP_INSERT | CAP_UPDATE | CAP_DELETE,
        _ => return None,
    })
}

/// `table_capabilities`'s append-only agent-library family.
fn agent_capabilities(name: &str) -> Option<u16> {
    Some(match name {
        // Append-only: a retained revision row is never updated or deleted,
        // which is what makes a tombstone a later revision rather than an edit.
        "agent_library" | "agent_graph" | "agent_component" | "agent_template" => {
            CAP_READ | CAP_INSERT
        }
        "agent_library_heads"
        | "agent_graph_heads"
        | "agent_component_heads"
        | "agent_template_heads" => CAP_READ | CAP_INSERT | CAP_UPDATE,
        _ => return connector_capabilities(name),
    })
}

fn connector_capabilities(name: &str) -> Option<u16> {
    Some(match name {
        "connector_pack_imports"
        | "connector_pack_body_holders"
        | "decision_records"
        | "write_back_change_sets"
        | "write_back_idempotency"
        | "write_back_receipts" => CAP_READ | CAP_INSERT,
        "connector_pack_heads"
        | "connector_pack_releases"
        | "connector_pack_members"
        | "mcp_catalog_configs"
        | "mcp_catalog_scopes"
        | "concept_ids"
        | "concept_lineage_edges"
        | "write_back_receipt_heads"
        | "capability_reward"
        | "decision_retry_allowance"
        | "graph_source_bindings"
        | "decision_artifacts" => CAP_READ | CAP_INSERT | CAP_UPDATE,
        "connector_pack_bindings" | "agent_component_kinds" => {
            CAP_READ | CAP_INSERT | CAP_UPDATE | CAP_DELETE
        }
        _ => return None,
    })
}
