//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "engine_scope_catalog.rs"]
mod engine_scope_catalog;
#[path = "knob_config.rs"]
mod knob_config;
#[path = "no_graph_name_parsing.rs"]
mod no_graph_name_parsing;
#[path = "no_service_actor_minting.rs"]
mod no_service_actor_minting;
#[path = "server_context.rs"]
mod server_context;
#[path = "walkthrough_reader_seams.rs"]
mod walkthrough_reader_seams;
