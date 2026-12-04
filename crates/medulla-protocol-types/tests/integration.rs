//! The one integration-test binary of this package: every former test target is a module,
//! so rustc and the linker run once instead of once per file (MEDULLA-CONTRACT-R074).

#[path = "capacity_lease_wire_vectors.rs"]
mod capacity_lease_wire_vectors;
#[path = "cypher_view_vector.rs"]
mod cypher_view_vector;
#[path = "process_wire_vectors.rs"]
mod process_wire_vectors;
