# Knob table (MEDULLA-CONTRACT-R058)

Provider: medulla MEDULLA-CONTRACT-R058
Consumer: medulla MEDULLA-DURABLE-KERNEL-R083.5
Consumer: medulla MEDULLA-DURABLE-KERNEL-R083.9.5
Consumer: medulla MEDULLA-DURABLE-KERNEL-R800.3

The initial `KNOB_TABLE` of `crates/medulla-server-api-knob-config/src/knob_config.rs`: one entry per knob named by a spec row (`knob <name>`). Every knob is read from `--knob <name>=<value>`, then env `MEDULLA_<NAME>` (upper-case, dots to underscores), then the default. Ranges are inclusive. A `Fixed` knob has a one-value range; the evolution loop never changes it (MEDULLA-DECISION-ENGINE-R179).

| Knob | Type | Default | Range | Unit | Class | Env |
|---|---|---|---|---|---|---|
| `kvcache.hot_bytes` | u64 | 1073741824 | [67108864, 1099511627776] | bytes | Tunable | `MEDULLA_KVCACHE_HOT_BYTES` |
| `kvcache.warm_bytes` | u64 | 4294967296 | [67108864, 1099511627776] | bytes | Tunable | `MEDULLA_KVCACHE_WARM_BYTES` |
| `kvcache.cold_bytes` | u64 | 68719476736 | [67108864, 1099511627776] | bytes | Tunable | `MEDULLA_KVCACHE_COLD_BYTES` |
| `kvcache.min_worth` | f64 | 0.001 | [0, 1000] | ms per byte per hit | Tunable | `MEDULLA_KVCACHE_MIN_WORTH` |
| `resp.incr_retry_limit` | u64 | 8 | [1, 64] | attempts | Tunable | `MEDULLA_RESP_INCR_RETRY_LIMIT` |
| `kvcache.importance_weight` | f64 | 1 | [0, 10] | ratio | Tunable | `MEDULLA_KVCACHE_IMPORTANCE_WEIGHT` |
| `kvcache.promote_ema_alpha` | f64 | 0.5 | [0.05, 1] | ratio | Tunable | `MEDULLA_KVCACHE_PROMOTE_EMA_ALPHA` |
| `kvcache.promote_hysteresis` | f64 | 0.1 | [0, 1] | ratio | Tunable | `MEDULLA_KVCACHE_PROMOTE_HYSTERESIS` |
| `kvcache.promote_neighbor_radius` | u64 | 1 | [0, 8] | blocks | Tunable | `MEDULLA_KVCACHE_PROMOTE_NEIGHBOR_RADIUS` |
| `kvcache.promote_sink_blocks` | u64 | 1 | [0, 8] | blocks | Tunable | `MEDULLA_KVCACHE_PROMOTE_SINK_BLOCKS` |
| `kvcache.promote_recent_blocks` | u64 | 2 | [0, 64] | blocks | Tunable | `MEDULLA_KVCACHE_PROMOTE_RECENT_BLOCKS` |
| `kvcache.attention_report_max_blocks` | u64 | 65536 | [1, 1048576] | blocks | Tunable | `MEDULLA_KVCACHE_ATTENTION_REPORT_MAX_BLOCKS` |
| `kvcache.attention_sessions_max` | u64 | 64 | [1, 4096] | sessions | Tunable | `MEDULLA_KVCACHE_ATTENTION_SESSIONS_MAX` |
| `kvcache.attention_session_idle_ms` | u64 | 600000 | [1000, 86400000] | ms | Tunable | `MEDULLA_KVCACHE_ATTENTION_SESSION_IDLE_MS` |
| `kvcache.session_max_bytes` | u64 | 103079215104 | [67108864, 1099511627776] | bytes | Tunable | `MEDULLA_KVCACHE_SESSION_MAX_BYTES` |
| `kvcache.answer_max_bytes` | u64 | 268435456 | [1048576, 68719476736] | bytes | Tunable | `MEDULLA_KVCACHE_ANSWER_MAX_BYTES` |
| `rule_promotion.min_agreement` | f64 | 0.8 | [0.5, 1] | fraction | Tunable | `MEDULLA_RULE_PROMOTION_MIN_AGREEMENT` |
| `rule_promotion.min_overrides` | u64 | 5 | [1, 1000] | resolutions | Tunable | `MEDULLA_RULE_PROMOTION_MIN_OVERRIDES` |
| `council.quorum_fraction` | f64 | 0.5 | [0.5, 1] | fraction | Tunable | `MEDULLA_COUNCIL_QUORUM_FRACTION` |
| `designation.reward_decay` | f64 | 0.99 | [0.5, 1] | factor | Tunable | `MEDULLA_DESIGNATION_REWARD_DECAY` |
| `designation.max_required_capabilities` | u64 | 32 | [32, 32] | count | Fixed | `MEDULLA_DESIGNATION_MAX_REQUIRED_CAPABILITIES` |
| `xshard.decision_deadline_ms` | u64 | 30000 | [1000, 600000] | ms | Tunable | `MEDULLA_XSHARD_DECISION_DEADLINE_MS` |
| `designation.feed_claim_limit` | u64 | 16 | [1, 256] | outbox rows | Tunable | `MEDULLA_DESIGNATION_FEED_CLAIM_LIMIT` |
| `designation.feed_lease_ms` | u64 | 120000 | [1000, 3600000] | milliseconds | Tunable | `MEDULLA_DESIGNATION_FEED_LEASE_MS` |
| `designation.feed_idle_ms` | u64 | 500 | [10, 60000] | milliseconds | Tunable | `MEDULLA_DESIGNATION_FEED_IDLE_MS` |
| `topology.max_width` | u64 | 16 | [1, 16] | count | Tunable | `MEDULLA_TOPOLOGY_MAX_WIDTH` |
| `topology.max_depth` | u64 | 8 | [1, 8] | count | Tunable | `MEDULLA_TOPOLOGY_MAX_DEPTH` |
| `topology.max_rounds` | u64 | 8 | [1, 8] | count | Tunable | `MEDULLA_TOPOLOGY_MAX_ROUNDS` |
| `coding_agent.max_receipt_age` | u64 | 3600 | [3600, 3600] | seconds | Fixed | `MEDULLA_CODING_AGENT_MAX_RECEIPT_AGE` |
| `receipt.sweep_secs` | u64 | 30 | [1, 3600] | s | Tunable | `MEDULLA_RECEIPT_SWEEP_SECS` |
| `receipt.page` | u64 | 256 | [1, 10000] | receipts | Tunable | `MEDULLA_RECEIPT_PAGE` |
| `receipt.attempts` | u64 | 5 | [1, 100] | attempts | Tunable | `MEDULLA_RECEIPT_ATTEMPTS` |
| `receipt.attempt_secs` | u64 | 30 | [1, 3600] | s | Tunable | `MEDULLA_RECEIPT_ATTEMPT_SECS` |
| `receipt.keep_unwritten_secs` | u64 | 86400 | [60, 31536000] | s | Tunable | `MEDULLA_RECEIPT_KEEP_UNWRITTEN_SECS` |
| `control_lease.question_max_secs` | u64 | 2592000 | [86400, 31536000] | s | Tunable | `MEDULLA_CONTROL_LEASE_QUESTION_MAX_SECS` |
| `primitive.max_edges` | u64 | 256 | [16, 1024] | edges | Tunable | `MEDULLA_PRIMITIVE_MAX_EDGES` |
| `topology.analogy_min` | f64 | 0.6 | [0.1, 1.0] | ratio | Tunable | `MEDULLA_TOPOLOGY_ANALOGY_MIN` |
| `topology.lease_ttl_ms` | u64 | 900000 | [1000, 86400000] | ms | Tunable | `MEDULLA_TOPOLOGY_LEASE_TTL_MS` |
| `capacity.build_slot.ttl_ms` | u64 | 60000 | [10000, 600000] | ms | Tunable | `MEDULLA_CAPACITY_BUILD_SLOT_TTL_MS` |
| `capacity.build_slot.queue_ttl_ms` | u64 | 7200000 | [1000, 604800000] | ms | Tunable | `MEDULLA_CAPACITY_BUILD_SLOT_QUEUE_TTL_MS` |
| `capacity.sweep_secs` | u64 | 5 | [1, 3600] | s | Tunable | `MEDULLA_CAPACITY_SWEEP_SECS` |
| `topology.max_candidates` | u64 | 1000 | [1, 100000] | sets | Tunable | `MEDULLA_TOPOLOGY_MAX_CANDIDATES` |
| `topology.max_nodes` | u64 | 200000 | [1000, 5000000] | nodes | Tunable | `MEDULLA_TOPOLOGY_MAX_NODES` |
| `topology.max_edges` | u64 | 2000000 | [10000, 50000000] | edges | Tunable | `MEDULLA_TOPOLOGY_MAX_EDGES` |
| `feedback.max_rounds` | u64 | 5 | [1, 20] | rounds | Tunable | `MEDULLA_FEEDBACK_MAX_ROUNDS` |
| `schema_repair.shadow_sample_nodes` | u64 | 10000 | [100, 1000000] | nodes | Tunable | `MEDULLA_SCHEMA_REPAIR_SHADOW_SAMPLE_NODES` |
| `ontology_diff.max_listed` | u64 | 100 | [10, 1000] | ids | Tunable | `MEDULLA_ONTOLOGY_DIFF_MAX_LISTED` |
| `catalog.contract_break_report_max` | u64 | 100 | [10, 1000] | items | Tunable | `MEDULLA_CATALOG_CONTRACT_BREAK_REPORT_MAX` |
| `catalog.onboard_batch_max_triples` | u64 | 50000 | [1000, 500000] | triples | Tunable | `MEDULLA_CATALOG_ONBOARD_BATCH_MAX_TRIPLES` |
| `shacl.stored_graph_max_triples` | u64 | 5000000 | [1000, 100000000] | triples | Tunable | `MEDULLA_SHACL_STORED_GRAPH_MAX_TRIPLES` |
| `rdf_stage.chunk_max_bytes` | u64 | 33554432 | [1024, 268435456] | bytes | Tunable | `MEDULLA_RDF_STAGE_CHUNK_MAX_BYTES` |
| `rdf_stage.total_max_bytes` | u64 | 2147483648 | [1048576, 17179869184] | bytes | Tunable | `MEDULLA_RDF_STAGE_TOTAL_MAX_BYTES` |
| `rdf_stage.ttl_secs` | u64 | 3600 | [60, 604800] | seconds | Tunable | `MEDULLA_RDF_STAGE_TTL_SECS` |
| `rdf_commit.max_triples` | u64 | 20000000 | [1000, 200000000] | triples | Tunable | `MEDULLA_RDF_COMMIT_MAX_TRIPLES` |
| `orchestration_limits.page_size_max` | u64 | 100 | [1, 1000] | rows | Tunable | `MEDULLA_ORCHESTRATION_LIMITS_PAGE_SIZE_MAX` |
| `reputation.min_support` | u64 | 10 | [1, 1000] | observations | Tunable | `MEDULLA_REPUTATION_MIN_SUPPORT` |
| `transfer.min_backbones` | u64 | 2 | [2, 16] | count | Tunable | `MEDULLA_TRANSFER_MIN_BACKBONES` |
| `transfer.min_samples` | u64 | 30 | [10, 10000] | labels | Tunable | `MEDULLA_TRANSFER_MIN_SAMPLES` |
| `transfer.skill_after_successes` | u64 | 3 | [1, 100] | labels | Tunable | `MEDULLA_TRANSFER_SKILL_AFTER_SUCCESSES` |
| `uql.group.max_groups` | u64 | 100000 | [1, 1000000] | groups | Tunable | `MEDULLA_UQL_GROUP_MAX_GROUPS` |
| `transfer.min_rollouts` | u64 | 3 | [1, 100] | records | Tunable | `MEDULLA_TRANSFER_MIN_ROLLOUTS` |
| `memory_sync.cursor_ttl_s` | u64 | 900 | [60, 86400] | seconds | Tunable | `MEDULLA_MEMORY_SYNC_CURSOR_TTL_S` |
| `observe.worker_spin_busy_ratio` | f64 | 0.9 | [0.5, 1.0] | ratio | Tunable | `MEDULLA_OBSERVE_WORKER_SPIN_BUSY_RATIO` |
| `observe.lock_hold_warn_ms` | u64 | 5000 | [100, 600000] | ms | Tunable | `MEDULLA_OBSERVE_LOCK_HOLD_WARN_MS` |
| `memory.search_state_max_bytes` | u64 | 1048576 | [65536, 1048576] | bytes | Tunable | `MEDULLA_MEMORY_SEARCH_STATE_MAX_BYTES` |
| `toc.line_index_stride` | u64 | 64 | [16, 1024] | lines | Tunable | `MEDULLA_TOC_LINE_INDEX_STRIDE` |
| `held_item.min_passes` | u64 | 2 | [1, 20] | passes | Tunable | `MEDULLA_HELD_ITEM_MIN_PASSES` |
| `measured_fact.min_cases` | u64 | 30 | [1, 100000] | cases | Tunable | `MEDULLA_MEASURED_FACT_MIN_CASES` |
| `red_team.max_probes` | u64 | 50 | [1, 500] | probes | Tunable | `MEDULLA_RED_TEAM_MAX_PROBES` |
| `revision_proposals.page_limit` | u64 | 100 | [1, 1000] | rows | Tunable | `MEDULLA_REVISION_PROPOSALS_PAGE_LIMIT` |
| `identity.ownership_writer_share` | f64 | 0.10 | [0.01, 0.5] | fraction | Tunable | `MEDULLA_IDENTITY_OWNERSHIP_WRITER_SHARE` |
| `retrieval.lineage_depth` | u64 | 8 | [1, 16] | hops | Tunable | `MEDULLA_RETRIEVAL_LINEAGE_DEPTH` |
| `retrieval.topic_weight` | f64 | 0.3 | [0, 1] | ratio | Tunable | `MEDULLA_RETRIEVAL_TOPIC_WEIGHT` |
| `retrieval.replenish_max_rounds` | u64 | 6 | [1, 32] | rounds | Tunable | `MEDULLA_RETRIEVAL_REPLENISH_MAX_ROUNDS` |
| `retrieval.oversample_factor` | u64 | 4 | [1, 16] | factor | Tunable | `MEDULLA_RETRIEVAL_OVERSAMPLE_FACTOR` |
| `drift.sample_max` | u64 | 1000 | [10, 10000] | records | Tunable | `MEDULLA_DRIFT_SAMPLE_MAX` |
| `conformance.evidence_ttl_ms` | u64 | 2592000000 | [60000, 31536000000] | ms | Tunable | `MEDULLA_CONFORMANCE_EVIDENCE_TTL_MS` |
| `finance.regime_forecast.max_horizon` | u64 | 10000 | [1, 1000000] | steps | Tunable | `MEDULLA_FINANCE_REGIME_FORECAST_MAX_HORIZON` |
| `finance.regime_forecast.sum_tolerance` | f64 | 0.000000001 | [0.000000000001, 0.000001] | probability | Tunable | `MEDULLA_FINANCE_REGIME_FORECAST_SUM_TOLERANCE` |
| `finance.regime_forecast.max_brier` | f64 | 2.0 | [0.0, 2.0] | squared probability | Tunable | `MEDULLA_FINANCE_REGIME_FORECAST_MAX_BRIER` |
| `feedback.events_per_doc` | u64 | 1000 | [10, 100000] | events | Tunable | `MEDULLA_FEEDBACK_EVENTS_PER_DOC` |
| `feedback.rate_limit_per_hour` | u64 | 100 | [100, 100] | events per hour | Fixed | `MEDULLA_FEEDBACK_RATE_LIMIT_PER_HOUR` |
| `federated.raw_scan_cost_per_kib` | f64 | 1 | [1, 100] | cost units per KiB | Tunable | `MEDULLA_FEDERATED_RAW_SCAN_COST_PER_KIB` |
| `query.interactive_node_budget` | u64 | 100000 | [1000, 10000000] | nodes | Tunable | `MEDULLA_QUERY_INTERACTIVE_NODE_BUDGET` |
| `sparql.dataset_max_graphs` | u64 | 64 | [1, 64] | graphs | Tunable | `MEDULLA_SPARQL_DATASET_MAX_GRAPHS` |
| `sparql.read_max_bytes` | u64 | 1073741824 | [1048576, 1099511627776] | bytes | Tunable | `MEDULLA_SPARQL_READ_MAX_BYTES` |
| `query.plan_records` | u64 | 4096 | [256, 65536] | records | Tunable | `MEDULLA_QUERY_PLAN_RECORDS` |
| `query.planner_shadow_fraction` | f64 | 0.05 | [0.0, 0.2] | fraction | Tunable | `MEDULLA_QUERY_PLANNER_SHADOW_FRACTION` |
| `query.planner_min_records` | u64 | 64 | [16, 4096] | records | Tunable | `MEDULLA_QUERY_PLANNER_MIN_RECORDS` |
| `planner.gate.max_p95_ratio` | f64 | 0.7 | [0.7, 0.7] | ratio | Fixed | `MEDULLA_PLANNER_GATE_MAX_P95_RATIO` |
| `planner.gate.recall_k` | u64 | 50 | [50, 50] | matches | Fixed | `MEDULLA_PLANNER_GATE_RECALL_K` |
| `planner.gate.claims` | u64 | 10000 | [10000, 10000] | claims | Fixed | `MEDULLA_PLANNER_GATE_CLAIMS` |
| `planner.gate.embedding_dim` | u64 | 1024 | [1024, 1024] | dimensions | Fixed | `MEDULLA_PLANNER_GATE_EMBEDDING_DIM` |
| `planner.gate.attributes` | u64 | 8 | [8, 8] | attributes | Fixed | `MEDULLA_PLANNER_GATE_ATTRIBUTES` |
| `planner.gate.writers` | u64 | 4 | [4, 4] | writers | Fixed | `MEDULLA_PLANNER_GATE_WRITERS` |
| `planner.gate.writes_per_writer` | u64 | 250 | [250, 250] | writes | Fixed | `MEDULLA_PLANNER_GATE_WRITES_PER_WRITER` |
| `ingest.link_min_shared_mentions` | u64 | 2 | [1, 20] | count | Tunable | `MEDULLA_INGEST_LINK_MIN_SHARED_MENTIONS` |
| `media.max_blob_bytes` | u64 | 33554432 | [1048576, 268435456] | bytes | Tunable | `MEDULLA_MEDIA_MAX_BLOB_BYTES` |
| `synthesis.context_budget_tokens` | u64 | 8192 | [512, 1048576] | tokens | Tunable | `MEDULLA_SYNTHESIS_CONTEXT_BUDGET_TOKENS` |
| `sdlc.mode.evolving_requires_approval` | bool | true | [true, true] | flag | Fixed | `MEDULLA_SDLC_MODE_EVOLVING_REQUIRES_APPROVAL` |
| `sdlc.delivery.shadow_unprompted_in_development` | bool | true | [true, true] | flag | Fixed | `MEDULLA_SDLC_DELIVERY_SHADOW_UNPROMPTED_IN_DEVELOPMENT` |
| `sdlc.delivery.max_automated_review_rounds` | u64 | 3 | [1, 20] | rounds | Tunable | `MEDULLA_SDLC_DELIVERY_MAX_AUTOMATED_REVIEW_ROUNDS` |
| `sdlc.delivery.owner_approval_required` | bool | true | [true, true] | flag | Fixed | `MEDULLA_SDLC_DELIVERY_OWNER_APPROVAL_REQUIRED` |
| `pattern.doji_body_max` | f64 | 0.1 | [0.01, 0.3] | ratio | Tunable | `MEDULLA_PATTERN_DOJI_BODY_MAX` |
| `pattern.shadow_ratio_min` | f64 | 2.0 | [1.5, 4.0] | ratio | Tunable | `MEDULLA_PATTERN_SHADOW_RATIO_MIN` |
| `pattern.wick_max` | f64 | 0.1 | [0.0, 0.3] | ratio | Tunable | `MEDULLA_PATTERN_WICK_MAX` |
| `architecture_view.max_containers` | u64 | 512 | [16, 4096] | containers | Tunable | none (registry knob only) |
| `process.document_max_bytes` | u64 | 16777216 | [1024, 268435456] | bytes | Tunable | `MEDULLA_PROCESS_DOCUMENT_MAX_BYTES` |
| `process.document_max_depth` | u64 | 64 | [4, 256] | levels | Tunable | `MEDULLA_PROCESS_DOCUMENT_MAX_DEPTH` |
| `sync.max_records` | u64 | 50000 | [1, 1000000] | records | Tunable | `MEDULLA_SYNC_MAX_RECORDS` |
| `tables.deferred_fk_pending_max` | u64 | 100000 | [1, 10000000] | keys | Tunable | `MEDULLA_TABLES_DEFERRED_FK_PENDING_MAX` |
| `tables.trigger_depth_max` | u64 | 16 | [1, 64] | levels | Tunable | - |
| `pgwire.startup_timeout_ms` | u64 | 60000 | [1000, 600000] | ms | Tunable | - |
| `toc.max_span_lines` | u64 | 2000 | [10, 20000] | lines | Tunable | `MEDULLA_TOC_MAX_SPAN_LINES` |
| `context_budget.relevance_min` | f64 | 0.5 | [0.0, 1.0] | ratio | Tunable | - |
| `trace.critique_page_limit` | u64 | 64 | [1, 256] | rows | Tunable | `MEDULLA_TRACE_CRITIQUE_PAGE_LIMIT` |
| `batch.max_operations` | u64 | 64 | [1, 1024] | operations | Tunable | `MEDULLA_BATCH_MAX_OPERATIONS` |
| `validate_shape.node_budget` | u64 | 1000000 | [1000, 10000000] | nodes | Tunable | `MEDULLA_VALIDATE_SHAPE_NODE_BUDGET` |
| `generation.batch_nodes` | u64 | 256 | [16, 4096] | nodes | Tunable | `MEDULLA_GENERATION_BATCH_NODES` |
| `adapter.rank` | u64 | 8 | [1, 8] | directions | Tunable | `MEDULLA_ADAPTER_RANK` |
| `adapter.holdout_pct` | u64 | 20 | [5, 50] | percent | Tunable | `MEDULLA_ADAPTER_HOLDOUT_PCT` |
| `adapter.min_eval_items` | u64 | 30 | [10, 10000] | items | Tunable | `MEDULLA_ADAPTER_MIN_EVAL_ITEMS` |
| `adapter.max_resident_bytes` | u64 | 40960 | [4096, 1048576] | bytes | Tunable | `MEDULLA_ADAPTER_MAX_RESIDENT_BYTES` |
| `adapter.monitor_min_outcomes` | u64 | 50 | [10, 10000] | outcomes | Tunable | `MEDULLA_ADAPTER_MONITOR_MIN_OUTCOMES` |
| `adapter.max_per_tenant` | u64 | 64 | [1, 1024] | adapters | Tunable | `MEDULLA_ADAPTER_MAX_PER_TENANT` |
| `failure.context_steps` | u64 | 2 | [0, 8] | steps | Tunable | `MEDULLA_FAILURE_CONTEXT_STEPS` |
| `failure.min_count` | u64 | 3 | [2, 1000] | records | Tunable | `MEDULLA_FAILURE_MIN_COUNT` |
| `usage.min_trials` | u64 | 5 | [1, 1000] | outcomes | Tunable | `MEDULLA_USAGE_MIN_TRIALS` |
| `research.node_budget` | u64 | 1000 | [10, 100000] | nodes | Tunable | `MEDULLA_RESEARCH_NODE_BUDGET` |
| `research.depth_limit` | u64 | 3 | [1, 10] | links | Tunable | `MEDULLA_RESEARCH_DEPTH_LIMIT` |
| `research.value_floor_micro` | u64 | 0 | [0, 1000000] | micro-units | Tunable | `MEDULLA_RESEARCH_VALUE_FLOOR_MICRO` |
| `match.w_token` | u64 | 400000 | [0, 1000000] | ppm | Tunable | `MEDULLA_MATCH_W_TOKEN` |
| `match.w_label` | u64 | 300000 | [0, 1000000] | ppm | Tunable | `MEDULLA_MATCH_W_LABEL` |
| `match.w_embedding` | u64 | 300000 | [0, 1000000] | ppm | Tunable | `MEDULLA_MATCH_W_EMBEDDING` |
| `match.max_block` | u64 | 256 | [8, 4096] | features | Tunable | `MEDULLA_MATCH_MAX_BLOCK` |
| `match.score_min` | u64 | 600000 | [0, 1000000] | ppm | Tunable | `MEDULLA_MATCH_SCORE_MIN` |
| `match.entropy_mbit` | u64 | 3500 | [1000, 6000] | millibits | Tunable | `MEDULLA_MATCH_ENTROPY_MBIT` |
| `playbook.window` | u64 | 300 | [10, 86400] | seconds | Tunable | `MEDULLA_PLAYBOOK_WINDOW` |
| `playbook.flap_min_events` | u64 | 3 | [2, 100] | events | Tunable | `MEDULLA_PLAYBOOK_FLAP_MIN_EVENTS` |
| `er.candidate_k` | u64 | 16 | [1, 64] | neighbours | Tunable | `MEDULLA_ER_CANDIDATE_K` |
| `er.drift_window` | u64 | 200 | [20, 5000] | reviews | Tunable | `MEDULLA_ER_DRIFT_WINDOW` |
| `er.drift_max_ppm` | u64 | 150000 | [10000, 500000] | ppm | Tunable | `MEDULLA_ER_DRIFT_MAX_PPM` |
| `er.index_max_nodes` | u64 | 50000 | [100, 1000000] | nodes | Tunable | `MEDULLA_ER_INDEX_MAX_NODES` |
| `freshness.window` | u64 | 60 | [1, 3600] | seconds | Tunable | `MEDULLA_FRESHNESS_WINDOW` |
| `concept_lineage.read_max_successors` | u64 | 1024 | [1, 65536] | successors | Tunable | `MEDULLA_CONCEPT_LINEAGE_READ_MAX_SUCCESSORS` |
| `team.signal_max_age` | u64 | 30 | [1, 3600] | seconds | Tunable | none (registry knob, not an environment variable) |
| `connector_pack.projection_max_attempts` | u64 | 5 | [1, 50] | attempts | Tunable | `MEDULLA_CONNECTOR_PACK_PROJECTION_MAX_ATTEMPTS` |
| `connector_pack.projection_backoff_ms` | u64 | 1000 | [10, 600000] | milliseconds | Tunable | `MEDULLA_CONNECTOR_PACK_PROJECTION_BACKOFF_MS` |
| `connector_pack.projection_longest_s` | u64 | 900 | [60, 1500] | seconds | Tunable | `MEDULLA_CONNECTOR_PACK_PROJECTION_LONGEST_S` |
| `memory.give_back_bytes` | u64 | 536870912 | [67108864, 1099511627776] | bytes | Tunable | `MEDULLA_MEMORY_GIVE_BACK_BYTES` |
| `memory.give_back_percent` | u64 | 10 | [0, 100] | percent | Tunable | `MEDULLA_MEMORY_GIVE_BACK_PERCENT` |
| `graph.node_history_revisions` | u64 | 200000 | [0, 100000000] | revisions | Tunable | `MEDULLA_GRAPH_NODE_HISTORY_REVISIONS` |
| `pack.projection_parallelism` | u64 | 4 | [1, 16] | projections | Tunable | `MEDULLA_PACK_PROJECTION_PARALLELISM` |
| `pack.reproject_ready_wait_ms` | u64 | 5000 | [0, 600000] | milliseconds | Tunable | `MEDULLA_PACK_REPROJECT_READY_WAIT_MS` |

## Knobs declared by their owning rows

Every knob below is named by a spec row that declares it in `KNOB_TABLE` (a row of the file above is added by the owning row, not by this one). The owning row holds the authoritative default, range and class; a blank cell means the owning row states it in prose and the knob is registered with it. A knob that is in no row of this table and in no owning row is refused `KNOB_UNKNOWN`.

| Knob | Owning row | Default | Range | Class |
|---|---|---|---|---|
| `agent_admission.chat_reserve_divisor` | `MEDULLA-DECISION-ENGINE-R905` | 8 | [1, 64] |  |
| `agent_admission.promote_after_secs` | `MEDULLA-DECISION-ENGINE-R905` | 600 | [30, 86400] |  |
| `alert.auto_approve_min_successes` | `MEDULLA-DECISION-ENGINE-R911.3` | 3 | [1, 100] |  |
| `alert.deadline_received_secs` | `MEDULLA-DECISION-ENGINE-R911.7` | 60 | [10, 86400] | Tunable |
| `alert.level1_secs` | `MEDULLA-DECISION-ENGINE-R911.2` | 900 | [60, 3600] | Tunable |
| `alert.level2_secs` | `MEDULLA-DECISION-ENGINE-R911.2` | 3600 | [300, 86400] | Tunable |
| `alert.page_interval_secs` | `MEDULLA-DECISION-ENGINE-R911.2` | 3600 | [60, 86400] | Tunable |
| `alert.revert_margin_secs` | `MEDULLA-DECISION-ENGINE-R704.16` | 60 | [0, 600] | Tunable |
| `alert.tenant_pages_per_hour` | `MEDULLA-DECISION-ENGINE-R911.2` | 10 | [1, 10] | Tunable |
| `catalog.deprecate_penalty` | `MEDULLA-TYPED-PACKS-R108.16` | 0.5 | [0.1, 1.0] |  |
| `catalog.endorse_boost` | `MEDULLA-TYPED-PACKS-R108.16` | 1.25 | [1.0, 2.0] |  |
| `catalog.search_page_max` | `MEDULLA-TYPED-PACKS-R108.16` | 100 | [1, 1000] |  |
| `cdc.lag_max_ms` | `MEDULLA-UNIFIED-DATA-PLANE-R021.4` | 60 | [1,000, 86,400,000] |  |
| `cluster.refresh_drift_ratio` | `MEDULLA-CLUSTER-R009.2` | 1.5 |  |  |
| `code.answer_budget_tokens` | `MEDULLA-REPO-INGEST-R810` |  |  |  |
| `completion.repeat_limit` | `MEDULLA-DECISION-ENGINE-R121.101.1` | 2 | [1, 10] | Tunable |
| `connector_pack.seed_max_total_bytes` | `MEDULLA-TYPED-PACKS-R104.2` | 268435456 |  |  |
| `decision.interpretation_pass_interval_secs` | `MEDULLA-DECISION-ENGINE-R817.2` | 86400 | [3600, 604800] |  |
| `decision.list_page_max` | `MEDULLA-DECISION-ENGINE-R870.1` |  | [1, 1000] |  |
| `decision.why_not_budget_ms` | `MEDULLA-DECISION-ENGINE-R870.3` | 2000 | [100, 30000] |  |
| `drift.quality_decay_pct` | `MEDULLA-DECISION-ENGINE-R174.8.2.1` | 10 |  |  |
| `drift.quality_window` | `MEDULLA-DECISION-ENGINE-R174.8.2.1` | 256 |  |  |
| `drift.shift_threshold` | `MEDULLA-DECISION-ENGINE-R174.8.2` | 0.2 |  |  |
| `drift.vocabulary_growth_points` | `MEDULLA-DECISION-ENGINE-R174.8.2` | 5 |  |  |
| `engine.saga_recovery_batch` | `MEDULLA-DURABLE-KERNEL-R068.2` | 500 | [1, 10000] | Tunable |
| `engine.saga_recovery_budget_ms` | `MEDULLA-DURABLE-KERNEL-R068.2` | 120000 | [1000, 3600000] | Tunable |
| `entailment.sync_refresh_max_triples` | `MEDULLA-FEDERATED-QUERY-R941.2` | 100000 | [0, 10000000] | Tunable |
| `fleet_event.retention_days` | `MEDULLA-UNIFIED-DATA-PLANE-R760.7` | 30 | [1, 3,650] |  |
| `forecast.coverage_tolerance` | `MEDULLA-DECISION-ENGINE-R910.6` | 0.1 | [0.01, 0.4] |  |
| `forecast.licence_use` | `MEDULLA-DECISION-ENGINE-R910.5` | commercial |  |  |
| `forecast.min_support` | `MEDULLA-DECISION-ENGINE-R910.4` | 20 | [5, 1000] |  |
| `forecast.resolve_grace_steps` | `MEDULLA-DECISION-ENGINE-R910.3` | 2 | [0, 100] |  |
| `forecast.target_coverage` | `MEDULLA-DECISION-ENGINE-R910.6` | 0.8 | [0.5, 0.99] |  |
| `formal.check_timeout_s` | `MEDULLA-ANN-INDEX-QUALITY-R004.1` | 900 |  | Fixed |
| `formal.repair_max_attempts` | `MEDULLA-FORMAL-VERIFICATION-R001.7` | 3 | 1 to 3 | Fixed |
| `geometry.dim` | `MEDULLA-STATISTICAL-GEOMETRY-R001.1` | 128 | 2 to 1024 |  |
| `geometry.enabled` | `MEDULLA-STATISTICAL-GEOMETRY-R001.1` | false |  |  |
| `geometry.extension_error_bound` | `MEDULLA-STATISTICAL-GEOMETRY-R001.2` | 0.05 |  |  |
| `geometry.min_anchors` | `MEDULLA-STATISTICAL-GEOMETRY-R001.3` |  |  |  |
| `geometry.min_graph_nodes` | `MEDULLA-STATISTICAL-GEOMETRY-R001.1` | 1000 | 3 to 1000000 |  |
| `geometry.min_retained_cosine` | `MEDULLA-STATISTICAL-GEOMETRY-R001.3` | 0.95 |  |  |
| `governed.execute_deadline_s` | `MEDULLA-ORCH-VOCAB-R821.6` | 60 | [5, 3600] | Tunable |
| `governed.expiry_batch` | `MEDULLA-ORCH-VOCAB-R821.8` | 500 | [10, 5000] | Tunable |
| `governed.pending_ttl_s` | `MEDULLA-ORCH-VOCAB-R821.3` |  |  |  |
| `grounded.min_topic_support` | `MEDULLA-DECISION-ENGINE-R100.101.3` |  |  |  |
| `infer.batch_wait_ms.bulk` | `MEDULLA-MODEL-SERVING-R004` | 200 | [0, 5000] | Tunable |
| `infer.batch_wait_ms.interactive` | `MEDULLA-MODEL-SERVING-R004` | 5 | [0, 100] | Tunable |
| `infer.cache_entries` | `MEDULLA-MODEL-SERVING-R004` | 1280 | [0, 1000000] | Tunable |
| `infer.control_deadline_ms` | `MEDULLA-MODEL-SERVING-R004` | 50 | [1, 1000] | Tunable |
| `infer.device_max_bytes` | `MEDULLA-MODEL-SERVING-R003` | 22548578304 | [268435456, 1099511627776] | Tunable |
| `infer.endpoint_max_output_bytes` | `MEDULLA-MODEL-SERVING-R007` | 268435456 | [1048576, 4294967296] | Tunable |
| `infer.model_max_bytes` | `MEDULLA-MODEL-SERVING-R002` | 1073741824 | [1048576, 68719476736] | Tunable |
| `infer.queue_depth` | `MEDULLA-MODEL-SERVING-R004` | 256 | [1, 65536] | Tunable |
| `infer.record_batch_ms` | `MEDULLA-MODEL-SERVING-R005` | 0 | [0, 1000] | Tunable |
| `infer.resident_bytes` | `MEDULLA-MODEL-SERVING-R004` | 2147483648 | [16777216, 1099511627776] | Tunable |
| `infer.threads` | `MEDULLA-MODEL-SERVING-R002` | min(4, physical cores) | [1, 64] | Tunable |
| `ingest.drain_failed_list_max` | `MEDULLA-INGEST-WORKER-R605.8` | 1000 | [0, 10000] | Tunable |
| `ingest.drain_page_documents` | `MEDULLA-INGEST-WORKER-R605.7` | 50 | [1, 500] | Tunable |
| `ingest.receipt_retention` | `MEDULLA-REPO-INGEST-R006.1.1` | 2592000 | [86400, 31536000] | Tunable |
| `kvcache.recall_max_bytes` | `MEDULLA-DURABLE-KERNEL-R083.10.5` | 1048576 | [4096, 67108864] | Tunable |
| `machine.memory_reserve_bytes` | `MEDULLA-MACHINE-R011.2` | 0 | [0, 17179869184] | Tunable |
| `memory.drift_cka_min` | `MEDULLA-DECISION-ENGINE-R651.2.2` | 0.9 |  |  |
| `memory.export_max_records` | `MEDULLA-DECISION-ENGINE-R651.3` | 10000 |  |  |
| `memory.importance_floor` | `MEDULLA-DECISION-ENGINE-R651.8` | 0.05 |  |  |
| `memory.memento_token_cap` | `MEDULLA-DECISION-ENGINE-R651.2.1` | 512 |  |  |
| `memory.merge_cosine` | `MEDULLA-DECISION-ENGINE-R651.2` | 0.92 |  |  |
| `network.max_candidates` | `MEDULLA-NETWORK-DESIGN-R001.4` | 64 | 1 to 256 |  |
| `network.max_depth` | `MEDULLA-NETWORK-DESIGN-R001.4` | 4 | 1 to 8 |  |
| `network.max_provable_params` | `MEDULLA-NETWORK-DESIGN-R005.4` | 1 | 1,000 to 100,000,000 |  |
| `network.width_grid` | `MEDULLA-NETWORK-DESIGN-R001.4` |  |  |  |
| `orchestration_limits.window_samples_max` | `MEDULLA-ORCH-VOCAB-R009.18.1` | 1000 | [10, 10000] |  |
| `playbook.destructive_quorum` | `MEDULLA-DECISION-ENGINE-R704.14` | 2 | [1, 5] | Tunable |
| `playbook.heal_deadline_secs` | `MEDULLA-DECISION-ENGINE-R704.12` | 1800 | [60, 7200] | Tunable |
| `playbook.host_disk_used_max_ppm` | `MEDULLA-DECISION-ENGINE-R704.10` | 900000 | [500000, 990000] | Tunable |
| `playbook.recurrence_threshold` | `MEDULLA-DECISION-ENGINE-R704.9` | 3 | [2, 100] | Tunable |
| `playbook.recurrence_window_secs` | `MEDULLA-DECISION-ENGINE-R704.9` | 604800 | [3600, 2592000] | Tunable |
| `playbook.verify_window_secs` | `MEDULLA-DECISION-ENGINE-R704.15` | 300 | [30, 3600] | Tunable |
| `program.preplan_max_age_ms` | `MEDULLA-DECISION-ENGINE-R135.7` | 24 |  |  |
| `promotion.min_cases` | `MEDULLA-DECISION-ENGINE-R811.6` |  |  |  |
| `proofcheck.format_min` | `MEDULLA-DECISION-ENGINE-R652.20` | 1 |  |  |
| `proofcheck.max_export_bytes` | `MEDULLA-DECISION-ENGINE-R652.18` |  |  |  |
| `proofcheck.max_memory_mib` | `MEDULLA-DECISION-ENGINE-R652.18` | 4096 | [256, 65536] |  |
| `proofcheck.stack_mib` | `MEDULLA-DECISION-ENGINE-R652.18` | 256 | [8, 4096] |  |
| `proofcheck.timeout_s` | `MEDULLA-DECISION-ENGINE-R652.18` | 600 | [10, 3600] |  |
| `quantum.backend_queue_cap_s` | `MEDULLA-QUANTUM-WISDOM-R006` | 3600 |  |  |
| `quantum.queue_budget_s` | `MEDULLA-QUANTUM-WISDOM-R006` | 300 | 1 to 86400 |  |
| `query.analytical_as_of_exact` | `MEDULLA-FEDERATED-QUERY-R731.2` | false |  | Tunable |
| `query.entailment_max_triples` | `MEDULLA-FEDERATED-QUERY-R941.3` |  | [10000, 50000000] | Tunable |
| `query.path_max_hops` | `MEDULLA-FEDERATED-QUERY-R754` |  |  |  |
| `reasoning.causal_nrmse_max` | `MEDULLA-FEDERATED-QUERY-R608.3` |  |  |  |
| `reasoning.prover_max_steps` | `MEDULLA-LEAN-JUSTIFICATION-R004` |  |  |  |
| `recommend.codes_per_level` | `MEDULLA-DECISION-ENGINE-R175.2` | 256 |  |  |
| `recommend.kmeans_iters` | `MEDULLA-DECISION-ENGINE-R175.2` | 20 |  |  |
| `recommend.levels` | `MEDULLA-DECISION-ENGINE-R175.2` | 4 |  |  |
| `recommend.nearest_pull` | `MEDULLA-DECISION-ENGINE-R175.2` | 0.25 |  |  |
| `recommend.pause_alpha` | `MEDULLA-DECISION-ENGINE-R175.2` | 0.5 |  |  |
| `replay.max_file_bytes` | `MEDULLA-DURABLE-KERNEL-R885.2` | 1073741824 |  |  |
| `replay.retention_margin_secs` | `MEDULLA-DURABLE-KERNEL-R885.1` |  |  | Tunable |
| `resolve_entity.alpha` | `MEDULLA-DECISION-ENGINE-R032.2.2` | 0.1 s |  |  |
| `resolve_entity.gold_min_pairs` | `MEDULLA-DECISION-ENGINE-R032.2.3` | 200 |  |  |
| `retrieval.multivector.candidate_pool` | `MEDULLA-FEDERATED-QUERY-R760` | 200 | [1, 10000] | Fixed |
| `retrieval.multivector.max_vectors` | `MEDULLA-FEDERATED-QUERY-R765` | 1024 | [1, 16384] | Fixed |
| `retrieval.reranker_model` | `MEDULLA-FEDERATED-QUERY-R081.7.3` | unset |  |  |
| `review.every_steps` | `MEDULLA-DECISION-ENGINE-R134.11.1` | 20 | [0, 1000] |  |
| `robotics.clock.max_uncertainty_ms` | `MEDULLA-ROBOTICS-MODALITIES-R008` | 5 | [0, 1000] | Tunable |
| `robotics.episode.max_steps` | `MEDULLA-ROBOTICS-MODALITIES-R018` | 1000000 | [100, 100000000] | Tunable |
| `robotics.frames.staleness_ns` | `MEDULLA-ROBOTICS-MODALITIES-R006` | 10000000000 | [1000000, 86400000000000] | Tunable |
| `robotics.ingest.batch_bytes_max` | `MEDULLA-ROBOTICS-MODALITIES-R009` | 4194304 | [4096, 67108864] | Tunable |
| `robotics.ingest.batch_records_max` | `MEDULLA-ROBOTICS-MODALITIES-R009` | 500 | [1, 100000] | Tunable |
| `robotics.ingest.device_queue_max` | `MEDULLA-ROBOTICS-MODALITIES-R009` | 1000 | [1, 100000] | Tunable |
| `robotics.join.tolerance_ns` | `MEDULLA-ROBOTICS-MODALITIES-R003` | 1000000000 | [1, 3600000000000] | Tunable |
| `robotics.lane.deadline_ms` | `MEDULLA-ROBOTICS-MODALITIES-R023` | 50 | [1, 5000] | Tunable |
| `robotics.lane.ring_slots` | `MEDULLA-ROBOTICS-MODALITIES-R023` | 64 | [4, 4096] | Tunable |
| `robotics.latent.max_dim` | `MEDULLA-ROBOTICS-MODALITIES-R019` | 8192 | [64, 65536] | Tunable |
| `robotics.latent_index.cone_overfetch` | `MEDULLA-ROBOTICS-MODALITIES-R019.2` | 16 | [1, 256] | Tunable |
| `robotics.latent_index.hnsw_max_vectors` | `MEDULLA-ROBOTICS-MODALITIES-R019.2` | 100000 | [1000, 100000000] | Tunable |
| `robotics.pano.max_pixels` | `MEDULLA-ROBOTICS-MODALITIES-R017` | 33554432 | [1048576, 268435456] | Tunable |
| `robotics.pointcloud.index_threads` | `MEDULLA-ROBOTICS-MODALITIES-R002` | 1 | [1, 16] | Tunable |
| `robotics.pointcloud.max_points` | `MEDULLA-ROBOTICS-MODALITIES-R001` | 100000000 | [1000, 1000000000] | Tunable |
| `robotics.pointcloud.voxel_min_m` | `MEDULLA-ROBOTICS-MODALITIES-R002` | 0.5 | [0.01, 100.0] | Tunable |
| `robotics.prediction.cusum_k_sigma` | `MEDULLA-ROBOTICS-MODALITIES-R020` | 5.0 | [1.0, 20.0] | Tunable |
| `robotics.prediction.cusum_warmup` | `MEDULLA-ROBOTICS-MODALITIES-R020` | 30 | [2, 10000] | Tunable |
| `robotics.prediction.match_tolerance_ms` | `MEDULLA-ROBOTICS-MODALITIES-R012` | 50 | [0, 60000] | Fixed |
| `robotics.prediction.max_horizon` | `MEDULLA-ROBOTICS-MODALITIES-R020` | 64 | [1, 1024] | Fixed |
| `robotics.prediction.max_steps` | `MEDULLA-ROBOTICS-MODALITIES-R011` | 256 | [1, 4096] | Fixed |
| `robotics.profile.latent_working_set_seconds` | `MEDULLA-ROBOTICS-MODALITIES-R010.1` | 1 | [0, 10] | Tunable |
| `robotics.profile.max_rss_bytes` | `MEDULLA-ROBOTICS-MODALITIES-R010` | 268435456 | [33554432, 17179869184] | Tunable |
| `robotics.proposal.max_age_ms` | `MEDULLA-ROBOTICS-MODALITIES-R022` | 2000 | [10, 3600000] | Tunable |
| `robotics.proposal.max_state_lag_steps` | `MEDULLA-ROBOTICS-MODALITIES-R022` | 2 | [0, 1000] | Tunable |
| `robotics.recording.max_topics` | `MEDULLA-ROBOTICS-MODALITIES-R004` | 256 | [1, 4096] | Tunable |
| `robotics.replay.page_rows` | `MEDULLA-ROBOTICS-MODALITIES-R005` | 1000 | [1, 100000] | Tunable |
| `robotics.rollout.max_candidates` | `MEDULLA-ROBOTICS-MODALITIES-R021` | 1024 | [1, 65536] | Tunable |
| `scheduler.draft_max_files` | `MEDULLA-SCM-R020.1` | 256 | [1, 2048] | Tunable |
| `scheduler.draft_max_hunks` | `MEDULLA-SCM-R020.1` | 4096 | [1, 65536] | Tunable |
| `scheduler.draft_ttl_days` | `MEDULLA-SCM-R020.1` | 14 | [1, 90] | Tunable |
| `scheduler.embed_batch_symbols` | `MEDULLA-SCM-R006.1` | 64 | [1, 1024] |  |
| `scheduler.gate_compile_slots_per_worker` | `MEDULLA-SCM-R015.5` | 1 | [1, 8] | Tunable |
| `scheduler.gate_queue_max_waiting` | `MEDULLA-SCM-R015.5` | 4096 | [16, 65536] | Tunable |
| `scheduler.repo_footprint_bytes_per_source_byte` | `MEDULLA-SCM-R006.2` | 20 | [4, 200] | Tunable |
| `spend.lease_ttl_ms` | `MEDULLA-DURABLE-KERNEL-R867.1.2` | 604800000 | 3600000 to 2592000000 | Tunable |
| `spend.min_reservation` | `MEDULLA-DURABLE-KERNEL-R867.1.1` | 1000 | 1 to 10000000 | Tunable |
| `spend.warn_ppm` | `MEDULLA-DURABLE-KERNEL-R867.1.1` | 200000 | 0 to 1000000 | Tunable |
| `stall.failed_calls` | `MEDULLA-DECISION-ENGINE-R133.9.1` | 10 | [3, 100] | Tunable |
| `stall.no_progress_s` | `MEDULLA-DECISION-ENGINE-R133.9.1` | 10800 | [0, 604800] | Tunable |
| `stall.suspend_gap_ms` | `MEDULLA-DECISION-ENGINE-R133.9.1` | 30000 | [1000, 3600000] | Tunable |
| `storage.fault_exit_deadline_ms` | `MEDULLA-DURABLE-KERNEL-R884.2` | 30000 | [1000, 300000] | Tunable |
| `team_score.prior_strength` | `MEDULLA-ORCH-VOCAB-R751.751` |  |  |  |
| `tls.operator_ca_file` | `MEDULLA-DURABLE-KERNEL-R886.1` | unset |  |  |
| `work.registered_kinds_max` | `MEDULLA-UNIFIED-DATA-PLANE-R766.2` | 256 | [1, 4,096] |  |
| `worktree.hold_max_ms` | `MEDULLA-PLACEMENT-R786.11` | 14400000 | [60000, 86400000] | Tunable |
| `worktree.hold_ttl_ms` | `MEDULLA-PLACEMENT-R786.11` | 7200000 | [60000, 86400000] | Tunable |
| `alert.triage_deadline_critical_secs` | `MEDULLA-DECISION-ENGINE-R911.2.1` | 300 | [60, 3600] | Tunable |
| `alert.triage_deadline_page_secs` | `MEDULLA-DECISION-ENGINE-R911.2.1` | 900 | [60, 7200] | Tunable |
| `alert.owner_approval_ttl_secs` | `MEDULLA-DECISION-ENGINE-R911.2.1` | 1800 | [60, 86400] | Tunable |
| `wire.sign_in_timeout_ms` | u64 | 60000 | [1000, 600000] | ms | Tunable | `MEDULLA_WIRE_SIGN_IN_TIMEOUT_MS` |
| `wire.sign_in_connections` | u64 | 256 | [1, 65536] | connections | Tunable | `MEDULLA_WIRE_SIGN_IN_CONNECTIONS` |
| `query.nesting_limit` | u64 | 64 | [8, 128] | levels | Tunable | `MEDULLA_QUERY_NESTING_LIMIT` |
| `query.chain_limit` | u64 | 500 | [16, 500] | parts | Tunable | `MEDULLA_QUERY_CHAIN_LIMIT` |
| `graph.algorithm_rounds` | u64 | 10000 | [100, 10000000] | rounds | Tunable | `MEDULLA_GRAPH_ALGORITHM_ROUNDS` |
| `graph.path_steps` | u64 | 10000000000 | [1000000, 1000000000000000] | steps | Tunable | `MEDULLA_GRAPH_PATH_STEPS` |
| `graph.pattern_matches` | u64 | 100000 | [1000, 10000000] | matches | Tunable | `MEDULLA_GRAPH_PATTERN_MATCHES` |
| `graph.pattern_steps` | u64 | 100000000 | [2000000, 1000000000000] | steps | Tunable | `MEDULLA_GRAPH_PATTERN_STEPS` |
| `graph.pattern_nodes` | u64 | 256 | [8, 1000] | nodes | Tunable | `MEDULLA_GRAPH_PATTERN_NODES` |
| `mining.memory_bytes` | u64 | 536870912 | [1048576, 1099511627776] | bytes | Tunable | `MEDULLA_MINING_MEMORY_BYTES` |
| `mining.steps` | u64 | 200000000000 | [1000000, 1000000000000000] | steps | Tunable | `MEDULLA_MINING_STEPS` |
| `decision_log.rows_in_memory` | u64 | 100000 | [1000, 10000000] | records | Tunable | `MEDULLA_DECISION_LOG_ROWS_IN_MEMORY` |

## Wire shape

Input: repeatable `--knob <name>=<value>` command-line option and env `MEDULLA_<NAME>`; no wire message. Output: `KnobConfig`, one typed field per table row, handed to the listeners at startup.

## Refusal codes

`KNOB_INVALID` (value does not parse as the type), `KNOB_OUT_OF_RANGE` (outside the inclusive range), `KNOB_UNKNOWN` (a `--knob` name in no table). Each names the knob and the server exits non-zero before it binds.

## Owner rows

`MEDULLA-CONTRACT-R058` owns the loader and this table. The two `pack.` knobs are consumed by `MEDULLA-TYPED-PACKS-R002.16`.

## Authoritative types

`KnobConfig`, its `knobs!` declaration list and `KNOB_TABLE` in `crates/medulla-server-api-knob-config/src/knob_config.rs`; the table above mirrors that list.

## Test vectors

`crates/medulla-server-api-knob-config-tests/src/knob_config_tests.rs::tests` holds the loader vectors (parse, range and unknown-name refusals), and `promotion_knob_tests::promotion_knobs_have_defaults_and_bounds` holds the defaults and bounds of the nine promotion and session knobs.
