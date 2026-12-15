//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

// Helpers shared by several modules below: each file is declared once, here.
mod common;

#[path = "architecture_exchange.rs"]
mod architecture_exchange;
#[path = "commercial_declarations.rs"]
mod commercial_declarations;
#[path = "connector_competency.rs"]
mod connector_competency;
#[path = "connector_competency_c1.rs"]
mod connector_competency_c1;
#[path = "connector_competency_caddy.rs"]
mod connector_competency_caddy;
#[path = "connector_competency_camunda.rs"]
mod connector_competency_camunda;
#[path = "connector_competency_p12.rs"]
mod connector_competency_p12;
#[path = "connector_competency_vocab.rs"]
mod connector_competency_vocab;
#[path = "connector_parent_classes.rs"]
mod connector_parent_classes;
#[path = "domain_modules_classes.rs"]
mod domain_modules_classes;
#[path = "geosparql.rs"]
mod geosparql;
#[path = "graph_media_types.rs"]
mod graph_media_types;
#[path = "icv_eg146.rs"]
mod icv_eg146;
#[path = "icv_enforce_eg300.rs"]
mod icv_enforce_eg300;
#[path = "icv_graph_management.rs"]
mod icv_graph_management;
#[path = "infrastructure_host_limits.rs"]
mod infrastructure_host_limits;
#[path = "link_keys_census.rs"]
mod link_keys_census;
#[path = "link_keys_declarations.rs"]
mod link_keys_declarations;
#[path = "machine_competency.rs"]
mod machine_competency;
#[path = "media_vocab_cross_source.rs"]
mod media_vocab_cross_source;
#[path = "media_vocab_shapes.rs"]
mod media_vocab_shapes;
#[path = "metadata_catalog_classes.rs"]
mod metadata_catalog_classes;
#[path = "object_model_extract.rs"]
mod object_model_extract;
#[path = "open_metadata.rs"]
mod open_metadata;
#[path = "orchestration_competency.rs"]
mod orchestration_competency;
#[path = "orchestration_competency_r0061.rs"]
mod orchestration_competency_r0061;
#[path = "orchestration_competency_r0071.rs"]
mod orchestration_competency_r0071;
#[path = "orchestration_vocabulary.rs"]
mod orchestration_vocabulary;
#[path = "process_sync.rs"]
mod process_sync;
#[path = "process_vocabulary.rs"]
mod process_vocabulary;
#[path = "scale_inventory_classes.rs"]
mod scale_inventory_classes;
#[path = "service_operations_classes.rs"]
mod service_operations_classes;
#[path = "source_authority_fixture.rs"]
mod source_authority_fixture;
#[path = "source_sync.rs"]
mod source_sync;
#[path = "sparql_builtin_conformance.rs"]
mod sparql_builtin_conformance;
#[path = "sparql_update.rs"]
mod sparql_update;
#[path = "sparql_update_visible_to_reasoning.rs"]
mod sparql_update_visible_to_reasoning;
#[path = "state_machine_vocabulary.rs"]
mod state_machine_vocabulary;
#[path = "supply_chain_declarations.rs"]
mod supply_chain_declarations;
#[path = "supply_chain_reasoning.rs"]
mod supply_chain_reasoning;
#[path = "virtual_graph_authority.rs"]
mod virtual_graph_authority;
#[path = "xsrc_supply_chain_acceptance.rs"]
mod xsrc_supply_chain_acceptance;
#[path = "xsrc_supply_chain_query.rs"]
mod xsrc_supply_chain_query;
