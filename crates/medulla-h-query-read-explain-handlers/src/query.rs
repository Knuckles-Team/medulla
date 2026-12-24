//! Governed query handler. Owns BOTH query methods (one module per domain, per
//! the dispatch conventions — `Sql` + `CypherQuery` are the one `// ── Query ──`
//! protocol section):
//!   * `Method::Sql` (CONCEPT:MEDULLA-KG.query.read-only-sql-query, feature `query`) — `SELECT … FROM nodes …`
//!     over ONE graph via DataFusion (medulla-query::exec_sql).
//!   * `Method::CypherQuery` (CONCEPT:MEDULLA-KG.query.dep-free-behind, feature `cypher`) — `MATCH … RETURN
//!     …` over ONE graph, DEP-FREE (medulla-query::exec_cypher; label index / VF2 / BFS,
//!     no DataFusion). This is the lean-Pi query path.
//!
//! SQL and Cypher reads use detached, policy-filtered snapshots. Query-language
//! writes are staged and committed by the centralized MutationBatch boundary.
//! Cypher's explicit wire mode is verified against the native parser before
//! admission, authorization, or persistence selection.
//!
//! Off-lock execution: take the owned `analysis_snapshot()` (a GraphView that
//! shares property bytes by Arc) under a brief read lock, then run on the blocking
//! pool via `compute_off_lock` — the VF2/algorithm idiom, so no query work runs on
//! a reactor worker or under the graph lock.
//!
//! Each arm is gated on ITS feature and returns `Err(method)` when its feature is
//! off, so a method whose feature is absent falls through to the graph_ops
//! "not available in this build" catch-all (never a panic, never a mis-route).
#![allow(clippy::result_large_err)]
// MEDULLA-CONTRACT-R076.3 (row-24 missing-import merge): the routed root's use
// block. GraphReadAuthority lives in medulla-server-api-knob-config::carrier
// since the row-19 split.
use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_graph_core::graph::GraphCore;
#[cfg(feature = "graphql")]
use medulla_graphql::parser::{Field, GqlValue};
use medulla_protocol_types::protocol::Method;
#[cfg(any(feature = "query", feature = "cypher", feature = "graphql"))]
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
#[cfg(feature = "result-cache")]
use medulla_query_cache::result_cache::ResultCache;
use medulla_server_api::compute::compute_off_lock;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
#[cfg(feature = "federation")]
use medulla_server_ops::api::query_txn::foreign_catalog::bound_registry;
#[cfg(feature = "query")]
use medulla_server_ops::api::query_txn::query_support::bind_sql_text_embedder;
use medulla_server_ops::api::query_txn::query_support::overlay_write_set;
#[cfg(all(feature = "query", feature = "tsdb"))]
use medulla_server_ops::api::query_txn::query_support::plan_needs_tsdb;
use medulla_server_ops::api::query_txn::query_support::uql_text_embedder;
#[cfg(feature = "tsdb")]
use medulla_server_ops::api::query_txn::query_support::TsdbLegBind;
use medulla_server_ops::api::query_txn::query_support::{execute_ranked, execute_rows};

#[cfg(any(feature = "query", feature = "cypher", feature = "graphql"))]
use medulla_protocol_types::result_contract::query as query_results;
use medulla_protocol_types_result_contract::result_contract::encoding;
use medulla_protocol_types_result_contract::result_contract::Dynamic;
#[cfg(feature = "query")]
use medulla_protocol_types_result_contract::result_contract::EncodeRef;
use medulla_protocol_types_result_contract::result_contract::MethodResult;
pub type UqlParams = std::collections::BTreeMap<String, medulla_query_types::wire::UqlParam>;
pub fn msgpack_bytes<T: serde::Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, String> {
    rmp_serde::to_vec_named(value)
        .map_err(|error| format!("INTERNAL: result serialization failed: {error}"))
}
pub fn bind_served_statement(
    req_id: u64,
    text: &str,
    params: &UqlParams,
    now_secs: f64,
) -> Result<(medulla_uql::Statement, medulla_query_types::wire::Plan), Response> {
    let statement = medulla_uql::parse_statement_at(text, params, now_secs).map_err(|error| {
        Response::err(req_id, format!("{}: {}", error.code, error.render(text)))
    })?;
    let binding = medulla_plan_uql::uql::serve::binding_plan(&statement);
    Ok((statement, binding))
}
#[cfg(all(feature = "query", feature = "result-cache"))]
pub fn cached_served_response<M>(
    req_id: u64,
    core: &GraphCore,
    tenant: &str,
    key: &Option<(u128, Option<medulla_query_cache::dep_scope::DepSet>)>,
) -> Option<Response>
where
    M: MethodResult<Encoding = encoding::Raw>,
{
    key.as_ref()
        .and_then(|(hash, dep)| cached_payload(core, tenant, *hash, dep))
        .map(|bytes| Response::ok(req_id, ResultPayload::of_cache_hit::<M>(bytes)))
}
pub fn typed_sql_response(
    req_id: u64,
    typed: medulla_sql_lang::sql::typed_result::TypedQueryResult,
    warnings: Vec<String>,
) -> Response {
    match typed.rows.iter().map(msgpack_bytes).collect() {
        Ok(rows) => dynamic_response::<query_results::Sql, _>(
            req_id,
            &medulla_protocol_types_result_contract::support_01::QueryResult {
                columns: typed.columns.iter().map(|c| c.name.clone()).collect(),
                rows,
                warnings,
            },
        ),
        Err(error) => Response::err(req_id, error),
    }
}
pub fn result_response<M>(req_id: u64, body: &M::Body) -> Response
where
    M: MethodResult,
    M::Encoding: EncodeRef<M::Body>,
{
    Response::ok(req_id, ResultPayload::of_ref::<M>(body))
}
pub fn dynamic_response<M, T>(req_id: u64, body: &T) -> Response
where
    M: MethodResult<Body = Dynamic, Encoding = encoding::Raw>,
    T: serde::Serialize + ?Sized,
{
    Response::ok(req_id, ResultPayload::of_dynamic::<M, T>(body))
}
// The shared query-handler foundation (MEDULLA-CONTRACT-R077.3): the moved partition
// and the origin both consume these, and the origin sits above this crate, so the
// foundation lives here.
#[cfg(any(feature = "query", feature = "cypher", feature = "graphql"))]
pub mod base;
#[cfg(any(feature = "query", feature = "cypher", feature = "graphql"))]
pub use base::*;
pub mod sql_read;
pub use sql_read::*;
#[cfg(feature = "query")]
pub mod statement_policies;
#[cfg(feature = "query")]
pub use statement_policies::*;
pub mod sql_write;
pub use sql_write::*;
pub mod explain_wire_a;
pub use explain_wire_a::*;
#[cfg(feature = "federation")]
pub mod foreign_leg;
#[cfg(feature = "query")]
pub mod sql_nearest;
// The served-read planning machinery moved down with the read path it serves
// (MEDULLA-CONTRACT-R077.3): sql_read and the explain handlers consume it, and
// planning itself consumes the moved read/write foundation above.
pub mod planning;
pub use planning::*;
#[cfg(feature = "query")]
pub mod asset_usage;
#[cfg(feature = "query")]
pub use asset_usage::*;
pub mod overlay;
pub use overlay::*;
pub mod sql_dispatch;
#[cfg(feature = "federation")]
pub use foreign_leg::*;
pub use sql_dispatch::*;

#[cfg(feature = "query")]
pub mod code_map;
#[cfg(feature = "query")]
pub mod column_lineage;
#[cfg(feature = "query")]
pub mod corpus_retrieve;
#[cfg(feature = "query")]
pub mod run_metrics;
#[cfg(feature = "query")]
pub mod run_trace_export;
#[cfg(feature = "query")]
pub mod schema_projections;
#[cfg(all(feature = "query", feature = "federation", feature = "rdf"))]
pub mod source_coverage;
#[cfg(feature = "query")]
pub mod standards;
#[cfg(all(feature = "query", feature = "federation-sql"))]
pub use column_lineage::derive_lineage;
#[cfg(feature = "query")]
pub use column_lineage::handle_column_lineage;
#[cfg(feature = "query")]
pub mod document_encoding;
#[cfg(feature = "query")]
pub mod projection;
#[cfg(feature = "query")]
pub use corpus_retrieve::handle_corpus_retrieve;
#[cfg(feature = "query")]
pub use schema_projections::handle_schema_projections;
#[cfg(all(feature = "query", feature = "federation", feature = "rdf"))]
pub use source_coverage::handle_source_coverage;
#[cfg(feature = "query")]
pub use standards::handle_standards_drift;
pub mod explain_handlers;
pub use explain_handlers::*;

#[cfg(feature = "graphql")]
pub mod graphql;
#[cfg(feature = "graphql")]
pub use graphql::*;
#[cfg(feature = "query")]
pub mod segment_filter;
#[cfg(feature = "query")]
pub use segment_filter::*;
#[cfg(all(feature = "query", feature = "result-cache"))]
pub mod foreign_watermarks;
#[cfg(all(feature = "query", feature = "result-cache"))]
pub use foreign_watermarks::*;
#[cfg(any(
    feature = "epistemic-tms",
    feature = "evidence-graph",
    feature = "epistemic-causal"
))]
pub mod explain_wire_b;
#[cfg(any(
    feature = "epistemic-tms",
    feature = "evidence-graph",
    feature = "epistemic-causal"
))]
pub use explain_wire_b::*;
pub mod sql_catalog;
#[cfg(feature = "query")]
pub mod sql_matview;
pub use sql_catalog::*;
#[cfg(feature = "query")]
pub mod entity_link;
