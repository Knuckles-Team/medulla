//! Layer: contract.
//! medulla-catalog-source-types: Connector pack, schema, catalog, source ingestion, lineage and release record types.
//!
//! Budget: 15,000 lines of Rust. Specs that land here: typed-packs-and-catalog (types), ingest-worker (types).

// MEDULLA-TYPED-PACKS-R110.2 — open metadata record model: instance header,
// classifications and relationships. Pure serde.
pub mod open_metadata;
// MEDULLA-UNIFIED-DATA-PLANE-R702 and R763.1 — dataset and column lineage.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod lineage;
// MEDULLA-UNIFIED-DATA-PLANE-R038.1 — typed metadata contract and acceleration
// policy, refusing a hot-subset predicate declared without source copy
// capability and falling a missing freshness watermark back to a live
// read. Pure data; real discovery, the copy pipeline, and EXPLAIN's
// per-fragment reporting are later children.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod metadata_acceleration;
// MEDULLA-DECISION-ENGINE-R167.1/.2 — the consumer-declared contract of a skill, tool or
// prompt and its additive-only comparison, shared by the decision family and skill admission.
pub mod consumer_contract;
// MEDULLA-TYPED-PACKS-R100.101 — the pure skill admission rule over consumer contracts.
pub mod skill_admission;
pub mod skill_edit;
// MEDULLA-UNIFIED-DATA-PLANE-R031.1 — typed consolidation-isolation admission:
// per-application quota and upgrade-coupling policy, with the empty-identity
// and all-zero-quota refusal. Pure data; real fault isolation and quota
// metering are later children.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod consolidation_isolation;
// MEDULLA-TYPED-PACKS-R802.1/R805.1 — governance record models: stewardship and
// data products. Pure data and field validation; served wiring lands in later children.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod data_product;
// MEDULLA-UNIFIED-DATA-PLANE-R022.1 — typed per-dialect conformance report entry
// and deviation shape, refusing an auto-suppressed (unreviewed) deviation.
// Pure data; running the containerized matrix is a later child.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod dialect_conformance;
// MEDULLA-UNIFIED-DATA-PLANE-R040.1/.2 — per-modality embedding promotion gate.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod embedding_promotion;
// MEDULLA-ENGINE-PARITY-R020.1 — relational engine capability report.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod engine_capabilities;
// MEDULLA-UNIFIED-DATA-PLANE-R030.1 — typed cross-application entity-link
// proposal, refusing an owl:sameAs assertion before approval or for a
// non-Match classification. Pure data; blocking, field-similarity scoring
// and the real Fellegi-Sunter model are later children.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod entity_link_proposal;
// MEDULLA-DURABLE-KERNEL-R878 — the served completion barrier's resource names and answer.
pub mod await_watermark;
// MEDULLA-UNIFIED-DATA-PLANE-R023.1 — typed shared CloudNativePG/MariaDB cluster
// group and per-application role-set shape, refusing a Postgres group
// without logical wal_level and an aliased application role. Pure data;
// operator wiring, PITR scheduling and the restore drill are later children.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod shared_db_platform;
// MEDULLA-TYPED-PACKS-R801.1 — business glossary term model (SKOS projection).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod glossary;
// MEDULLA-UNIFIED-DATA-PLANE-R026.1 — typed Gramps native-hosting pilot phase
// gate (P0-P5), refusing a wrong or unreviewed exit artifact and skipping
// ahead of an un-exited earlier phase. Pure data; running each phase is a
// later child.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod gramps_pilot_phase;
// CONCEPT:MEDULLA-KG.compute.uncertainty-values — probabilistic / uncertainty VALUE (distribution-valued
// properties). A stored value at the bottom of the DAG, NOT a wire `Op`.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod distribution;
// MEDULLA-UNIFIED-DATA-PLANE-R032.1 — typed Immich connector pilot phase gate
// (I0-I6), refusing a wrong or unreviewed exit artifact and skipping ahead
// of an un-exited earlier phase. Pure data; running each phase is a later
// child.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod immich_pilot_phase;
// MEDULLA-UNIFIED-DATA-PLANE-R003 — the typed, hashed attached-source catalog graph
// (tables/columns) and its ambiguous-table refusal.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod attached_catalog;
// MEDULLA-UNIFIED-DATA-PLANE-R014.2.3 -- the catalog probe state machine.
pub mod probe_machine;

// MEDULLA-UNIFIED-DATA-PLANE-R761.1 — column profile record.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod profile;
// MEDULLA-UNIFIED-DATA-PLANE-R762.1 — quality rules and scores.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod quality;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod stewardship;
// MEDULLA-UNIFIED-DATA-PLANE-R038.6.1 — read-only property-graph view over mappings.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod ontology_diff;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod virtual_graph_view;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod web_source;
// MEDULLA-TYPED-PACKS-R651.1 — append-only ontology edit chain records.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod ontology_edit;
// MEDULLA-CQ-ORCH-R010.1 — pure data model for graph-derived architecture views.
pub mod architecture_view;
// MEDULLA-UNIFIED-DATA-PLANE-R764.1/.2 — asset usage and catalog search hits.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod asset_usage;
pub mod catalog_relevance;
