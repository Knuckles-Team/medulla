//! The integration tests of `medulla-rdf-update` in one binary.

#[path = "graph_media_types.rs"]
mod graph_media_types;
#[path = "icv_enforce_eg300.rs"]
mod icv_enforce_eg300;
#[path = "icv_graph_management.rs"]
mod icv_graph_management;
#[path = "object_model_extract.rs"]
mod object_model_extract;
#[path = "sparql_update.rs"]
mod sparql_update;
#[path = "sparql_update_visible_to_reasoning.rs"]
mod sparql_update_visible_to_reasoning;
