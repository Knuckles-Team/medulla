//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

// Helpers shared by several modules below: each file is declared once, here.
mod sdd_pack_support;

#[path = "action_provenance.rs"]
mod action_provenance;
#[path = "architecture_exchange.rs"]
mod architecture_exchange;
#[path = "architecture_view.rs"]
mod architecture_view;
#[path = "business_ops_vocab.rs"]
mod business_ops_vocab;
#[path = "commercial_vocabulary.rs"]
mod commercial_vocabulary;
#[path = "connector_auto_onboard.rs"]
mod connector_auto_onboard;
#[path = "connector_competency_c4_abstentions.rs"]
mod connector_competency_c4_abstentions;
#[path = "connector_competency_ontology_terms.rs"]
mod connector_competency_ontology_terms;
#[path = "connector_competency_r068_infrastructure.rs"]
mod connector_competency_r068_infrastructure;
#[path = "connector_competency_r069.rs"]
mod connector_competency_r069;
#[path = "connector_competency_r069_lifecycle.rs"]
mod connector_competency_r069_lifecycle;
#[path = "connector_pack_competency.rs"]
mod connector_pack_competency;
#[path = "connector_pack_vocabulary.rs"]
mod connector_pack_vocabulary;
#[path = "dashboard_asset.rs"]
mod dashboard_asset;
#[path = "data_platform_vocab.rs"]
mod data_platform_vocab;
#[path = "data_product.rs"]
mod data_product;
#[path = "defect_intake.rs"]
mod defect_intake;
#[path = "delivery_vocab.rs"]
mod delivery_vocab;
#[path = "dependency_scoped_cache.rs"]
mod dependency_scoped_cache;
#[path = "dependency_scoped_edges.rs"]
mod dependency_scoped_edges;
#[path = "dmn_shapes.rs"]
mod dmn_shapes;
#[path = "ecosystem_dependency.rs"]
mod ecosystem_dependency;
#[path = "edge_supersession.rs"]
mod edge_supersession;
#[path = "formalizes_edge.rs"]
mod formalizes_edge;
#[path = "glossary.rs"]
mod glossary;
#[path = "harness_shapes.rs"]
mod harness_shapes;
#[path = "infrastructure_vocabulary.rs"]
mod infrastructure_vocabulary;
#[path = "jesus_christ_bible_vocab.rs"]
mod jesus_christ_bible_vocab;
#[path = "lifecycle_derive.rs"]
mod lifecycle_derive;
#[path = "lifecycle_trace.rs"]
mod lifecycle_trace;
#[path = "lifecycle_vocab.rs"]
mod lifecycle_vocab;
#[path = "machine_vocab.rs"]
mod machine_vocab;
#[path = "media_vocab_a.rs"]
mod media_vocab_a;
#[path = "media_vocab_b.rs"]
mod media_vocab_b;
#[path = "meeting_transcript.rs"]
mod meeting_transcript;
#[path = "nutrition_pack.rs"]
mod nutrition_pack;
#[path = "object_model.rs"]
mod object_model;
#[path = "ontology_edits.rs"]
mod ontology_edits;
#[path = "ontology_explanation_design.rs"]
mod ontology_explanation_design;
#[path = "ontology_knowledge_factory.rs"]
mod ontology_knowledge_factory;
#[path = "ontology_module_metadata.rs"]
mod ontology_module_metadata;
#[path = "ontology_modules_extend_core.rs"]
mod ontology_modules_extend_core;
#[path = "participant_shape.rs"]
mod participant_shape;
#[path = "placement_shapes.rs"]
mod placement_shapes;
#[path = "process_compile.rs"]
mod process_compile;
#[path = "process_equivalence_commute.rs"]
mod process_equivalence_commute;
#[path = "process_exchange.rs"]
mod process_exchange;
#[path = "process_import.rs"]
mod process_import;
#[path = "run_trace_ingest.rs"]
mod run_trace_ingest;
#[path = "sdd_row_shapes.rs"]
mod sdd_row_shapes;
#[path = "sdd_row_vocab.rs"]
mod sdd_row_vocab;
#[path = "sdd_spec_pack.rs"]
mod sdd_spec_pack;
#[path = "sensitive_detect.rs"]
mod sensitive_detect;
#[path = "source_authority_vocab.rs"]
mod source_authority_vocab;
#[path = "source_hierarchy.rs"]
mod source_hierarchy;
#[path = "spec_folder_mapping.rs"]
mod spec_folder_mapping;
#[path = "spec_status_derive.rs"]
mod spec_status_derive;
#[path = "stewardship.rs"]
mod stewardship;
#[path = "supply_chain_blocking_keys.rs"]
mod supply_chain_blocking_keys;
#[path = "supply_chain_vocab.rs"]
mod supply_chain_vocab;
#[path = "swarm_topology_shapes.rs"]
mod swarm_topology_shapes;
#[path = "team_shapes.rs"]
mod team_shapes;
