//! medulla-types — the wire protocol + graph data model. Bottom of the engine crate
//! DAG. The shared contract surface (`contract/`, `transition_refused`,
//! `run_metrics`, `refusal_code`, `modality`, the `*_fixtures` modules and the
//! other small shared DTOs) lives in `medulla-types-contract`; this crate keeps
//! the domain-specific machine/DTOs and relies on `medulla-types-contract` for
//! them. Everything else (`medulla-core`, `medulla-compute`, `medulla-server`,
//! the `medulla` facade) depends on it, never the reverse.
//!
//! Domain wire types live in their slices: finance DTOs in `medulla-finance-types`,
//! ingestion records in `medulla-ingestion-types`, the access-control vocabulary
//! (`AgentRole`/`AgentIdentity`) in `medulla-identity-types`.

pub mod knowledge_bundle;
pub mod row_change;
// MEDULLA-DECISION-ENGINE-R656.1 — the assistant profile and document-set wire model.
pub mod semantic_enrichment;
// MEDULLA-FINANCE-PRIMITIVES-R002.2.5 — served numeric kernel evaluation wire types.
pub mod numeric_kernel;
// MEDULLA-ORCH-VOCAB-R820 — the assistant-profile grant machine (state definition and
// transition — the shared machine contract itself now lives in `medulla-types-contract`).
pub mod profile_grant_machine;
pub mod reservation_machine;
// MEDULLA-INCREMENTAL-VIEWS-R016.1 — the materialization status as one explicit state machine.
pub mod edit_machine;
pub mod gap_machine;
pub mod materialization_status_machine;
// MEDULLA-DATAPLAT-VOCAB-R009 — the data-platform lifecycles as explicit state machines.
pub mod access_request_machine;
pub mod change_request_machine;
pub mod clock;
pub mod durable_unit_machine;
pub mod glossary_term_machine;
pub mod ontology_proposal_machine;
pub mod tenant_identity;
pub mod transition_refused;
// MEDULLA-FEDERATED-QUERY-R005.700 — graph integrity shapes and their report.
pub mod shape_report;
// MEDULLA-INGEST-WORKER-R002.1/.2 — induced ontology proposals and admission scores.
pub mod ontology_base;
// MEDULLA-INGEST-WORKER-R604.1 — ingest lanes, queue classes and lane metrics.
pub mod ingest_lanes;
pub mod ingest_materialize;
pub mod participant;
// MEDULLA-MEDIA-VOCAB-R650.3 — the media derivation feature value.
pub mod media_derivation;
// MEDULLA-MEDIA-VOCAB-R001.102.1 — bookmark semantic search and relations wire types.
pub mod bookmark_query;
pub mod code_explanation;
pub mod design_read;
// MEDULLA-MEDIA-VOCAB-R002.5.5 — paper ingest refusals and the per-batch paper report.
pub mod paper_ingest;
// MEDULLA-FEDERATED-QUERY-R039.2.7 — chunk-encoding receipt and the served encoded-document types.
pub mod retrieval;
// MEDULLA-FEDERATED-QUERY-R081.101.1 — the reusable compressed document state.
pub mod retrieval_round;
// MEDULLA-FEDERATED-QUERY-R081.103.1 — viewport query wire types.
pub mod evidence_class;
pub mod unified_row;
pub mod viewport;
// MEDULLA-INCREMENTAL-VIEWS-R002.1 — the signed-row Z-set delta of incremental views.
pub mod delta;
// MEDULLA-DURABLE-KERNEL-R038 — the declared durability class (ephemeral/async/sync)
// a KV namespace or table carries. Pure serde, no dep.
pub mod deployment_profile;
pub mod durability_class;

// MEDULLA-DURABLE-KERNEL-R094.1 — hierarchical concept-ID grammar and path claims.
pub mod concept_id;

pub mod msgpack;
// X10 — the operator view of one owner's mutation outbox: standing, dead
// letters and bounded re-delivery.
pub mod lease_vocab;
// MEDULLA-FINANCE-PRIMITIVES-R902 — probabilistic forecast samples, never a kernel input.
pub mod finance_forecast;
pub mod types;
// The opaque tenant-bound keyset cursor shared by every paged read
// (`AgentComponent.Search`, `ListWorkItems`).
pub mod tenant_cursor;
// The three-bound keyset page shared by the tenant-bound native listings.
pub mod keyset_page;
pub mod projection_read;

// MutationBatch v1 replaces the (version_scope, source_graph_version) pair with the
// closed `CommittedVersion` enum, so a scope without its matching version is no longer
// representable. `MutationVersionScope` and `NON_GRAPH_SOURCE_VERSION` are therefore
// not re-exported: they have no v1 meaning, and keeping an alias would be exactly the
// compatibility seam RF-ADR-001 forbids.
// MEDULLA-ORCH-VOCAB-R009.700 — a durable run unit mirrored as a run-trace node.
pub mod durable_unit;
// MEDULLA-REPO-INGEST-R002.100: independent ingest readback receipt.
pub mod code_map;
// MEDULLA-ORCH-VOCAB-R009.101.1: the harness session index records.
pub mod harness_session;
// MEDULLA-ORCH-VOCAB-R012.8: the policy binding and review records.
pub mod policy_document;
// MEDULLA-SDLC-R014.13: the spec intelligence report.
pub mod spec_report;
// MEDULLA-SRC-AUTH-R801: the reviewed policy source binding records.
pub mod ingest_throughput;
// MEDULLA-INGEST-WORKER-R911.3: the ingest stage machine.
pub mod ingest_machine;
// MEDULLA-INGEST-WORKER-R911.4: the throughput window trust machine.
pub mod throughput_machine;
// MEDULLA-CQ-ORCH-R701.1: canonical workflow records of every process source.
pub mod process_import;
// MEDULLA-CQ-ORCH-R702.1: process document records (BPMN 2.0, DMN 1.3).
pub mod process_exchange;
pub mod run_trace_export;
// MEDULLA-ORCH-VOCAB-R820.1: the run metrics read (cost, tokens and solved count per run trace group).
pub mod run_metrics;
pub mod usage_limits;
// MEDULLA-INGEST-WORKER-R003.21: the node body read (the stored body text of one node at a revision).
pub mod node_body;
// MEDULLA-CQ-ORCH-R705.2: architecture exchange records (ArchiMate Open Exchange Format).
pub mod archimate_exchange;
// MEDULLA-FEDERATED-QUERY-R738.1 — the capability matrix entry status (planned until its backend lands, then shipped) as an explicit state machine.
pub mod capability_machine;
// MEDULLA-FEDERATED-QUERY-R738.3 — the lifecycle of a research claim as an explicit state machine.
pub mod claim_machine;
// MEDULLA-FEDERATED-QUERY-R738.5 — the status of a tracked contradiction: open, proposed, resolved in that order only as an explicit state machine.
pub mod contradiction_machine;
// MEDULLA-FEDERATED-QUERY-R738.7 — the status of a failure-pattern gap topic as an explicit state machine.
pub mod gap_topic_machine;
pub mod quality_rule_machine;
// MEDULLA-FEDERATED-QUERY-R738.8 — the lifecycle status of a geolocated task as an explicit state machine.
pub mod geo_task_machine;
