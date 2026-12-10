# MEDULLA-INGEST-WORKER — Test specification

Each leaf row names its proof. A test marked `(planned)` in the row does not exist yet and lands with the row. Served proofs start a disposable local Medulla instance and drive the Python client; they create their own tenant and graph fixtures.

## Proof levels

| Level | Harness | Verifies a row alone |
|---|---|---|
| L1 Unit | `#[cfg(test)]` module or crate test | No |
| L2 Property and scale | scaling fixtures of 10, 1,000 and 100,000 items | No |
| L3 Handler | Rust handler test through the real function with a recording resolver | No |
| L4 Served | Python client through the production dispatch with a tenant and principal | Yes |
| L5 Nightly bench | `cargo bench` on the reference host; a service level, never a pull request gate | No |

## Row proofs

| Row | Proof | Level | State |
|---|---|---|---|
| `MEDULLA-INGEST-WORKER-R001.1` | `crates/medulla-source-types-machine/src/ingest_job.rs::tests::envelope_round_trips_and_refuses_invalid_shapes` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R001.2` | `crates/medulla-source-types-machine/src/ingest_job.rs::tests::lane_for_every_kind` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R001.3` | `crates/medulla-source-types-machine/src/ingest_job.rs::tests::partition_key_orders_per_tenant_and_corpus` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R001.4` | `tests/ingest/test_ingest_queue_served.py::test_duplicate_enqueue_is_one_task` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R001.7` | `crates/medulla-source-types-machine/src/ingest_job.rs::tests::retry_policy_refusals` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R001.8` | `crates/medulla-source-types-machine/src/ingest_job.rs::tests::next_delay_is_bounded_growing_and_seeded` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R001.4.1` | `crates/medulla-storage-tests/src/lineage_tests.rs::jobs_before_task_queue_is_a_frozen_predecessor`; `crates/medulla-jobs/src/store/task_queue.rs::tests::task_queue_load_counts_queued_running_and_oldest`; `crates/medulla-h-jobs-executor-quality/src/task_queue.rs::tests::ingest_task_keeps_its_digest_id_and_reserved_queue_refuses` | L2 | planned |
| `MEDULLA-INGEST-WORKER-R001.9` | `tests/ingest/test_ingest_queue_served.py::test_failed_job_retries_then_dead_letters`; `crates/medulla-source-types-machine/src/ingest_job.rs::tests::ack_decision_redelivers_then_dead_letters`; `crates/medulla-jobs/src/store/task_queue.rs::tests::dead_letter_ack_fails_task_and_parks_item_in_one_commit`; `crates/medulla-storage-tests/src/lineage_tests.rs::jobs_before_task_dead_letter_is_a_frozen_predecessor` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R001.10` | `tests/ingest/test_ingest_queue_served.py::test_hydration_kinds_use_hydration_queue` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R001.11` | `tests/ingest/test_ingest_queue_served.py::test_full_queue_refuses_and_depth_is_unchanged`; `crates/medulla-h-ingest-repository/src/ingest_queue.rs::tests::depth_report_orders_queues_and_saturates_age` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R001.12` | `tests/ingest/test_ingest_queue_served.py::test_lapsed_lease_redelivers_then_exhausts`; `crates/medulla-source-types-machine/src/ingest_job.rs::tests::claim_exhaustion_is_after_max_attempts` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R001.13` | `crates/medulla-kernel/src/metrics/tests.rs::ingest_metrics_after_success_retry_dead_letter` | L3 | exists |
| `MEDULLA-INGEST-WORKER-R001.14` | `tests/ingest/test_ingest_worker_contract_served.py::test_runner_call_sequence` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R001.1006` | `crates/medulla-ingestion-types/src/data_prep_declaration.rs::tests::declaration_round_trips_and_rejects_unknown_fields` | L1 | planned |
| `MEDULLA-INGEST-WORKER-R001.1007` | `crates/medulla-h-ingest-served/src/data_prep_declaration.rs::tests::replace_is_atomic_and_equal_digest_is_unchanged` | L2 | exists |
| `MEDULLA-INGEST-WORKER-R001.1008` | `tests/ingest/test_data_prep_declaration_served.py::test_declare_then_read_through_the_python_client` | L4 | exists |
| `MEDULLA-INGEST-WORKER-R001.1009` | `tests/ingest/test_data_prep_declaration_served.py::test_declare_refusals_change_nothing` | L4 | exists |
| `MEDULLA-INGEST-WORKER-R001.1010` | `tests/ingest/test_data_prep_declaration_served.py::test_report_counts_written_unchanged_refused` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R001.1011` | `benches/data_prep_declare.rs` | L5 | exists |
| `MEDULLA-INGEST-WORKER-R002.1` | `crates/medulla-ingestion-types/src/ontology_proposal.rs::tests::proposal_round_trips_and_starts_as_draft` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R002.2` | `crates/medulla-ingestion-types/src/ontology_proposal.rs::tests::score_proposal_checks_coverage_and_redundancy` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R002.3` | `crates/medulla-h-ingest-transcript/src/source_ingestion/proposals.rs::tests::judge_runs_inside_prepare` | L3 | planned |
| `MEDULLA-INGEST-WORKER-R002.4` | `crates/medulla-types/tests/ingest_rules.rs::a_failing_proposal_is_refused_stays_draft_and_allows_no_instances` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R002.5` | `tests/ingest/test_ontology_induction_served.py::test_receipt_reports_scores_and_replays` | L4 | Reads `coverage` and `redundancy` per item in the receipt node's `proposals` property for one admitted and one draft proposal, then replays the batch and reads them unchanged. |
| `MEDULLA-INGEST-WORKER-R002.6` | `tests/ingest/test_ontology_induction_served.py::test_passing_proposal_admitted_failing_stays_draft` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R002.7` | `tests/ingest/test_ontology_induction_served.py::test_draft_proposal_takes_no_instances` | L4 | A records batch whose pack mapping names `proposal:<draft_id>#<class>` refuses `PROPOSAL_NOT_ADMITTED` and writes zero nodes; the same batch against the admitted proposal writes records typed `<class>`. |
| `MEDULLA-INGEST-WORKER-R003.1` | `crates/medulla-ingestion-types/src/knowledge_atom.rs::tests::atom_round_trips_and_rejects_unknown_kind` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R003.2` | `crates/medulla-document/src/atoms.rs::tests::decompose_kinds_and_split` | L1 | planned |
| `MEDULLA-INGEST-WORKER-R003.3` | `tests/ingest/test_knowledge_atoms_served.py::test_ingest_then_context_cites_provenance` | L4 | exists |
| `MEDULLA-INGEST-WORKER-R003.4` | `crates/medulla-types/tests/ingest_rules.rs::an_atom_without_provenance_is_refused_and_no_relevant_atom_gives_an_empty_context` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R003.5` | `tests/ingest/test_knowledge_atoms_served.py::test_counts_in_receipt_and_context` | L4 |
| `MEDULLA-INGEST-WORKER-R003.6` | `tests/ingest/test_knowledge_atoms_served.py::test_ingest_then_context_cites_provenance` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R003.7` | `crates/medulla-source-types-machine/src/source_document.rs::tests::document_receipt_round_trips` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R003.8` | `crates/medulla-h-ingest/src/source_ingestion/documents.rs::tests::complete_document_is_idempotent` | L3 | planned |
| `MEDULLA-INGEST-WORKER-R003.9` | `crates/medulla-h-ingest/src/source_ingestion/documents.rs::tests::prepare_validates_document_after_resolution` | L3 | exists |
| `MEDULLA-INGEST-WORKER-R003.10.1` | `crates/medulla-h-ingest/src/source_ingestion/documents.rs::tests::invalid_document_quarantines_without_partial_graph` | L3 |
| `MEDULLA-INGEST-WORKER-R003.11` | `crates/medulla-h-ingest/src/source_ingestion/documents.rs::tests::quarantine_finish_and_replay_preserve_outcome` | L3 |
| `MEDULLA-INGEST-WORKER-R003.12` | `tests/ingest/test_document_normalization_served.py::test_document_batch_is_atomic`; `crates/medulla-h-ingest/src/source_ingestion/documents.rs::tests::failed_quarantine_commit_is_not_reported_durable` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R003.13` | `crates/medulla-source-types-machine/src/source_transcript.rs::tests::transcript_round_trips` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R003.14` | `crates/medulla-h-ingest-transcript/src/source_ingestion/transcript.rs::tests::source_sequence_and_identity_are_preserved` | L2 | planned |
| `MEDULLA-INGEST-WORKER-R003.15` | `crates/medulla-h-ingest-transcript/src/source_ingestion/transcript.rs::tests::prepare_routes_declared_transcript_format`; `tests/ingest/test_source_batch_kind_served.py::test_transcripts_batch_commits_thread_and_messages` | L3 | planned |
| `MEDULLA-INGEST-WORKER-R003.16` | `crates/medulla-h-ingest-transcript/src/source_ingestion/transcript.rs::tests::unknown_format_and_foreign_concept_are_refused` | L3 | planned |
| `MEDULLA-INGEST-WORKER-R003.17.1` | `crates/medulla-h-ingest-transcript/src/source_ingestion/transcript.rs::tests::transcript_read_enforces_the_stored_policy_action`; `tests/ingest/test_transcript_served.py::test_same_tenant_unauthorized_reads_are_denied`; `tests/ingest/test_restricted_source_reads_served.py::test_kg_read_cannot_see_quarantine_through_generic_reads`; `tests/ingest/test_restricted_source_reads_served.py::test_kg_read_cannot_see_transcripts_through_generic_reads` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R003.18` | `tests/ingest/test_transcript_served.py::test_thread_messages_are_shared_within_scope` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R003.19` | `tests/typed_packs/test_connector_vocabulary_served.py::test_pack_record_of_each_new_term_round_trips` | L4 | exists |
| `MEDULLA-INGEST-WORKER-R003.20` | `tests/typed_packs/test_connector_vocabulary_served.py::test_pack_record_of_each_new_term_round_trips` | L4 | exists |
| `MEDULLA-INGEST-WORKER-R604.1` | `crates/medulla-types/src/ingest_lanes.rs::tests::lane_ids_validate_and_round_trip` | L1 | planned |
| `MEDULLA-INGEST-WORKER-R604.2` | `crates/medulla-types/src/ingest_lanes.rs::tests::every_stage_has_one_class` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R604.3` | `tests/ingest/test_lane_admission_served.py::test_claim_enforces_admission`; `crates/medulla-h-jobs-executor-quality/src/task_queue.rs::tests::claim_runs_admission_before_leasing` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R604.4` | `tests/ingest/test_lane_admission_served.py::test_reserve_refusal_has_code_and_retry_hint` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R604.5` | `crates/medulla-kernel/src/metrics/tests.rs::lane_gauges_after_success_and_refusal` | L3 | exists |
| `MEDULLA-INGEST-WORKER-R604.6` | `benches/ingest_claim_admit.rs` | L5 | exists |
| `MEDULLA-INGEST-WORKER-R605.1` | `crates/medulla-ingestion-types/src/ingest_drain.rs::tests::types_round_trip_and_reject_bad_ids` | L1 | planned |
| `MEDULLA-INGEST-WORKER-R605.2` | `crates/medulla-h-ingest-repository/src/ingest_drain.rs::tests::ack_with_cursor_enqueues_next_page` | L3 | planned |
| `MEDULLA-INGEST-WORKER-R605.2` | `crates/medulla-h-ingest-repository/src/ingest_drain.rs::tests::a_crash_between_ack_steps_never_stalls_the_drain` | L3 | planned |
| `MEDULLA-INGEST-WORKER-R605.3` | `tests/ingest/test_source_drain_served.py::test_ingest_lands_in_the_routed_graph` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R605.4` | `tests/ingest/test_source_drain_served.py::test_redelivered_page_is_dropped` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R605.5` | `tests/ingest/test_source_drain_served.py::test_drain_chains_pages_and_reports` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R605.6` | `benches/ingest_drain.rs` | L5 | exists |
| `MEDULLA-INGEST-WORKER-R606.1` | `crates/medulla-types/src/ingest_materialize.rs::tests::report_round_trips_and_sums` | L1 | planned |
| `MEDULLA-INGEST-WORKER-R606.2` | `crates/medulla-h-ingest-transcript/src/source_ingestion.rs::tests::stamps_and_label_normalization` | L2 | planned |
| `MEDULLA-INGEST-WORKER-R606.3` | `tests/ingest/test_materialize_served.py::test_canned_vendor_batch_is_admitted` | L4 | exists |
| `MEDULLA-INGEST-WORKER-R606.4` | `tests/ingest/test_materialize_served.py::test_batch_without_source_system_is_refused_whole` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R606.5` | `tests/ingest/test_materialize_served.py::test_receipt_reports_per_class` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R606.6` | `benches/ingest_materialize.rs` | L5 | exists |
| `MEDULLA-INGEST-WORKER-R700.1` | `crates/medulla-document/src/fragment.rs::tests::golden_fragment_round_trips_and_rejects_bad_spans` | L1 | planned |
| `MEDULLA-INGEST-WORKER-R700.2` | `crates/medulla-document/tests/readers_scale.rs::time_and_memory_scale_linearly` | L2 | exists |
| `MEDULLA-INGEST-WORKER-R700.3` | `tests/ingest/test_readers_served.py::test_text_formats_yield_document_atoms` | L4 | exists |
| `MEDULLA-INGEST-WORKER-R700.4` | `tests/ingest/test_readers_served.py::test_reader_refusals_quarantine_without_projection` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R700.5` | `crates/medulla-document/tests/readers_scale.rs::spans_reextract_to_fragment_text` | L2 | exists |
| `MEDULLA-INGEST-WORKER-R700.6` | `tests/ingest/test_readers_served.py::test_each_format_yields_spanned_fragments` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R700.7` | `crates/medulla-document/tests/readers_formats.rs::pdf_pages_become_paged_fragments` | L2 | planned |
| `MEDULLA-INGEST-WORKER-R700.8` | `crates/medulla-document/tests/readers_formats.rs::docx_paragraphs_become_fragments` | L2 | planned |
| `MEDULLA-INGEST-WORKER-R700.9` | `crates/medulla-document/tests/readers_formats.rs::xlsx_rows_become_cell_range_fragments` | L2 | planned |
| `MEDULLA-INGEST-WORKER-R700.10` | `crates/medulla-document/tests/readers_formats.rs::eml_subject_and_body_become_fragments` | L2 | planned |
| `MEDULLA-INGEST-WORKER-R701.1` | `crates/medulla-ingestion-types/src/extracted_fact.rs::tests::golden_vector_round_trips_and_invalid_shapes_are_rejected` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R701.2` | `crates/medulla-types/tests/ingest_rules.rs::grounding_repairs_direction_and_deduper_scales_linearly` | L2 | exists |
| `MEDULLA-INGEST-WORKER-R701.3` | `crates/medulla-h-ingest-source/src/source_ingestion/facts.rs::tests::facts_reach_the_atom_store` | L3 | exists |
| `MEDULLA-INGEST-WORKER-R701.4` | `crates/medulla-types/tests/ingest_rules.rs::a_fact_without_evidence_is_refused_and_an_unfit_fact_stays_an_ungrounded_claim` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R701.5` | `tests/ingest/test_fact_grounding_served.py::test_unchanged_content_is_unchanged` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R701.6` | `tests/ingest/test_fact_grounding_served.py::test_direction_repair_and_ungrounded_claims` | L4 | exists |
| `MEDULLA-INGEST-WORKER-R701.6` | `benches/fact_grounding.rs` | L5 | exists |
| `MEDULLA-INGEST-WORKER-R701.7` | `tests/ingest/test_fact_grounding_served.py::test_link_needs_shared_mentions` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R702.1` | `crates/medulla-compute-assemble/src/sketch.rs::tests::lsh_config_validates_and_round_trips` | L1 | planned |
| `MEDULLA-INGEST-WORKER-R702.2` | `crates/medulla-compute-assemble/src/sketch.rs::tests::lsh_scaling_and_fn_rate` | L2 | planned |
| `MEDULLA-INGEST-WORKER-R702.3` | `crates/medulla-h-ingest/src/source_ingestion/documents.rs::tests::dedup_runs_before_atom_storage` | L3 | planned |
| `MEDULLA-INGEST-WORKER-R702.4` | `tests/ingest/test_lsh_dedup_served.py::test_near_duplicates_link_and_distinct_pass` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R702.5` | `tests/ingest/test_lsh_dedup_served.py::test_link_stores_similarity_estimate` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R702.6` | `tests/ingest/test_lsh_dedup_served.py::test_near_duplicates_link_and_distinct_pass` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R900.1` | `crates/medulla-ingestion-types/src/source_governance.rs::tests::record_governance_round_trips_and_rejects_invalid_shapes` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R900.2` | `crates/medulla-h-ingest-source/src/source_ingestion/governance.rs::tests::public_restricted_marked_and_hold_records` | L2 | exists |
| `MEDULLA-INGEST-WORKER-R900.3` | `tests/ingest/test_source_governance_served.py::test_policy_and_access_exist_with_the_node` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R900.4` | `crates/medulla-types/tests/ingest_rules.rs::conflicting_or_retention_less_governance_is_refused` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R900.5` | `tests/ingest/test_source_governance_served.py::test_receipt_counts_governed_refused_marked` | L4 | exists |
| `MEDULLA-INGEST-WORKER-R900.6` | `benches/ingest_source_governance.rs` | L5 | exists |
| `MEDULLA-INGEST-WORKER-R901.1` | `crates/medulla-ingestion-types/src/source_governance.rs::tests::source_row_version_round_trips_and_rejects_empty_table` | L1 | planned |
| `MEDULLA-INGEST-WORKER-R901.2` | `crates/medulla-h-ingest-source/src/source_ingestion/row_version.rs::tests::first_newer_and_replayed_versions` | L2 | planned |
| `MEDULLA-INGEST-WORKER-R901.3` | `tests/ingest/test_row_version_served.py::test_versioned_record_reads_back_its_locus` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R901.4` | `crates/medulla-types/tests/ingest_rules.rs::non_integer_or_decreasing_row_versions_are_refused` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R901.5` | `tests/ingest/test_row_version_served.py::test_receipt_counts_stored_superseded_refused` | L4 | planned |
| `MEDULLA-INGEST-WORKER-R901.6` | `benches/ingest_row_version.rs` | L5 | exists |
| `MEDULLA-INGEST-WORKER-R902.1` | `crates/medulla-types/tests/source_governance.rs::access_snapshot_round_trips` | L4 | exists |
| `MEDULLA-INGEST-WORKER-R902.2` | `crates/medulla-h-ingest-source/src/source_ingestion/permissions.rs::tests::access_batch_leaves_content_unchanged` | L2 | exists |
| `MEDULLA-INGEST-WORKER-R902.3.1` | `crates/medulla-source-types-machine/src/source_ingestion/tests.rs::batch_kind_requires_matching_extension` | L1 | planned |
| `MEDULLA-INGEST-WORKER-R902.4` | `crates/medulla-types/tests/ingest_rules.rs::unknown_records_and_oversized_groups_are_refused` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R902.5` | `tests/ingest/test_source_permission_sync_served.py::test_stale_restricted_record_fails_closed` | L4 | exists |
| `MEDULLA-INGEST-WORKER-R902.6` | `benches/ingest_permission_sync.rs` | L5 | exists |
| `MEDULLA-INGEST-WORKER-R903.1` | `crates/medulla-types/tests/source_governance.rs::reconcile_plan_round_trips` | L4 | exists |
| `MEDULLA-INGEST-WORKER-R903.2` | `crates/medulla-h-ingest-transcript/src/source_ingestion/sweep.rs::tests::missing_records_delete_after_grace` | L2 | exists |
| `MEDULLA-INGEST-WORKER-R903.3` | `crates/medulla-h-ingest-transcript/src/source_ingestion/sweep.rs::tests::sweep_methods_tombstone_only_the_due_record` | L2 | `sweep_methods` with an injected time returns no write before the grace window ends and only the dropped record's tombstone after it. Served wire check: `tests/ingest/test_source_reconcile_served.py::test_enumeration_prunes_deleted_record` (L4) asserts `missing_count` 1 and `deleted_count` 0 in the receipt. |
| `MEDULLA-INGEST-WORKER-R903.4` | `crates/medulla-types/tests/ingest_rules.rs::incomplete_enumerations_never_delete_and_mass_deletes_are_guarded` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R903.5` | `tests/ingest/test_source_reconcile_served.py::test_reconcile_receipt_reads_back` | L4 | Asserts `ids_digest`, `missing_count` 1, `deleted_count` 0 and an empty `override_principal`; needs no clock control. |
| `MEDULLA-INGEST-WORKER-R903.6` | `benches/ingest_source_reconcile.rs` | L5 | exists |
| `MEDULLA-INGEST-WORKER-R904.1` | `crates/medulla-types/tests/source_governance.rs::container_round_trips` | L4 | exists |
| `MEDULLA-INGEST-WORKER-R904.2` | `crates/medulla-core-lifecycle/tests/source_hierarchy.rs::subtree_returns_descendants` | L1 | planned |
| `MEDULLA-INGEST-WORKER-R904.3` | `tests/ingest/test_source_hierarchy_served.py::test_container_tree_ingests_and_links_records`; `tests/ingest/test_source_hierarchy_served.py::test_record_in_container_is_admitted_with_its_edge` | L4 | exists |
| `MEDULLA-INGEST-WORKER-R904.4` | `crates/medulla-types/tests/ingest_rules.rs::container_cycles_and_excess_depth_are_refused` | L1 | exists |
| `MEDULLA-INGEST-WORKER-R904.5` | `tests/ingest/test_source_hierarchy_served.py::test_container_tree_reads_back`; `crates/medulla-core-lifecycle/tests/source_hierarchy.rs::source_path_joins_ids_from_the_root` | L3 | planned |
| `MEDULLA-INGEST-WORKER-R904.6` | `tests/ingest/test_source_hierarchy_served.py::test_containers_ingest_and_scope` | L3 | planned |
| `MEDULLA-INGEST-WORKER-R910.1` | `crates/medulla-h-ingest-transcript/src/source_ingestion.rs::tests::stream_object_id_ignores_batch_and_source_name` | L1 | planned |
| `MEDULLA-INGEST-WORKER-R910.2` | `crates/medulla-h-ingest-transcript/src/source_ingestion.rs::tests::previous_digest_is_none_then_prior_batch_digest` | L2 | planned |
| `MEDULLA-INGEST-WORKER-R910.3` | `crates/medulla-h-admin-tests/src/connector_pack_served/scale.rs::a_second_batch_to_the_same_stream_chains_its_content_version` | L3 | exists |
| `MEDULLA-INGEST-WORKER-R910.4` | `tests/ingest/test_source_stream_versions_served.py::test_racing_writers_one_stale_refusal` | L3 | planned |
| `MEDULLA-INGEST-WORKER-R910.5` | `tests/ingest/test_source_stream_versions_served.py::test_receipt_names_digest_chain` | L3 | planned |
| `MEDULLA-INGEST-WORKER-R910.6` | `tests/ingest/test_source_stream_versions_served.py::test_second_batch_on_one_stream_admits` | L3 | planned |

## Negative and boundary cases

Blank job id or target, unknown job kind, a forged tenant, a duplicate delivery after ack, a full queue, a lapsed lease, a stale page cursor, a batch kind that does not match its extension, a classification that disagrees with the public flag, a decreasing row version, an incomplete enumeration, a container cycle, and an oversize, encrypted or corrupt document each leave durable state unchanged.

## Quality and release proof

Run `cargo test` for the touched crates, the served Python tests under `tests/ingest/`, and the spec gates `spec-standard`, `plan-conformance` and `spec-decomposition` with zero findings.

## Explicit state machine rows (Article XXXI)

- `MEDULLA-INGEST-WORKER-R911`: see each child (rollup).
- `MEDULLA-INGEST-WORKER-R911.1`: `crates/medulla-compute-assemble/src/parser/enrichment_work_machine.rs::tests::every_legal_transition_applies`, `crates/medulla-compute-assemble/src/parser/enrichment_work_machine.rs::tests::every_illegal_pair_is_refused_with_transition_refused`, `crates/medulla-compute-assemble/src/parser/enrichment_work_machine.rs::tests::no_writer_sets_stage_outside_apply`, `crates/medulla-rdf/tests/state_machine_vocabulary.rs::enrichment_work_machine_matches_edge_table` (planned, L1): proves: EligibleUnit/EnrichmentWorkStage state machine: route 1 census findings through EnrichmentWorkStage::apply.
- `MEDULLA-INGEST-WORKER-R911.2`: `crates/medulla-compute/src/parser/enrichment_machine.rs::tests::every_legal_transition_applies`, `crates/medulla-compute/src/parser/enrichment_machine.rs::tests::every_illegal_pair_is_refused_with_transition_refused`, `crates/medulla-compute/src/parser/enrichment_machine.rs::tests::no_writer_sets_stage_outside_apply`, `crates/medulla-rdf/tests/state_machine_vocabulary.rs::enrichment_machine_matches_edge_table` (planned, L1): proves: EnrichmentCandidate/EnrichmentStage state machine: route 1 census findings through EnrichmentStage::apply.
- `MEDULLA-INGEST-WORKER-R911.3`: `crates/medulla-types/src/ingest_machine.rs::tests::every_legal_transition_applies`, `crates/medulla-types/src/ingest_machine.rs::tests::every_illegal_pair_is_refused_with_transition_refused`, `crates/medulla-types/src/ingest_machine.rs::tests::no_writer_sets_stage_outside_apply`, `crates/medulla-rdf/tests/state_machine_vocabulary.rs::ingest_machine_matches_edge_table` (planned, L1): proves: StageReceipt/IngestStage state machine: route 2 census findings through IngestStage::apply.
- `MEDULLA-INGEST-WORKER-R911.4`: `crates/medulla-types/src/throughput_machine.rs::tests::every_legal_transition_applies`, `crates/medulla-types/src/throughput_machine.rs::tests::every_illegal_pair_is_refused_with_transition_refused`, `crates/medulla-types/src/throughput_machine.rs::tests::no_writer_sets_state_outside_apply`, `crates/medulla-rdf/tests/state_machine_vocabulary.rs::throughput_machine_matches_edge_table` (planned, L1): proves: ThroughputWindow/ThroughputState state machine: route 1 census findings through ThroughputState::apply.
- `MEDULLA-INGEST-WORKER-R912`: see each child (rollup).
- `MEDULLA-INGEST-WORKER-R912.1`: `crates/medulla-h-ingest-transcript/src/source_ingestion/sweep.rs::tests::every_legal_transition_applies`, `crates/medulla-h-ingest-transcript/src/source_ingestion/sweep.rs::tests::every_illegal_pair_is_refused_with_transition_refused`, `crates/medulla-h-ingest-transcript/src/source_ingestion/sweep.rs::tests::no_writer_sets_state_outside_transition`, `crates/medulla-rdf/tests/state_machine_vocabulary.rs::enumeration_run_machine_matches_edge_table` (planned, L1): proves: StagedRun/EnumerationRunState state machine: holder-level transition delegating to EnumerationRunState::apply.

## Subclass grounding, ontology slice and induction from instance data (R701.8 to R701.10, R913, R002.8 to R002.10)

- `MEDULLA-INGEST-WORKER-R701.8`: `crates/medulla-ingestion-types/tests/ingest_rules.rs::subclass_entity_grounds_to_declared_domain_and_cycle_refuses` (planned, L1): proves behavior: grounding accepts a subclass of the domain or range. The owning change adds it at this exact path.
- `MEDULLA-INGEST-WORKER-R701.9`: `crates/medulla-h-ingest/tests/admit_facts_subclass.rs::batch_cache_reads_reasoner_closure` (planned, L3): proves wiring: the cache builder fills the hierarchy. The owning change adds it at this exact path.
- `MEDULLA-INGEST-WORKER-R701.10`: `tests/ingest/test_grounding_subclass_served.py::test_dog_fact_grounds_to_animal_domain` (planned, L4): proves hot-path proof: a subclass fact grounds through the wire method. The owning change adds it at this exact path.
- `MEDULLA-INGEST-WORKER-R913`: `tests/ingest/test_ontology_slice_served.py::test_slice_selects_by_similarity_and_bypasses_small_ontology` (planned, L4): proves the engine serves the ontology slice that one extraction unit needs (rollup). The owning change adds it at this exact path.
- `MEDULLA-INGEST-WORKER-R913.1`: `crates/medulla-h-ingest/tests/ontology_slice.rs::top_classes_with_connected_properties_and_bypass` (planned, L2): proves model and behavior: the slice request and the selection rule. The owning change adds it at this exact path.
- `MEDULLA-INGEST-WORKER-R913.2`: `crates/medulla-h-ingest/tests/ontology_slice.rs::each_refusal_names_its_code` (planned, L2): proves refusal: slice errors. The owning change adds it at this exact path.
- `MEDULLA-INGEST-WORKER-R913.3`: `tests/ingest/test_ontology_slice_served.py::test_method_is_registered_with_read_action` (planned, L4): proves wiring: the served read and the sdk worker call. The owning change adds it at this exact path.
- `MEDULLA-INGEST-WORKER-R913.4`: `tests/ingest/test_ontology_slice_served.py::test_slice_selects_by_similarity_and_bypasses_small_ontology` (planned, L4): proves hot-path proof: slice then extract through the wire. The owning change adds it at this exact path.
- `MEDULLA-INGEST-WORKER-R002.8`: `crates/medulla-ingestion-types/tests/ingest_rules.rs::instance_profile_becomes_a_draft_proposal_with_thresholds` (planned, L1): proves model and behavior: induction from instance data. The owning change adds it at this exact path.
- `MEDULLA-INGEST-WORKER-R002.9`: `crates/medulla-h-ingest/tests/profile_proposals.rs::profile_refusals_and_admission_wiring` (planned, L3): proves refusal and wiring: profile limits and the admission call. The owning change adds it at this exact path.
- `MEDULLA-INGEST-WORKER-R002.10`: `tests/ingest/test_ontology_induction_served.py::test_instance_profile_admitted_after_checks` (planned, L4): proves hot-path proof: instance profile to admitted ontology. The owning change adds it at this exact path.
- `MEDULLA-INGEST-WORKER-R001.18`: `crates/medulla-kernel/src/metrics/tests.rs::the_ingest_status_answers_the_ingest_series_the_registry_holds` (planned, L3): proves wiring: the served read answers the ingest series the registry holds.

## Document intelligence row proofs

Each row names a planned test at an exact path; the owning change adds it there.

- `MEDULLA-INGEST-WORKER-R002.11`: `crates/medulla-h-ingest/tests/ontology_sample.rs::stratified_sample_is_deterministic_and_bounded` (planned, L2): proves behavior: the engine selects a stratified document sample for induction.
- `MEDULLA-INGEST-WORKER-R002.12`: `crates/medulla-ingestion-types/src/ontology_proposal.rs::tests::edits_apply_in_order_and_invalid_edits_name_their_index` (planned, L1): proves behavior: a person or an assistant revises a proposal by typed edits.
- `MEDULLA-INGEST-WORKER-R002.13`: `crates/medulla-h-ingest/tests/competency_check.rs::missing_terms_short_circuit_and_answers_cite_evidence` (planned, L3): proves behavior: a competency check proves whether a proposal answers a question on the sample extraction.
- `MEDULLA-INGEST-WORKER-R002.14`: `tests/ingest/test_ontology_modelling_served.py::test_staging_facts_never_reach_the_tenant_graph` (planned, L4): proves wiring: the sample extraction lands in a staging graph and the modelling methods are served.
- `MEDULLA-INGEST-WORKER-R002.15`: `tests/ingest/test_ontology_modelling_served.py::test_each_modelling_refusal_names_its_code` (planned, L4): proves refusal: modelling errors.
- `MEDULLA-INGEST-WORKER-R002.16`: `tests/ingest/test_ontology_modelling_served.py::test_verdicts_replay_and_revision_chain_reads` (planned, L4): proves evidence: verdicts and lineage are readable on the proposal.
- `MEDULLA-INGEST-WORKER-R002.17`: `tests/ingest/test_ontology_modelling_served.py::test_question_answered_only_after_revision` (planned, L4): proves hot-path proof: sample, revise and prove a question through the wire.
- `MEDULLA-INGEST-WORKER-R605.7`: `crates/medulla-ingestion-types/src/ingest_drain.rs::tests::drain_machine_legal_edges_apply_and_illegal_pairs_refuse` (planned, L1): proves model: a document-set drain and its explicit state machine.
- `MEDULLA-INGEST-WORKER-R605.8`: `tests/ingest/test_source_drain_served.py::test_document_drain_reports_stages_and_failed_documents` (planned, L4): proves behavior: per-stage progress and per-document outcomes.
- `MEDULLA-INGEST-WORKER-R605.9`: `tests/ingest/test_source_drain_served.py::test_pause_resume_cancel_and_restart` (planned, L4): proves wiring: pause, resume and cancel a drain, and resume after a restart.
- `MEDULLA-INGEST-WORKER-R605.10`: `tests/ingest/test_document_drain_scale.py::test_ten_thousand_documents_survive_a_restart` (planned, L4, nightly): proves hot-path proof and scale benchmark: ten thousand documents.
- `MEDULLA-INGEST-WORKER-R700.11`: `crates/medulla-document/tests/readers_formats.rs::epub_spine_chapters_become_headed_fragments` (planned, L2): proves ePUB reader.
- `MEDULLA-INGEST-WORKER-R700.12`: `crates/medulla-document/tests/readers_formats.rs::text_and_markdown_blocks_address_source_bytes` (planned, L2): proves plain text and Markdown readers.
- `MEDULLA-INGEST-WORKER-R913.5`: `crates/medulla-h-ingest/tests/ontology_slice.rs::slice_carries_comments_constraints_and_digest` (planned, L2): proves behavior: the slice carries labels, comments and shape constraints, and may come from a proposal.
- `MEDULLA-INGEST-WORKER-R920`: `tests/ingest/test_structured_split_served.py::test_structured_document_splits_at_blocks` (planned, L4): proves document chunks follow the document's structure (rollup).
- `MEDULLA-INGEST-WORKER-R920.1`: `crates/medulla-document/src/structured.rs::tests::chunk_types_round_trip_and_bad_knobs_refuse` (planned, L1): proves model: blocks, structured chunks and the chunking knobs.
- `MEDULLA-INGEST-WORKER-R920.2`: `crates/medulla-document/tests/structured_split.rs::no_cut_inside_rows_or_items_and_context_attaches` (planned, L2): proves behavior: the structure-aware splitter.
- `MEDULLA-INGEST-WORKER-R920.3`: `crates/medulla-document/tests/readers_formats.rs::readers_mark_headings_lists_tables_and_captions` (planned, L2): proves behavior: every reader marks its blocks.
- `MEDULLA-INGEST-WORKER-R920.4`: `crates/medulla-h-ingest/src/source_ingestion/documents.rs::tests::table_atoms_hold_whole_rows_with_header` (planned, L3): proves wiring: normalization splits by structure and atoms keep table rows whole.
- `MEDULLA-INGEST-WORKER-R920.5`: `tests/ingest/test_structured_split_served.py::test_giant_row_quarantines_without_projection` (planned, L4): proves refusal: a unit too large to keep whole.
- `MEDULLA-INGEST-WORKER-R920.6`: `crates/medulla-document/tests/structured_split.rs::every_chunk_and_context_span_reextracts` (planned, L2): proves evidence: every chunk and context re-extracts from its spans.
- `MEDULLA-INGEST-WORKER-R920.7`: `tests/ingest/test_structured_split_served.py::test_structured_document_splits_at_blocks` (planned, L4): proves hot-path proof: a structured document splits at its blocks through the wire.
- `MEDULLA-INGEST-WORKER-R921`: `tests/ingest/test_ontology_admission_served.py::test_only_valid_facts_enter_and_entailments_explain` (planned, L4): proves extracted facts enter the graph only when the admitted ontology validates them (rollup).
- `MEDULLA-INGEST-WORKER-R921.1`: `crates/medulla-ingestion-types/src/extracted_fact.rs::tests::ontology_batch_needs_provenance_and_verdicts_round_trip` (planned, L1): proves model: admission mode, extraction provenance, verdicts and rejected candidates.
- `MEDULLA-INGEST-WORKER-R921.2`: `crates/medulla-h-ingest/tests/ontology_admission.rs::out_of_ontology_terms_and_bad_literals_reject` (planned, L3): proves behavior: the closed-vocabulary check and entity typing.
- `MEDULLA-INGEST-WORKER-R921.3`: `crates/medulla-h-ingest/tests/ontology_admission.rs::shape_and_consistency_conflicts_keep_existing_data` (planned, L3): proves behavior: SHACL validation and the bounded consistency check, fact by fact.
- `MEDULLA-INGEST-WORKER-R921.4`: `crates/medulla-h-ingest/tests/ontology_admission.rs::admitted_triples_and_rejections_share_one_envelope` (planned, L3): proves wiring: admitted triples, provenance and rejected candidates commit in the batch envelope.
- `MEDULLA-INGEST-WORKER-R921.5`: `tests/ingest/test_ontology_admission_served.py::test_batch_refusals_write_nothing` (planned, L4): proves refusal: batch refusals and the rule that a rejection is never silent.
- `MEDULLA-INGEST-WORKER-R921.6`: `tests/ingest/test_ontology_admission_served.py::test_inverse_and_subclass_entailments_answer_sparql` (planned, L4): proves behavior: entailment derives the implied facts with propagated confidence.
- `MEDULLA-INGEST-WORKER-R921.7`: `crates/medulla-h-ingest/tests/fact_explanation.rs::entailed_fact_proof_leaves_resolve_to_spans` (planned, L3): proves behavior: one served explanation for an asserted, entailed or linked fact.
- `MEDULLA-INGEST-WORKER-R921.8`: `tests/ingest/test_ontology_admission_served.py::test_receipt_counts_by_reason_and_rejections_read_back` (planned, L4): proves evidence: the receipt counts admission outcomes, and rejected candidates are readable.
- `MEDULLA-INGEST-WORKER-R921.9`: `tests/ingest/test_ontology_admission_served.py::test_only_valid_facts_enter_and_entailments_explain` (planned, L4): proves hot-path proof: only valid facts enter, and entailments explain themselves through the wire.
- `MEDULLA-INGEST-WORKER-R922`: `tests/ingest/test_derived_fragments_served.py::test_scanned_page_and_figure_become_derived_atoms` (planned, L4): proves image pages and figures become derived text with model provenance (rollup).
- `MEDULLA-INGEST-WORKER-R922.1`: `crates/medulla-document/src/fragment.rs::tests::visual_units_and_derived_fragments_round_trip` (planned, L1): proves model: visual units, derived fragments and the document text machine.
- `MEDULLA-INGEST-WORKER-R922.2`: `crates/medulla-document/tests/readers_formats.rs::pdf_and_docx_list_image_pages_and_figures` (planned, L2): proves behavior: readers list visual units.
- `MEDULLA-INGEST-WORKER-R922.3`: `crates/medulla-h-ingest/src/source_ingestion/documents.rs::tests::derived_fragments_append_chunks_and_mark_atoms` (planned, L3): proves wiring: listed units reach the worker and derived batches become derived atoms.
- `MEDULLA-INGEST-WORKER-R922.4`: `tests/ingest/test_derived_fragments_served.py::test_each_derived_refusal_writes_nothing` (planned, L4): proves refusal: derived batches that do not match a listed unit.
- `MEDULLA-INGEST-WORKER-R922.5`: `crates/medulla-h-ingest/src/source_ingestion/documents.rs::tests::derived_atoms_reextract_from_the_derived_blob` (planned, L3): proves evidence: derived text is marked everywhere it is read.
- `MEDULLA-INGEST-WORKER-R922.6`: `tests/ingest/test_derived_fragments_served.py::test_scanned_page_and_figure_become_derived_atoms` (planned, L4): proves hot-path proof: a scanned page and a figure become derived atoms through the wire.
- `MEDULLA-INGEST-WORKER-R922.7`: `crates/medulla-plan/src/corpus_retrieval.rs::tests::passage_of_a_derived_atom_names_its_model` (planned, L1): proves evidence: passages mark derived text.
- `MEDULLA-INGEST-WORKER-R922.8`: `crates/medulla-types/src/ingest_machine.rs::tests::document_text_machine_edges` (L1) and `crates/medulla-rdf/tests/state_machine_vocabulary.rs::document_text_machine_matches_edge_table` (L1): proves machine: the document text state.

## Failure modes

The matrix covers the document intelligence rows. A cell names the covering row or gives the reason it does not apply.

| Row | Invalid input | Missing dependency | Concurrency or race | Partial failure | Retry and idempotency | Timeout or limit | Authz boundary | Upgrade, migration, rollback |
|---|---|---|---|---|---|---|---|---|
| `MEDULLA-INGEST-WORKER-R002.11` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.12` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.16` |
| `MEDULLA-INGEST-WORKER-R002.12` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.12` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.16` |
| `MEDULLA-INGEST-WORKER-R002.13` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.12` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.16` |
| `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.12` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.16` |
| `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.12` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.16` |
| `MEDULLA-INGEST-WORKER-R002.16` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.12` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.16` |
| `MEDULLA-INGEST-WORKER-R002.17` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.12` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.15` | `MEDULLA-INGEST-WORKER-R002.14` | `MEDULLA-INGEST-WORKER-R002.16` |
| `MEDULLA-INGEST-WORKER-R605.7` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.8` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.8` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.10` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.7` |
| `MEDULLA-INGEST-WORKER-R605.8` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.8` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.8` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.10` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.7` |
| `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.8` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.8` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.10` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.7` |
| `MEDULLA-INGEST-WORKER-R605.10` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.8` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.8` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.10` | `MEDULLA-INGEST-WORKER-R605.9` | `MEDULLA-INGEST-WORKER-R605.7` |
| `MEDULLA-INGEST-WORKER-R700.11` | `MEDULLA-INGEST-WORKER-R700.11` | `MEDULLA-INGEST-WORKER-R700.12` | n/a: a reader is a pure function of its bytes | `MEDULLA-INGEST-WORKER-R700.11` | n/a: a reader is a pure function of its bytes | `MEDULLA-INGEST-WORKER-R700.11` | n/a: the reader runs after admission checks the caller | n/a: a new reader changes no stored shape |
| `MEDULLA-INGEST-WORKER-R700.12` | `MEDULLA-INGEST-WORKER-R700.12` | `MEDULLA-INGEST-WORKER-R920.3` | n/a: a reader is a pure function of its bytes | `MEDULLA-INGEST-WORKER-R700.12` | n/a: a reader is a pure function of its bytes | `MEDULLA-INGEST-WORKER-R700.12` | n/a: the reader runs after admission checks the caller | n/a: a new reader changes no stored shape |
| `MEDULLA-INGEST-WORKER-R913.5` | `MEDULLA-INGEST-WORKER-R913.2` | `MEDULLA-INGEST-WORKER-R913.2` | n/a: a read of admitted ontology | n/a: a read writes nothing | n/a: a read writes nothing | `MEDULLA-INGEST-WORKER-R913.2` | `MEDULLA-INGEST-WORKER-R913.3` | `MEDULLA-INGEST-WORKER-R913.5` |
| `MEDULLA-INGEST-WORKER-R920.1` | `MEDULLA-INGEST-WORKER-R920.5` | `MEDULLA-INGEST-WORKER-R920.3` | n/a: the splitter is a pure function | `MEDULLA-INGEST-WORKER-R920.4` | `MEDULLA-INGEST-WORKER-R920.6` | `MEDULLA-INGEST-WORKER-R920.5` | n/a: runs inside an admitted ingest | `MEDULLA-INGEST-WORKER-R920.1` |
| `MEDULLA-INGEST-WORKER-R920.2` | `MEDULLA-INGEST-WORKER-R920.5` | `MEDULLA-INGEST-WORKER-R920.3` | n/a: the splitter is a pure function | `MEDULLA-INGEST-WORKER-R920.4` | `MEDULLA-INGEST-WORKER-R920.6` | `MEDULLA-INGEST-WORKER-R920.5` | n/a: runs inside an admitted ingest | `MEDULLA-INGEST-WORKER-R920.1` |
| `MEDULLA-INGEST-WORKER-R920.3` | `MEDULLA-INGEST-WORKER-R920.5` | `MEDULLA-INGEST-WORKER-R920.3` | n/a: the splitter is a pure function | `MEDULLA-INGEST-WORKER-R920.4` | `MEDULLA-INGEST-WORKER-R920.6` | `MEDULLA-INGEST-WORKER-R920.5` | n/a: runs inside an admitted ingest | `MEDULLA-INGEST-WORKER-R920.1` |
| `MEDULLA-INGEST-WORKER-R920.4` | `MEDULLA-INGEST-WORKER-R920.5` | `MEDULLA-INGEST-WORKER-R920.3` | n/a: the splitter is a pure function | `MEDULLA-INGEST-WORKER-R920.4` | `MEDULLA-INGEST-WORKER-R920.6` | `MEDULLA-INGEST-WORKER-R920.5` | n/a: runs inside an admitted ingest | `MEDULLA-INGEST-WORKER-R920.1` |
| `MEDULLA-INGEST-WORKER-R920.5` | `MEDULLA-INGEST-WORKER-R920.5` | `MEDULLA-INGEST-WORKER-R920.3` | n/a: the splitter is a pure function | `MEDULLA-INGEST-WORKER-R920.4` | `MEDULLA-INGEST-WORKER-R920.6` | `MEDULLA-INGEST-WORKER-R920.5` | n/a: runs inside an admitted ingest | `MEDULLA-INGEST-WORKER-R920.1` |
| `MEDULLA-INGEST-WORKER-R920.6` | `MEDULLA-INGEST-WORKER-R920.5` | `MEDULLA-INGEST-WORKER-R920.3` | n/a: the splitter is a pure function | `MEDULLA-INGEST-WORKER-R920.4` | `MEDULLA-INGEST-WORKER-R920.6` | `MEDULLA-INGEST-WORKER-R920.5` | n/a: runs inside an admitted ingest | `MEDULLA-INGEST-WORKER-R920.1` |
| `MEDULLA-INGEST-WORKER-R920.7` | `MEDULLA-INGEST-WORKER-R920.5` | `MEDULLA-INGEST-WORKER-R920.3` | n/a: the splitter is a pure function | `MEDULLA-INGEST-WORKER-R920.4` | `MEDULLA-INGEST-WORKER-R920.6` | `MEDULLA-INGEST-WORKER-R920.5` | n/a: runs inside an admitted ingest | `MEDULLA-INGEST-WORKER-R920.1` |
| `MEDULLA-INGEST-WORKER-R921.1` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.3` | `MEDULLA-INGEST-WORKER-R921.7` | `MEDULLA-INGEST-WORKER-R921.1` |
| `MEDULLA-INGEST-WORKER-R921.2` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.3` | `MEDULLA-INGEST-WORKER-R921.7` | `MEDULLA-INGEST-WORKER-R921.1` |
| `MEDULLA-INGEST-WORKER-R921.3` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.3` | `MEDULLA-INGEST-WORKER-R921.7` | `MEDULLA-INGEST-WORKER-R921.1` |
| `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.3` | `MEDULLA-INGEST-WORKER-R921.7` | `MEDULLA-INGEST-WORKER-R921.1` |
| `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.3` | `MEDULLA-INGEST-WORKER-R921.7` | `MEDULLA-INGEST-WORKER-R921.1` |
| `MEDULLA-INGEST-WORKER-R921.6` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.3` | `MEDULLA-INGEST-WORKER-R921.7` | `MEDULLA-INGEST-WORKER-R921.1` |
| `MEDULLA-INGEST-WORKER-R921.7` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.3` | `MEDULLA-INGEST-WORKER-R921.7` | `MEDULLA-INGEST-WORKER-R921.1` |
| `MEDULLA-INGEST-WORKER-R921.8` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.3` | `MEDULLA-INGEST-WORKER-R921.7` | `MEDULLA-INGEST-WORKER-R921.1` |
| `MEDULLA-INGEST-WORKER-R921.9` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.5` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.4` | `MEDULLA-INGEST-WORKER-R921.3` | `MEDULLA-INGEST-WORKER-R921.7` | `MEDULLA-INGEST-WORKER-R921.1` |
| `MEDULLA-INGEST-WORKER-R922.1` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.1` |
| `MEDULLA-INGEST-WORKER-R922.2` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.1` |
| `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.1` |
| `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.1` |
| `MEDULLA-INGEST-WORKER-R922.5` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.1` |
| `MEDULLA-INGEST-WORKER-R922.6` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.1` |
| `MEDULLA-INGEST-WORKER-R922.7` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.1` |
| `MEDULLA-INGEST-WORKER-R922.8` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.4` | `MEDULLA-INGEST-WORKER-R922.3` | `MEDULLA-INGEST-WORKER-R922.1` |
