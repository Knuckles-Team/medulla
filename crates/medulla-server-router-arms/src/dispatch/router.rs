use crate::dispatch::*;
use medulla_server_api::handlers::{DispatchCtx, DispatchHeader};
use medulla_server_graph::dispatch::change_envelope::dispatch_change_envelopes;
use medulla_server_graph::dispatch::graph_pipeline::dispatch_graph_op;
use medulla_server_router_arms_request_boundary::dispatch::request_boundary::{
    append_native_capacity_ops, append_native_resource_ops, append_native_work_item_ops,
    dispatch_boxed,
};

#[cfg(all(feature = "ann-redb", feature = "query"))]
pub mod bookmark;
pub mod branch_merge;
pub mod branch_write;
pub mod catalog_emit;
pub mod channels;
pub mod data_plane_arms;
pub mod git_refs_list;
pub mod incident;
pub mod knowledge_bundle;
pub mod lifecycle;
pub mod list_path_grants;
pub mod memory_events;
pub mod quality;
pub mod read_blame;
// The sdlc and read-path-history handlers moved down to the request-boundary
// partition (MEDULLA-CONTRACT-R077.3); the arms' own read-path arms resolve them
// through these private imports, and external callers name the boundary crate
// directly (MEDULLA-SDLC-R021.8).
use medulla_server_router_arms_request_boundary::dispatch::router::read_path_history;
pub mod record_reads;
pub mod schema_drift;
use medulla_server_router_arms_request_boundary::dispatch::router::sdlc;
pub mod service_control;
pub mod source_bisect;
pub mod submit_symbol_edit;

#[cfg(feature = "security")]
pub use lifecycle::apply_rbac_admin;
#[cfg(feature = "redb")]
pub use lifecycle::mark_graph_ready;
pub use lifecycle::{create_graph, GraphLifecycleRequest};
pub use lifecycle::{delete_graph, dispatch_get_identity, index_kind_label, index_validity_label};
