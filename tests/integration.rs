//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).
#![recursion_limit = "256"]

// Names the writes a test makes on its own thread.
use medulla_test_own_writes as _;

// Helpers shared by several modules below: each file is declared once, here.
#[cfg(feature = "bolt-wire")]
#[path = "common/bolt_client.rs"]
mod bolt_client;
mod common;
#[cfg(all(
    unix,
    feature = "blob-s3",
    feature = "pgwire",
    feature = "bolt-wire",
    feature = "redis-wire",
    feature = "s3-api",
    feature = "kv"
))]
#[path = "common/loopback_bucket.rs"]
mod loopback_bucket;
#[cfg(all(
    feature = "program-optimization",
    feature = "jobs",
    feature = "redb",
    feature = "security"
))]
#[path = "common/program_job_support.rs"]
mod program_job_support;
#[cfg(all(
    feature = "server",
    feature = "security",
    feature = "redb",
    feature = "kv",
    feature = "tsdb"
))]
#[path = "common/sole_envelope.rs"]
mod sole_envelope;
#[path = "common/span_capture.rs"]
mod span_capture;
#[path = "common/test_support.rs"]
mod test_support;

#[path = "adopt_graph_delete_recreate_cache_and_rbac_restart.rs"]
mod adopt_graph_delete_recreate_cache_and_rbac_restart;
#[path = "adopt_lake_asof_lsn_gap.rs"]
mod adopt_lake_asof_lsn_gap;
#[path = "adopt_obs_restart_tenant_isolation.rs"]
mod adopt_obs_restart_tenant_isolation;
#[path = "adopt_workitem_authenticated_replay.rs"]
mod adopt_workitem_authenticated_replay;
#[path = "adopt_workitem_metadata_cas_lifecycle.rs"]
mod adopt_workitem_metadata_cas_lifecycle;
#[path = "advanced_crossmodal_roundtrip.rs"]
mod advanced_crossmodal_roundtrip;
#[path = "agent_bus_served.rs"]
mod agent_bus_served;
#[path = "architecture_exchange_served.rs"]
mod architecture_exchange_served;
#[path = "architecture_view_served.rs"]
mod architecture_view_served;
#[cfg(all(feature = "federation", feature = "server", feature = "security"))]
#[path = "attached_clickhouse_served.rs"]
mod attached_clickhouse_served;
#[path = "attached_conformance.rs"]
mod attached_conformance;
#[cfg(all(feature = "federation-sql", feature = "security"))]
#[path = "attached_isolation_served.rs"]
mod attached_isolation_served;
#[cfg(feature = "federation-sql")]
#[path = "attached_mysql_served.rs"]
mod attached_mysql_served;
#[cfg(all(feature = "federation", feature = "durable"))]
#[path = "attached_sqlite_served.rs"]
mod attached_sqlite_served;
#[cfg(all(
    feature = "federation",
    feature = "source-duckdb",
    feature = "server",
    feature = "security",
))]
#[path = "attached_warehouse_served.rs"]
mod attached_warehouse_served;
#[path = "audit_line_formatting.rs"]
mod audit_line_formatting;
#[path = "bench_claim_cli.rs"]
mod bench_claim_cli;
#[path = "bitemporal_served.rs"]
mod bitemporal_served;
#[path = "bolt_roundtrip.rs"]
mod bolt_roundtrip;
#[path = "bundle_import_recovery_served.rs"]
mod bundle_import_recovery_served;
#[path = "capability_claim_served.rs"]
mod capability_claim_served;
#[path = "control_workitem_tenant_isolation_served.rs"]
mod control_workitem_tenant_isolation_served;
#[cfg(all(feature = "numeric", feature = "query", feature = "promql"))]
#[path = "derive_golden.rs"]
mod derive_golden;
#[cfg(all(feature = "decide", feature = "query"))]
#[path = "discover_quality_verdict.rs"]
mod discover_quality_verdict;
#[path = "e2e_ca_cdc_kafka.rs"]
mod e2e_ca_cdc_kafka;
#[path = "e2e_ca_lineage_kafka.rs"]
mod e2e_ca_lineage_kafka;
#[path = "edge_pagination.rs"]
mod edge_pagination;
#[path = "external_compute_e2e.rs"]
mod external_compute_e2e;
#[path = "finance_alert_outbox_served.rs"]
mod finance_alert_outbox_served;
#[path = "finance_golden_served.rs"]
mod finance_golden_served;
#[path = "finance_numeric_alias_removed.rs"]
mod finance_numeric_alias_removed;
#[path = "finance_numeric_evaluate_served.rs"]
mod finance_numeric_evaluate_served;
#[path = "finance_numeric_evaluate_uql.rs"]
mod finance_numeric_evaluate_uql;
#[path = "finance_order_proposal_served.rs"]
mod finance_order_proposal_served;
#[path = "finance_receipt_served.rs"]
mod finance_receipt_served;
#[path = "finance_records_cluster.rs"]
mod finance_records_cluster;
#[path = "finance_records_served.rs"]
mod finance_records_served;
#[path = "finance_regime_forecast_served.rs"]
mod finance_regime_forecast_served;
#[path = "finance_served_evidence.rs"]
mod finance_served_evidence;
#[path = "finance_served_numeric_kernels.rs"]
mod finance_served_numeric_kernels;
#[path = "finance_served_research_kernels.rs"]
mod finance_served_research_kernels;
#[path = "finance_served_research_records.rs"]
mod finance_served_research_records;
#[path = "finance_served_sizing.rs"]
mod finance_served_sizing;
#[path = "finance_state_space_served.rs"]
mod finance_state_space_served;
#[path = "finance_wallet_trust_served.rs"]
mod finance_wallet_trust_served;
#[path = "forward_chain_served.rs"]
mod forward_chain_served;
#[path = "graph_change_feed_served.rs"]
mod graph_change_feed_served;
#[path = "graph_scoped_operation_dispatch.rs"]
mod graph_scoped_operation_dispatch;
#[path = "graph_tile_stream.rs"]
mod graph_tile_stream;
#[path = "graphlearn_nary_served.rs"]
mod graphlearn_nary_served;
#[path = "graphql_crossmodal_durable.rs"]
mod graphql_crossmodal_durable;
#[path = "group_commit_served.rs"]
mod group_commit_served;
#[path = "incremental_server_indexes.rs"]
mod incremental_server_indexes;
#[path = "incremental_spatial_index.rs"]
mod incremental_spatial_index;
#[path = "kvcache_http_served.rs"]
mod kvcache_http_served;
#[path = "lake_catalog_schema_evolution.rs"]
mod lake_catalog_schema_evolution;
#[path = "lake_manifest_interoperability.rs"]
mod lake_manifest_interoperability;
#[path = "lake_projection_read_only.rs"]
mod lake_projection_read_only;
#[path = "leiden_community_detection_served.rs"]
mod leiden_community_detection_served;
#[path = "memory_event_recovery_served.rs"]
mod memory_event_recovery_served;
#[path = "memory_sync_served.rs"]
mod memory_sync_served;
#[path = "mssql_roundtrip.rs"]
mod mssql_roundtrip;
#[path = "multi_graph_batch_write.rs"]
mod multi_graph_batch_write;
#[path = "mutation_batch_commit_lifecycle.rs"]
mod mutation_batch_commit_lifecycle;
#[path = "mutation_batch_sole_envelope.rs"]
mod mutation_batch_sole_envelope;
#[path = "mysql_roundtrip.rs"]
mod mysql_roundtrip;
#[cfg(all(
    feature = "pgwire",
    feature = "rdf",
    feature = "obda",
    feature = "federation-sql",
))]
#[path = "native_hosting_gramps.rs"]
mod native_hosting_gramps;
#[path = "nl_query_bounded_steps.rs"]
mod nl_query_bounded_steps;
#[path = "nl_query_certified_definitions.rs"]
mod nl_query_certified_definitions;
#[path = "nl_query_grounding.rs"]
mod nl_query_grounding;
#[path = "nl_query_sparql_served.rs"]
mod nl_query_sparql_served;
#[path = "nl_query_sql_served.rs"]
mod nl_query_sql_served;
#[path = "node_binding_envelope.rs"]
mod node_binding_envelope;
#[path = "node_transaction_time_cluster.rs"]
mod node_transaction_time_cluster;
#[path = "observation_state_served.rs"]
mod observation_state_served;
#[path = "occ_wire_serializable_begin_version.rs"]
mod occ_wire_serializable_begin_version;
#[path = "offline_restore_pitr_cli.rs"]
mod offline_restore_pitr_cli;
#[path = "operator_command_identity_mode_cli.rs"]
mod operator_command_identity_mode_cli;
#[path = "operator_command_store_upgrade_cli.rs"]
mod operator_command_store_upgrade_cli;
#[path = "participant_derive_served.rs"]
mod participant_derive_served;
#[path = "pgwire_roundtrip.rs"]
mod pgwire_roundtrip;
#[path = "plan_scope_tenant.rs"]
mod plan_scope_tenant;
#[path = "policy_source_served.rs"]
mod policy_source_served;
#[path = "process_compile_served.rs"]
mod process_compile_served;
#[path = "process_equivalence_served.rs"]
mod process_equivalence_served;
#[path = "process_exchange_served.rs"]
mod process_exchange_served;
#[path = "process_import_served.rs"]
mod process_import_served;
#[path = "process_sync_served.rs"]
mod process_sync_served;
#[path = "program_champion_pointer_served.rs"]
mod program_champion_pointer_served;
#[path = "program_held_out_evidence_served.rs"]
mod program_held_out_evidence_served;
#[path = "program_job_journey_served.rs"]
mod program_job_journey_served;
#[path = "program_optimize_job_served.rs"]
mod program_optimize_job_served;
#[path = "program_reflective_job_served.rs"]
mod program_reflective_job_served;
#[path = "program_revision_replay_served.rs"]
mod program_revision_replay_served;
#[path = "program_score_source_served.rs"]
mod program_score_source_served;
#[path = "program_scores_to_program_served.rs"]
mod program_scores_to_program_served;
#[path = "projection_read_served.rs"]
mod projection_read_served;
#[path = "protocol_method_routing.rs"]
mod protocol_method_routing;
#[path = "query_encoders_served.rs"]
mod query_encoders_served;
#[path = "reasoning_evidence_served.rs"]
mod reasoning_evidence_served;
#[path = "replicated_start_refused.rs"]
mod replicated_start_refused;
#[path = "repository_index_durable.rs"]
mod repository_index_durable;
#[path = "resp_roundtrip.rs"]
mod resp_roundtrip;
#[path = "retention_cleanup_scope_served.rs"]
mod retention_cleanup_scope_served;
#[path = "retrieval_round_served.rs"]
mod retrieval_round_served;
#[path = "s3_roundtrip.rs"]
mod s3_roundtrip;
#[path = "safe_eviction_read_through.rs"]
mod safe_eviction_read_through;
#[path = "scheduler_config_served.rs"]
mod scheduler_config_served;
#[path = "sealed_record_guard.rs"]
mod sealed_record_guard;
#[path = "semantic_arch_gate_src.rs"]
mod semantic_arch_gate_src;
#[path = "served_context_search.rs"]
mod served_context_search;
#[path = "served_indexless_retrieval.rs"]
mod served_indexless_retrieval;
#[path = "served_mining_tsdb_scan.rs"]
mod served_mining_tsdb_scan;
#[path = "served_query_completeness.rs"]
mod served_query_completeness;
#[path = "served_schema_projections.rs"]
mod served_schema_projections;
#[path = "served_semantic_search_discover_rls.rs"]
mod served_semantic_search_discover_rls;
#[path = "served_spatial_completeness.rs"]
mod served_spatial_completeness;
#[path = "served_telemetry_facts.rs"]
mod served_telemetry_facts;
#[path = "served_tensor_writeback.rs"]
mod served_tensor_writeback;
#[path = "served_viewport_bins.rs"]
mod served_viewport_bins;
#[path = "server_build_id_flag.rs"]
mod server_build_id_flag;
#[path = "shard_open_budget.rs"]
mod shard_open_budget;
#[path = "shard_write_fanout.rs"]
mod shard_write_fanout;
#[path = "sharded_startup_open_timing_d_cdx_65.rs"]
mod sharded_startup_open_timing_d_cdx_65;
#[path = "shex_served.rs"]
mod shex_served;
#[cfg(all(
    feature = "server",
    feature = "security",
    feature = "redb",
    feature = "blob",
))]
#[path = "simulation/source_changesets.rs"]
mod source_changesets;
#[path = "sql_catalog_sharing.rs"]
mod sql_catalog_sharing;
#[path = "state_machine_next_served.rs"]
mod state_machine_next_served;
#[path = "task_queue_served.rs"]
mod task_queue_served;
#[path = "test_msgpack.rs"]
mod test_msgpack;
#[path = "txn_reconcile_ack_lost_retry.rs"]
mod txn_reconcile_ack_lost_retry;
#[path = "txn_recovery_key_decoupled_d_orc_50.rs"]
mod txn_recovery_key_decoupled_d_orc_50;
#[path = "unreadable_rows_served.rs"]
mod unreadable_rows_served;
#[path = "uql_dag_served.rs"]
mod uql_dag_served;
#[path = "uql_decay_engine_clock.rs"]
mod uql_decay_engine_clock;
#[path = "uql_governed_summary.rs"]
mod uql_governed_summary;
#[path = "uql_single_plan_all_modalities.rs"]
mod uql_single_plan_all_modalities;
#[path = "usecase_agent_memory.rs"]
mod usecase_agent_memory;
#[path = "usecase_codebase_intel.rs"]
mod usecase_codebase_intel;
#[path = "usecase_hybrid_rag_analytics.rs"]
mod usecase_hybrid_rag_analytics;
#[path = "usecase_kg_lifecycle.rs"]
mod usecase_kg_lifecycle;
#[path = "usecase_observability_rca.rs"]
mod usecase_observability_rca;
#[path = "viewport_served.rs"]
mod viewport_served;
#[path = "viz_dispatch.rs"]
mod viz_dispatch;
#[path = "web_document_enrich_served.rs"]
mod web_document_enrich_served;
#[path = "wire_listeners_one_store.rs"]
mod wire_listeners_one_store;
#[path = "work_item_submitter_served.rs"]
mod work_item_submitter_served;
#[path = "worker_registry_served.rs"]
mod worker_registry_served;
#[path = "write_conflict_two_writers.rs"]
mod write_conflict_two_writers;
