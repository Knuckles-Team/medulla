# Crate structure (MEDULLA-CONTRACT-R085)

The layers and the crates in them are the `cargo_layers` table of `pyproject.toml`, and what a crate holds is the `description` of its manifest. This file holds what is still to change, and the contracts of the checks. A letter names a table; rows cite the letters.

## E. Dev edges that point up (R085.14)

Each test file that imports the named crate moves to the test crate of its line, and the edge is deleted.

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

## H. The `medulla-types` module pin (R085.13)

The stay set of `medulla-types`: `contract`, `msgpack`, `types`, `keyset_page`, `tenant_cursor`, `runtime_limit`, `lease_vocab`, `concept_id`, `evidence_class`, `modality`, `durable_unit`, `durability_class`, `delta`, `transition_refused`, `test_support`.

The 50 modules below are still in the crate at head and are the debt: the target is 0, each leaves in the row that owns its destination crate, and a module that is in neither list fails `CRATE_TYPES_MODULE_UNPINNED`.

`access_request_machine`, `archimate_exchange`, `capability_machine`, `change_request_machine`, `claim_machine`, `clock`, `code_explanation`, `code_map`, `contradiction_machine`, `deployment_profile`, `design_read`, `durable_unit_machine`, `edit_machine`, `finance_forecast`, `gap_machine`, `gap_topic_machine`, `geo_task_machine`, `glossary_term_machine`, `harness_session`, `ingest_lanes`, `ingest_machine`, `ingest_materialize`, `ingest_throughput`, `knowledge_bundle`, `materialization_status_machine`, `node_body`, `numeric_kernel`, `ontology_base`, `ontology_proposal_machine`, `participant_refusals`, `policy_document`, `process_exchange`, `process_import`, `profile_grant_machine`, `projection_read`, `proof`, `quality_rule_machine`, `reservation_machine`, `retrieval`, `retrieval_round`, `row_change`, `run_trace_export`, `semantic_enrichment`, `shape_report`, `spec_report`, `tenant_identity`, `throughput_machine`, `unified_row`, `usage_limits`, `viewport`

## G. Overlap groups (R085.12)

| Group | Crates | Question the report answers |
|---|---|---|
| 1 | `medulla-persistence-records`, `medulla-persistence-catalog-ledgers` | both hold connector-pack and decision records |
| 2 | `medulla-store`, `medulla-storage`, `medulla-direct-state` | physical state |
| 3 | `medulla-observe`, `medulla-server-obs`, `medulla-kernel` metrics | observability |
| 4 | `medulla-semantic-index`, `medulla-semantic-index-service`, `medulla-ann-codes` | one semantic index |
| 5 | `medulla-persistence-ops`, `medulla-persistence-shardops` | both hold shard migration, resharding and backup |

## I. Crates added by other specs

| Crate | Row | Layer | Notes |
|---|---|---|---|
| `medulla-infer` | MEDULLA-MODEL-SERVING-R001 | `engine` | new; the handler glue stays in `medulla-handler-compute` (handler layer) |

The `ort =2.0.0-rc.15` pin that `medulla-tts-piper` carries moves to `medulla-infer` in the same change that deletes `medulla-tts-piper` (R085.7), so the pin always has a manifest; the `model-inference-device` feature of `medulla-infer` is the only feature that links `ort`. `medulla-infer` is reachable through `--all-features` of the root package, which `crate-reachability` (R085.7) includes, so it is counted as reachable.

## Provider and consumer

Provider: medulla MEDULLA-CONTRACT-R085
Consumer: medulla MEDULLA-CONTRACT-R085.4

## Wire shape

None. The checks read files; no served method, request field or serde name changes with a crate.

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
| `DEV_EDGE_POINTS_UP` | R085.14 | `scripts/check_crate_graph.py` |
| `CRATE_EMPTY` | R085.6 | `tools/xtask/src/crate_size_budget.rs` |
| `CRATE_UNREACHABLE` | R085.7 | `tools/xtask/src/crate_reachability.rs` |
| `WORKSPACE_HACK_REPORT_MISSING` | R085.8 | `tools/xtask/src/workspace_hack.rs` |
| `THIRD_PARTY_PATCH_UNDOCUMENTED` | R085.10 | `scripts/third_party_sources.py` |
| `FACADE_HOLDS_LOGIC` | R085.11 | `scripts/check_crate_graph.py` |
| `CRATE_BOUNDARY_UNSTATED` | R085.12 | `scripts/crate_overlap_report.py` |
| `CRATE_TYPES_MODULE_UNPINNED` | R085.13 | `tools/xtask/src/crate_names.rs` |

## Authoritative types

The `cargo_layers` table of `pyproject.toml` is the one layer model, with eleven layers in this order: `contract`, `kernels`, `storage`, `graph-core`, `engine`, `service`, `handlers`, `server`, `adapters`, `tests`, `tools`. An edge points to the same layer or an earlier one. The first doc line of every crate is `//! Layer: <name>.`.

## Test vectors

| Case | Input | Result |
|---|---|---|
| name | a crate named with the token `base` | `CRATE_NAME_VAGUE` |
| layer line | `//! Layer: engine.` in a crate of `storage` | `CRATE_LAYER_HEADER_MISMATCH` |
| empty crate | a `lib.rs` of attributes and comments | `CRATE_EMPTY` |
| test crate | `medulla-table-store-tests` in the layer `engine` | `CRATE_TEST_LAYER` |
| dev edge | `medulla-kvcache` (storage) dev-depends on `medulla-graph-core` (graph-core) | `DEV_EDGE_POINTS_UP` until its tests move to `medulla-kvcache-tests` |
