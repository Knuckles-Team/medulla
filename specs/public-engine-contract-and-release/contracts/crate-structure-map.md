# Crate structure map (MEDULLA-CONTRACT-R085.1 to R085.12)

The full mapping from the current tree (3.3.6, 247 crates under `crates/`) to the 3.3.7 structure, and the order of the sweep. Every crate name in a row of this spec is a current name, because the renames land last; this file is the one place that states the new names. Counts were measured on the tree at commit `47af514048`.

## Order of the sweep

One reviewable change per step. A step starts after the step before it has landed and is green. Nothing lands before the 3.3.6 cut.

| Step | Change | Rows | Starts when |
|---|---|---|---|
| 1 | Layout documents, `build.rs`, `conformance/native_hosting`, the parked split plan, internal-path comments | R085.9 | the 3.3.6 cut is tagged |
| 2 | Manifest hygiene: `publish = false`, authors, descriptions; `cargo xtask crate-manifests` | R085.2 | step 1 landed |
| 3 | Delete the 13 crates of table A; add `CRATE_EMPTY` to `cargo xtask crate-size-budget` | R085.6, R085.7 | step 2 landed |
| 4 | Timed A/B of the workspace-hack crate on a quiet validator slot, then remove or rename it | R085.8 | step 3 landed |
| 5 | Add `cargo xtask crate-names` as a listed check that `checks` does not yet run (`standalone: true`), with the 60 description rewrites of table F and the `Layer:` header on all 249 `lib.rs` | R085.1 | step 4 landed |
| 6 | Rename the 36 `medulla-h-*` crates to `medulla-handler-*` (table B, column step 6) | R085.3 | step 5 landed |
| 7 | The `tests` and `tools` layers, the merges of table D, the dev-edge rule and the 43 edge moves of table E | R085.5 | step 6 landed |
| 8 | Rename the crates of tables B (column final) and C, in the five changes numbered in column change; the fifth change sets `standalone: false` on `crate-names`, so `checks` runs it from then on | R085.4, R085.1 | step 7 landed |
| 9 | Vendor records and the stored diffs | R085.10 | step 8 landed |
| 10 | The root crate holds only entry points and re-exports | R085.11 | step 8 landed |
| 11 | Overlap report and the merges of table G; quantum wiring by the quantum-wisdom rows; then `cargo xtask crate-reachability` becomes blocking | R085.12, R085.7 | steps 9 and 10 landed |

Each step runs the same script: `scripts/crate_rename.py <map-file>` (new: R085.3 creates it), which reads the table of this file for that step, edits `Cargo.toml` members, every crate manifest, `Cargo.lock`, `pyproject.toml` `cargo_layers`, `scripts/`, `.github/`, `.config/` and every `specs/` path in one pass, and changes nothing on a second run.

## A. Deleted crates (13)

| Crate | Why | Step |
|---|---|---|
| `medulla-storage-owner` | 7-line `lib.rs`, no dependent, no Rust reference | 3 (R085.6) |
| `medulla-packs` | 7-line `lib.rs`, no dependent, no Rust reference | 3 (R085.6) |
| `medulla-vocab` | 7-line `lib.rs`, no dependent, no Rust reference | 3 (R085.6) |
| `medulla-ingest` | 7-line `lib.rs`, no dependent, no Rust reference | 3 (R085.6) |
| `medulla-decision-records` | 7-line `lib.rs`, no dependent, no Rust reference | 3 (R085.6) |
| `medulla-decision-eval` | 7-line `lib.rs`, no dependent, no Rust reference | 3 (R085.6) |
| `medulla-competency` | 7-line `lib.rs`, no dependent, no Rust reference | 3 (R085.6) |
| `medulla-competency-xsrc` | 7-line `lib.rs`, no dependent, no Rust reference | 3 (R085.6) |
| `medulla-repo-index` | 7-line `lib.rs`, no dependent, no Rust reference | 3 (R085.6) |
| `medulla-parity` | 7-line `lib.rs`, no dependent, no Rust reference | 3 (R085.6) |
| `medulla-placement` | 7-line `lib.rs`, no dependent, no Rust reference | 3 (R085.6) |
| `medulla-h-packs` | 7-line `lib.rs`, no dependent, no Rust reference | 3 (R085.6) |
| `medulla-tts-piper` | reachable from no shipped artifact in any feature set, and no row ships it | 3 (R085.7) |

## B. Handler crates: `medulla-h-*` to `medulla-handler-*` (36 renamed; `medulla-h-packs` is deleted in table A)

Column step 6 is the mechanical prefix change of R085.3. Column final is the name after R085.4; a cell that repeats the step-6 name means no second rename. Column change is the number of the R085.4 change (1 decide handlers, 2 ingest handlers, 3 graph, jobs and query handlers).

| Current | After step 6 | Final | Change |
|---|---|---|---|
| `medulla-h-admin-content` | `medulla-handler-admin-content` | `medulla-handler-admin-content` | - |
| `medulla-h-admin-schema` | `medulla-handler-admin-schema` | `medulla-handler-admin-schema` | - |
| `medulla-h-admin-tests` | `medulla-handler-admin-tests` | `medulla-handler-admin-tests` | - |
| `medulla-h-admin` | `medulla-handler-admin` | `medulla-handler-admin` | - |
| `medulla-h-compute` | `medulla-handler-compute` | `medulla-handler-compute` | - |
| `medulla-h-decide-base` | `medulla-handler-decide-base` | `medulla-handler-decide-ladder` | 1 |
| `medulla-h-decide-commit` | `medulla-handler-decide-commit` | `medulla-handler-decide-commit` | - |
| `medulla-h-decide-families` | `medulla-handler-decide-families` | `medulla-handler-decide-families` | - |
| `medulla-h-decide-learning-stat-adapter` | `medulla-handler-decide-learning-stat-adapter` | `medulla-handler-decide-learning-signals` | 1 |
| `medulla-h-decide-learning` | `medulla-handler-decide-learning` | `medulla-handler-decide-learning` | - |
| `medulla-h-decide-runlog-policy-activation` | `medulla-handler-decide-runlog-policy-activation` | `medulla-handler-decide-policy` | 1 |
| `medulla-h-decide-runlog` | `medulla-handler-decide-runlog` | `medulla-handler-decide-admission` | 1 |
| `medulla-h-decide` | `medulla-handler-decide` | `medulla-handler-decide` | - |
| `medulla-h-graph-gateway` | `medulla-handler-graph-gateway` | `medulla-handler-graph-gateway` | - |
| `medulla-h-graph-ops` | `medulla-handler-graph-ops` | `medulla-handler-graph-operations` | 3 |
| `medulla-h-graph` | `medulla-handler-graph` | `medulla-handler-graph` | - |
| `medulla-h-ingest-repository` | `medulla-handler-ingest-repository` | `medulla-handler-ingest-repository` | - |
| `medulla-h-ingest-served` | `medulla-handler-ingest-served` | `medulla-handler-ingest-changeset` | 2 |
| `medulla-h-ingest-source` | `medulla-handler-ingest-source` | `medulla-handler-ingest-source` | - |
| `medulla-h-ingest-transcript` | `medulla-handler-ingest-transcript` | `medulla-handler-ingest-documents` | 2 |
| `medulla-h-ingest` | `medulla-handler-ingest` | `medulla-handler-ingest` | - |
| `medulla-h-jobs-executor-quality` | `medulla-handler-jobs-executor-quality` | `medulla-handler-jobs-workers` | 3 |
| `medulla-h-jobs` | `medulla-handler-jobs` | `medulla-handler-jobs` | - |
| `medulla-h-mining` | `medulla-handler-mining` | `medulla-handler-mining` | - |
| `medulla-h-query-read-explain-handlers` | `medulla-handler-query-read-explain-handlers` | `medulla-handler-query-sql` | 3 |
| `medulla-h-query-read` | `medulla-handler-query-read` | `medulla-handler-query-read` | - |
| `medulla-h-query` | `medulla-handler-query` | `medulla-handler-query` | - |
| `medulla-h-retrieve` | `medulla-handler-retrieve` | `medulla-handler-retrieve` | - |
| `medulla-h-sparql` | `medulla-handler-sparql` | `medulla-handler-sparql` | - |
| `medulla-h-txn` | `medulla-handler-txn` | `medulla-handler-txn` | - |
| `medulla-h-decide-execution-answer-tests` | `medulla-handler-decide-execution-answer-tests` | merged into `medulla-handler-decide-tests` (table D) | 7 (R085.5) |
| `medulla-h-decide-family-served-tests` | `medulla-handler-decide-family-served-tests` | merged into `medulla-handler-decide-tests` (table D) | 7 (R085.5) |
| `medulla-h-decide-family-tests` | `medulla-handler-decide-family-tests` | merged into `medulla-handler-decide-tests` (table D) | 7 (R085.5) |
| `medulla-h-decide-served-stat-tests` | `medulla-handler-decide-served-stat-tests` | merged into `medulla-handler-decide-tests` (table D) | 7 (R085.5) |
| `medulla-h-decide-served-tests` | `medulla-handler-decide-served-tests` | merged into `medulla-handler-decide-tests` (table D) | 7 (R085.5) |
| `medulla-h-decide-stat-tests` | `medulla-handler-decide-stat-tests` | merged into `medulla-handler-decide-tests` (table D) | 7 (R085.5) |

## C. Other renames (10), change 4 and change 5 of R085.4

| Current | Final | What the crate holds | Change |
|---|---|---|---|
| `medulla-federation-engine` | `medulla-federation-foreign-sources` | ClickHouse, SQLite and warehouse foreign sources, federation execution and the SSRF guard | 4 |
| `medulla-identity-core-types-store` | `medulla-identity-store` | the identity store, its apply transitions and projection | 5 |
| `medulla-identity-core-types-relations` | `medulla-identity-relations` | authority, tenancy, audit, segment and denial data | 5 |
| `medulla-types-contract` | `medulla-method-contract` | the shared canonical contract values and wire DTO enums of the served methods | 5 |
| `medulla-mutation-types-harness-metrics` | `medulla-harness-records` | harness metrics, governed change records and transaction coordination machines | 5 |
| `medulla-protocol-types-result-contract` | `medulla-protocol-contracts` | blob, change-envelope, error-registry, fan-out, messaging and result contracts | 5 |
| `medulla-source-types-machine` | `medulla-ingest-job-types` | ingest jobs, schema drift records, source documents and transcripts | 5 |
| `medulla-server-api-knob-config` | `medulla-server-request-context` | authority context, batch compile, request replay, OIDC, read scope and server context | 4 |
| `medulla-server-router-arms-request-boundary` | `medulla-server-router-boundary` | the request-boundary dispatch of the router arms | 4 |
| `medulla-storage-recovery` | `medulla-storage-layout` | physical layout: codec, object, owner, payload, tables and recovery | 4 |

Change 1 renames 4 decide handlers, change 2 renames 2 ingest handlers, change 3 renames 3 handlers, change 4 renames 4 crates, change 5 renames 6 crates: 19 renames in five changes. A crate of tables B and C keeps every module; the renames move no file between crates.

## D. Test crates: the `tests` layer (25 today, 23 after the three conditional merges, 26 if none happens)

The layer `tests` is the last layer and holds every crate of this table. The 15,000-line cap of R077.1 does not apply to the `tests` layer; the 60-second self-compile budget of R077.2 does, and it is what decides a merge. A merge happens when the target's self-compile time in the validator report is at most 45 seconds; otherwise the crate stays.

| Current | Current layer | Final | Action |
|---|---|---|---|
| `medulla-ann-codes-tests` | storage | `medulla-ann-codes-tests` | moves to the `tests` layer |
| `medulla-graph-core-tests` | graph-core | `medulla-graph-core-tests` | moves to the `tests` layer |
| `medulla-h-admin-tests` | handlers | `medulla-handler-admin-tests` | renamed at step 6, moves to the `tests` layer |
| `medulla-h-decide-execution-answer-tests` | handlers | `medulla-handler-decide-tests` | merged (six crates into one) |
| `medulla-h-decide-family-served-tests` | handlers | `medulla-handler-decide-tests` | merged (six crates into one) |
| `medulla-h-decide-family-tests` | handlers | `medulla-handler-decide-tests` | merged (six crates into one) |
| `medulla-h-decide-served-stat-tests` | handlers | `medulla-handler-decide-tests` | merged (six crates into one) |
| `medulla-h-decide-served-tests` | handlers | `medulla-handler-decide-tests` | merged (six crates into one) |
| `medulla-h-decide-stat-tests` | handlers | `medulla-handler-decide-tests` | merged (six crates into one) |
| `medulla-persistence-tests` | adapters | `medulla-persistence-tests` | moves to the `tests` layer |
| `medulla-protocol-types-tests` | contract | `medulla-protocol-types-tests` | moves to the `tests` layer |
| `medulla-served-test-harness` | adapters | `medulla-served-test-harness` | moves to the `tests` layer |
| `medulla-server-api-knob-config-tests` | server-api | `medulla-server-request-context-tests` | renamed with its origin, moves to the `tests` layer |
| `medulla-server-cluster-tests` | adapters | `medulla-server-cluster-tests` | moves to the `tests` layer |
| `medulla-server-semantic-stage-tests` | adapters | `medulla-server-served-tests` | merged if the target is at most 45 seconds, else stays |
| `medulla-server-served-handler-tests` | adapters | `medulla-server-served-handler-tests` | moves to the `tests` layer |
| `medulla-server-served-observability-tests` | adapters | `medulla-server-served-tests` | merged if the target is at most 45 seconds, else stays |
| `medulla-server-served-tests` | adapters | `medulla-server-served-tests` | moves to the `tests` layer |
| `medulla-server-store-tests` | adapters | `medulla-server-store-tests` | moves to the `tests` layer |
| `medulla-sql-tests` | adapters | `medulla-sql-tests` | moves to the `tests` layer |
| `medulla-storage-tests` | storage | `medulla-storage-tests` | moves to the `tests` layer |
| `medulla-store-apply-development-lane-tests` | adapters | `medulla-store-apply-tests` | merged if the target is at most 45 seconds, else stays |
| `medulla-store-apply-tests` | adapters | `medulla-store-apply-tests` | moves to the `tests` layer |
| `medulla-table-store-tests` | engine | `medulla-table-store-tests` | moves to the `tests` layer |
| `medulla-test-ambient-auth` | adapters | `medulla-test-ambient-auth` | moves to the `tests` layer |
| `medulla-transaction-tests` | storage | `medulla-transaction-tests` | moves to the `tests` layer |

Six new test crates take the tests that import a higher layer (table E): `medulla-core-tests`, `medulla-capabilities-tests`, `medulla-kvcache-tests`, `medulla-modality-tests`, `medulla-rdf-tests`, `medulla-viz-core-tests`. A tested crate has at most one test crate named `<crate>-tests`. The four integration crates `medulla-server-served-tests`, `medulla-server-served-handler-tests`, `medulla-server-store-tests` and `medulla-server-cluster-tests` test the composed server, are named for their scope and are exempt from the one-per-crate rule. `medulla-sql-tests`, `medulla-served-test-harness` and `medulla-test-ambient-auth` keep their names. The layer `tools` holds `medulla-xtask`.

## E. Dev edges that point up (43 move; 56 to `medulla-test-ambient-auth` become legal)

99 `[dev-dependencies]` edges point to a later layer today. The 56 edges to `medulla-test-ambient-auth` are legal once that crate sits in the `tests` layer. The other 43 are listed here; each test file that imports the named crate moves to the destination test crate in the same change, and the edge is deleted.

| Crate (layer) | Dev edge to (layer) | Destination test crate |
|---|---|---|
| `medulla-capabilities` (contract) | `medulla-handler-jobs-workers` (handlers) | `medulla-capabilities-tests` |
| `medulla-core` (graph-core) | `medulla-rdf` (engine) | `medulla-core-tests` |
| `medulla-core` (graph-core) | `medulla-shacl` (engine) | `medulla-core-tests` |
| `medulla-core` (graph-core) | `medulla-reasoner` (engine) | `medulla-core-tests` |
| `medulla-handler-admin-content` (handlers) | `medulla-server` (server) | `medulla-server-served-handler-tests` |
| `medulla-handler-admin-schema` (handlers) | `medulla-server` (server) | `medulla-server-served-handler-tests` |
| `medulla-handler-admin-tests` (handlers) | `medulla-server` (server) | `medulla-server-served-handler-tests` |
| `medulla-handler-admin` (handlers) | `medulla-server` (server) | `medulla-server-served-handler-tests` |
| `medulla-handler-ingest-repository` (handlers) | `medulla-server` (server) | `medulla-server-served-handler-tests` |
| `medulla-handler-jobs-workers` (handlers) | `medulla-server` (server) | `medulla-server-served-handler-tests` |
| `medulla-handler-jobs` (handlers) | `medulla-server` (server) | `medulla-server-served-handler-tests` |
| `medulla-handler-query-sql` (handlers) | `medulla-server` (server) | `medulla-server-served-handler-tests` |
| `medulla-handler-query-read` (handlers) | `medulla-server` (server) | `medulla-server-served-handler-tests` |
| `medulla-handler-query` (handlers) | `medulla-server` (server) | `medulla-server-served-handler-tests` |
| `medulla-handler-sparql` (handlers) | `medulla-server` (server) | `medulla-server-served-handler-tests` |
| `medulla-handler-txn` (handlers) | `medulla-server` (server) | `medulla-server-served-handler-tests` |
| `medulla-kvcache` (storage) | `medulla-graph-algos` (engine) | `medulla-kvcache-tests` |
| `medulla-kvcache` (storage) | `medulla-graph-core` (graph-core) | `medulla-kvcache-tests` |
| `medulla-modality` (contract) | `medulla-tensor` (engine) | `medulla-modality-tests` |
| `medulla-modality` (contract) | `medulla-geo` (kernels) | `medulla-modality-tests` |
| `medulla-modality` (contract) | `medulla-document` (kernels) | `medulla-modality-tests` |
| `medulla-modality` (contract) | `medulla-image` (kernels) | `medulla-modality-tests` |
| `medulla-modality` (contract) | `medulla-audio` (kernels) | `medulla-modality-tests` |
| `medulla-modality` (contract) | `medulla-video` (kernels) | `medulla-modality-tests` |
| `medulla-modality` (contract) | `medulla-plan` (engine) | `medulla-modality-tests` |
| `medulla-modality` (contract) | `medulla-graph-core` (graph-core) | `medulla-modality-tests` |
| `medulla-modality` (contract) | `medulla-ann` (kernels) | `medulla-modality-tests` |
| `medulla-modality` (contract) | `medulla-table-store` (engine) | `medulla-modality-tests` |
| `medulla-modality` (contract) | `medulla-rdf` (engine) | `medulla-modality-tests` |
| `medulla-modality` (contract) | `medulla-tsdb` (engine) | `medulla-modality-tests` |
| `medulla-modality` (contract) | `medulla-kvcache` (storage) | `medulla-modality-tests` |
| `medulla-rdf` (engine) | `medulla-raft-membership` (service) | `medulla-rdf-tests` |
| `medulla-rdf` (engine) | `medulla-handler-ingest-documents` (handlers) | `medulla-rdf-tests` |
| `medulla-rdf` (engine) | `medulla-raft` (service) | `medulla-rdf-tests` |
| `medulla-rdf` (engine) | `medulla-raft-xshard` (service) | `medulla-rdf-tests` |
| `medulla-rdf` (engine) | `medulla-handler-retrieve` (handlers) | `medulla-rdf-tests` |
| `medulla-rdf` (engine) | `medulla-handler-ingest` (handlers) | `medulla-rdf-tests` |
| `medulla-rdf` (engine) | `medulla-server-ops` (service) | `medulla-rdf-tests` |
| `medulla-server-blob` (service) | `medulla-server` (server) | `medulla-server-served-tests` |
| `medulla-viz-core` (kernels) | `medulla-jobs` (engine) | `medulla-viz-core-tests` |
| `medulla-wire-core` (handlers) | `medulla-server` (server) | `medulla-server-served-tests` |
| `medulla-wire-msg` (handlers) | `medulla-server` (server) | `medulla-server-served-tests` |
| `medulla-wire` (handlers) | `medulla-server` (server) | `medulla-server-served-tests` |

The table lists 43 edges.

## F. Descriptions that say a size cut (60 crates)

The check bans these phrases in a crate description: `moved partition of`, `split from`, `partition of`, `split out`, `split into`, `(split:`, `crate-split`, `core split`, `test partition`. The 60 crates below carry one today. The rewrite is one sentence naming the crate's own job, taken from the first line of its `lib.rs` doc after the layer header.

`medulla-agent-graph-types`, `medulla-core-exchange`, `medulla-core-lifecycle`, `medulla-core-vocabulary`, `medulla-decision-adapter`, `medulla-decision-friction`, `medulla-decision-knowledge-flag`, `medulla-decision-run-types`, `medulla-edge-index`, `medulla-federation-engine`, `medulla-graph-community`, `medulla-graph-durable-tier`, `medulla-graph-neighborhood`, `medulla-graph-schema-sources`, `medulla-h-decide-commit`, `medulla-h-decide-execution-answer-tests`, `medulla-h-decide-families`, `medulla-h-decide-family-served-tests`, `medulla-h-decide-learning-stat-adapter`, `medulla-h-decide-runlog-policy-activation`, `medulla-h-decide-served-stat-tests`, `medulla-h-graph-ops`, `medulla-h-ingest-served`, `medulla-h-ingest-source`, `medulla-h-ingest-transcript`, `medulla-h-jobs-executor-quality`, `medulla-h-query-read-explain-handlers`, `medulla-identity-core-types-relations`, `medulla-identity-core-types-store`, `medulla-mutation-types-harness-metrics`, `medulla-numeric-business`, `medulla-numeric-risk`, `medulla-persistence-auxiliary-stores`, `medulla-persistence-catalog-ledgers`, `medulla-persistence-shardops`, `medulla-plan-uql`, `medulla-protocol-types-debezium-bridge`, `medulla-protocol-types-result-contract`, `medulla-protocol-types-tests`, `medulla-raft-command`, `medulla-raft-membership`, `medulla-rdf-geosparql`, `medulla-reasoner-datalog`, `medulla-result-freshness`, `medulla-server-api-knob-config`, `medulla-server-api`, `medulla-server-graph-request-boundary`, `medulla-server-graph-served-methods`, `medulla-server-router-arms-request-boundary`, `medulla-server-semantic-stage-tests`, `medulla-server-served-observability-tests`, `medulla-source-types-machine`, `medulla-storage-recovery`, `medulla-store-apply-development-lane-tests`, `medulla-table-catalog`, `medulla-table-constraints`, `medulla-table-scope`, `medulla-transaction-occ`, `medulla-types-contract`, `medulla-work-types-orchestration`

## G. Overlap groups (R085.12)

| Group | Crates | Question the report answers |
|---|---|---|
| 1 | `medulla-persistence-records`, `medulla-persistence-catalog-ledgers` | both hold connector-pack and decision records |
| 2 | `medulla-store`, `medulla-storage`, `medulla-direct-state` | physical state |
| 3 | `medulla-observe`, `medulla-server-obs`, `medulla-kernel` metrics | observability |
| 4 | `medulla-semantic-index`, `medulla-semantic-index-service`, `medulla-ann-codes` | one semantic index |
| 5 | `medulla-persistence-ops`, `medulla-persistence-shardops` | both hold shard migration, resharding and backup |

## H. The `medulla-types` module pin (R085.4)

`tests/test_types_slices.py` is deleted by `MEDULLA-CONTRACT-R090`, so its pin moves here. `medulla-types` holds exactly these 15 stay-set modules at the end of change 5: `contract`, `msgpack`, `types`, `keyset_page`, `tenant_cursor`, `runtime_limit`, `lease_vocab`, `concept_id`, `evidence_class`, `modality`, `durable_unit`, `durability_class`, `delta`, `transition_refused`, `test_support`.

The 50 modules below are still in the crate at head and are the debt: the target is 0, each leaves in the row that owns its destination crate, and a module that is in neither list fails `CRATE_TYPES_MODULE_UNPINNED`.

`access_request_machine`, `archimate_exchange`, `capability_machine`, `change_request_machine`, `claim_machine`, `clock`, `code_explanation`, `code_map`, `contradiction_machine`, `deployment_profile`, `design_read`, `durable_unit_machine`, `edit_machine`, `finance_forecast`, `gap_machine`, `gap_topic_machine`, `geo_task_machine`, `glossary_term_machine`, `harness_session`, `ingest_lanes`, `ingest_machine`, `ingest_materialize`, `ingest_throughput`, `knowledge_bundle`, `materialization_status_machine`, `node_body`, `numeric_kernel`, `ontology_base`, `ontology_proposal_machine`, `participant_refusals`, `policy_document`, `process_exchange`, `process_import`, `profile_grant_machine`, `projection_read`, `proof`, `quality_rule_machine`, `reservation_machine`, `retrieval`, `retrieval_round`, `row_change`, `run_trace_export`, `semantic_enrichment`, `shape_report`, `spec_report`, `tenant_identity`, `throughput_machine`, `unified_row`, `usage_limits`, `viewport`

## I. Crates added by other specs

| Crate | Row | Layer | Notes |
|---|---|---|---|
| `medulla-infer` | MEDULLA-MODEL-SERVING-R001 | `engine` | new; the handler glue stays in `medulla-h-compute` (handler layer); the crate gets its `Layer: engine` header, one entry in the `cargo_layers` list of the coupling configuration in `pyproject.toml` placed with the other `engine` crates, and the 250th `lib.rs` of the `Layer:` header count of step 5 |

The `ort =2.0.0-rc.15` pin that `medulla-tts-piper` carries moves to `medulla-infer` in the same change that deletes `medulla-tts-piper` (R085.7, step 3), so no step leaves the pin without a manifest; the `model-inference-device` feature of `medulla-infer` is the only feature that links `ort`. `medulla-infer` is reachable through `--all-features` of the root package, which `crate-reachability` (R085.7) includes, so it is counted as reachable.

## Provider and consumer

Provider: medulla MEDULLA-CONTRACT-R085
Consumer: medulla MEDULLA-CONTRACT-R085.4

## Wire shape

None. The map renames build crates and moves tests; no served method, request field or serde name changes. The Python modules `medulla.engine` and `medulla.numeric` keep their crates and their import paths.

## Refusal codes

| Code | Row | Declared in |
|---|---|---|
| `CRATE_NAME_VAGUE` | R085.1 | `tools/xtask/src/crate_names.rs` |
| `CRATE_NAME_RETIRED` | R085.1 | `tools/xtask/src/crate_names.rs` |
| `CRATE_DESCRIPTION_CUT` | R085.1, R085.4 | `tools/xtask/src/crate_names.rs` |
| `CRATE_LAYER_HEADER_MISMATCH` | R085.1 | `tools/xtask/src/crate_names.rs` |
| `CRATE_PUBLISHABLE` | R085.2 | `tools/xtask/src/crate_manifests.rs` |
| `CRATE_AUTHOR_PLACEHOLDER` | R085.2 | `tools/xtask/src/crate_manifests.rs` |
| `CRATE_DESCRIPTION_MISSING` | R085.2 | `tools/xtask/src/crate_manifests.rs` |
| `CRATE_TEST_LAYER` | R085.5 | `scripts/check_crate_graph.py` |
| `DEV_EDGE_POINTS_UP` | R085.5 | `scripts/check_crate_graph.py` |
| `CRATE_EMPTY` | R085.6 | `tools/xtask/src/crate_size_budget.rs` |
| `CRATE_UNREACHABLE` | R085.7 | `tools/xtask/src/crate_reachability.rs` |
| `WORKSPACE_HACK_REPORT_MISSING` | R085.8 | `tools/xtask/src/workspace_hack.rs` |
| `THIRD_PARTY_PATCH_UNDOCUMENTED` | R085.10 | `scripts/third_party_sources.py` |
| `FACADE_HOLDS_LOGIC` | R085.11 | `scripts/check_crate_graph.py` |
| `CRATE_BOUNDARY_UNSTATED` | R085.12 | `scripts/crate_overlap_report.py` |
| `CRATE_TYPES_MODULE_UNPINNED` | R085.4 | `tools/xtask/src/crate_names.rs` |

## Authoritative types

The `cargo_layers` table of `pyproject.toml` is the one layer model. After step 7 it holds eleven layers in this order: `contract`, `kernels`, `storage`, `graph-core`, `engine`, `service`, `handlers`, `server`, `adapters`, `tests`, `tools`. A normal edge points to the same layer or an earlier one. A dev edge may also point to `tests`. The `lib.rs` header of every crate begins `//! Layer: <name>.`.

## Test vectors

| Case | Input | Result |
|---|---|---|
| handler rename | `medulla-h-decide-base` | `medulla-handler-decide-base` at step 6, `medulla-handler-decide-ladder` at step 8 |
| decide test merge | `medulla-h-decide-stat-tests` | `medulla-handler-decide-stat-tests` at step 6, merged into `medulla-handler-decide-tests` at step 7 |
| dev edge | `medulla-kvcache` (storage) dev-depends on `medulla-graph-core` (graph-core) | `DEV_EDGE_POINTS_UP` until its tests move to `medulla-kvcache-tests` |
| description | `medulla-engine: x, split from medulla-core` | `CRATE_NAME_RETIRED` and `CRATE_DESCRIPTION_CUT` |
