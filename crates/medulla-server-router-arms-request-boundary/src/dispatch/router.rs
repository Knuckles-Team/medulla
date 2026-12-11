// MEDULLA-CONTRACT-R076.3 (row-36 missing-import merge): the routed root's use
// block. The lifecycle re-exports the routed text carried are NOT merged: the
// lifecycle module stayed in medulla-server-router-arms and this crate references
// none of its names.
#[cfg(feature = "cost")]
use super::request_boundary::dispatch_resource_stats;
use super::request_boundary::{
    append_native_capacity_ops, append_native_resource_ops, append_native_work_item_ops,
    dispatch_boxed,
};
use crate::dispatch::*;
use medulla_server_api::handlers::{DispatchCtx, DispatchHeader};
use medulla_server_graph::dispatch::change_envelope::dispatch_change_envelopes;
use medulla_server_graph::dispatch::graph_pipeline::dispatch_graph_op;
use medulla_server_graph_request_boundary::dispatch::request_boundary::screen::decode_screen_observation;
#[cfg(feature = "ast")]
use medulla_server_graph_request_boundary::{
    dispatch::request_boundary::preflight::ast_input_limits,
    dispatch::request_boundary::preflight::decode_ast_files,
    dispatch::request_boundary::preflight::validate_ast_logical_path,
};
#[cfg(all(feature = "ann-redb", feature = "query"))]
pub mod bookmark_binding;
#[cfg(all(feature = "redb", feature = "blob", feature = "ast"))]
pub mod changeset_index;
pub mod git_export_pack;
#[cfg(all(feature = "ann-redb", feature = "query"))]
pub mod graph_source;
pub mod import_git_history;
pub mod memory_change;
pub mod read_path_history;
pub mod read_tree;
pub mod resource_cost;
pub mod revert_changeset;
pub mod sdlc;
pub mod set_path_grant;
#[cfg(feature = "security")]
pub mod share;
pub mod source_ingest;
pub mod submit_changeset;
pub mod telemetry;
