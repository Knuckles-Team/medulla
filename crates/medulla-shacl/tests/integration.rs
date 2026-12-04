//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "compiled_shapes.rs"]
mod compiled_shapes;
#[path = "connector_pack_shapes.rs"]
mod connector_pack_shapes;
#[path = "core.rs"]
mod core;
#[path = "data_platform_vocab.rs"]
mod data_platform_vocab;
#[path = "icv.rs"]
mod icv;
#[path = "source_authority_shapes.rs"]
mod source_authority_shapes;
#[path = "sparql_property_paths.rs"]
mod sparql_property_paths;
#[path = "swarm_topology_shapes.rs"]
mod swarm_topology_shapes;
#[path = "w3c_sparql_closed.rs"]
mod w3c_sparql_closed;
