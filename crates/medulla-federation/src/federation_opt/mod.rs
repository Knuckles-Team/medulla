//! The federation optimizer (CONCEPT:MEDULLA-KG.query.query-federation, EH-563; design:
//! `plans/refactor/architecture/FEDERATION-OPTIMIZER-DESIGN.md`).
//!
//! A foreign leaf (`Op::ForeignScan`, `Op::Foreign`) no longer means "fetch the whole
//! source, then evaluate locally". The optimizer lowers it to a [`RemoteRequest`] that
//! carries only what the source can evaluate — declared by its [`SourceCapabilities`] — and
//! keeps the rest as the local residual:
//!
//!  * **bind join** — a `ForeignScan { join: true }` over a non-empty local candidate set
//!    sends the local ids as batched key lookups (AIMD-sized batches, learned fallback)
//!    instead of fetching the source; the local intersect still decides the result;
//!  * **LIMIT propagation** — a source op immediately followed by `Limit k` asks the source
//!    for `k` rows (refilling from a full fetch when de-duplication leaves fewer);
//!  * **pagination** — a paged HTTP source is read to its end (or the limit/budget), never
//!    silently truncated to page one.
//!
//! Every query runs under a [`FederationBudget`] (typed refusal, never partial rows) and
//! records a [`FragmentTrace`] per remote fragment for EXPLAIN/PROFILE. Pushed requests only
//! ever NARROW what is fetched from sources the caller's own registry resolved.
//! `MEDULLA_FEDERATION_OPT=0` restores the naive full-fetch path (the equivalence
//! oracle).
pub mod engine;
pub mod gateway;
mod http;
mod limiter;
pub mod mcp;
#[cfg(feature = "federation-sql")]
mod obda_snapshot;
pub mod plan_evolution;
mod raw;
pub mod remote;
mod run;
mod search;
mod sql;
mod strategy;
mod stream;
pub mod web;

#[cfg(test)]
mod bounds_tests;
#[cfg(test)]
mod tests;

// accel stayed a private module of the moved partition; the stay modules name
// CopyKnobs from the engine crate's federation_opt root through this module's
// private import (MEDULLA-SDLC-R021.8: no re-export second path).
use medulla_federation_engine::federation_opt::CopyKnobs;
// columns stayed a private module of the moved partition like accel; the stay
// modules resolve the federation_opt root's columns items through this private
// import (MEDULLA-SDLC-R021.8).
use medulla_federation_engine::federation_opt::{
    sql_filter_support, ColumnPlan, ColumnPredicate, Comparison, ForeignRow, ForeignRows,
    PushdownSupport,
};
// MEDULLA-CONTRACT-R076.3 (row-17 upward-ref resolution): budget, cache, session,
// snapshot, stats and trace moved down into medulla-federation-engine; the stay
// modules resolve them through these private imports and external callers name
// the engine crate directly (MEDULLA-SDLC-R021.8).
use medulla_federation_engine::federation_opt::budget::{
    BUDGET_EXCEEDED, EMBEDDING_SPACE_MISMATCH, REMOTE_SCORE_MISSING, REPLICA_LAG_EXCEEDED,
    REQUIRES_KEYS, RESULT_INCOMPLETE, SNAPSHOT_UNAVAILABLE, SOURCE_QUOTA_EXCEEDED,
    SOURCE_UNAVAILABLE, SOURCE_WRITE_FORBIDDEN,
};
use medulla_federation_engine::federation_opt::cache::{FragmentCacheScope, SourceWatermark};
use medulla_federation_engine::federation_opt::capability::{
    connection_protocol_row, in_matrix, require_in_matrix, ConnectionProtocol,
    ForeignSourceCapability, FullFetch, KeyLookup, LimitPushdown, PageRequest, Paging,
    ProtocolPushdownRow, ProtocolTransfer, PushdownKind, RemoteRequest, SearchPush,
    SourceCapabilities, SourceCostModel, SourceRate, CONNECTION_PROTOCOL_MATRIX,
    PUSHDOWN_NOT_IN_MATRIX,
};
use medulla_federation_engine::federation_opt::session::FederationSession;
use medulla_federation_engine::federation_opt::snapshot::{
    Consistency, SnapshotBound, SnapshotConn, SnapshotHandle,
};
use medulla_federation_engine::federation_opt::stats::{stats_snapshot, SourceStats};
use medulla_federation_engine::federation_opt::trace::{
    render_trace, EstimateProvenance, FetchStrategy, FragmentTrace, RawScanReceipt, SearchReceipt,
};
#[cfg(feature = "federation-sql")]
pub use obda_snapshot::ObdaSnapshotReader;
pub use search::{
    fetch_top_k, pushed_k, query_digest, SearchHit, SearchOutcome, SearchRemote, Shortfall,
};
pub use web::{web_candidates, web_entry_ttl_ms, web_read, WebQuery};

mod federated;
pub use federated::FederatedExec;

use medulla_exec_incremental::rowset::RowSet;
use medulla_federation_engine::federation::ForeignSourceRegistry;
use medulla_query_types::wire::ForeignSourceSpec;

/// Is the federation optimizer active? True unless `MEDULLA_FEDERATION_OPT=0`.
pub fn enabled() -> bool {
    !matches!(
        std::env::var("MEDULLA_FEDERATION_OPT").ok().as_deref(),
        Some("0")
    )
}

/// The plan-only source identity for EXPLAIN. This uses the same fingerprint as
/// execution while omitting registered names, URLs, DSNs and credentials.
pub fn explain_source(op: &medulla_query_types::wire::Op) -> Option<String> {
    let identity = match op {
        medulla_query_types::wire::Op::Foreign { name } => {
            remote::Identity::of_spec(&ForeignSourceSpec::Named { name: name.clone() }, None)
        }
        medulla_query_types::wire::Op::ForeignScan { source, .. } => {
            remote::Identity::of_spec(source, None)
        }
        _ => return None,
    };
    Some(medulla_federation_engine::federation_opt::trace::redacted_label(&identity.label))
}

/// Resolve a foreign [`ForeignSourceSpec`] to ALL of its rows through the single leaf-source
/// seam (CONCEPT:MEDULLA-KG.query.symmetric-foreign-scan) — the naive full fetch. A `Named` spec
/// resolves through the `registry` on the `PlanCtx` (a clean typed error if none is
/// attached); every self-describing spec resolves via
/// [`medulla_federation_engine::federation::source_for`].
pub fn foreign_source_rows(
    spec: &ForeignSourceSpec,
    registry: Option<&ForeignSourceRegistry>,
    allow: &medulla_federation_engine::federation_ssrf::OutboundAllow,
) -> Result<RowSet, String> {
    match spec {
        ForeignSourceSpec::Named { name } => {
            let registry = registry.ok_or_else(|| {
                format!(
                    "federation: Op::ForeignScan names foreign source '{name}' but no \
                     ForeignSourceRegistry is attached to the PlanCtx \
                     (CONCEPT:MEDULLA-KG.query.symmetric-foreign-scan)"
                )
            })?;
            registry.resolve(name)
        }
        other => medulla_federation_engine::federation::source_for(other, allow).fetch(),
    }
}

/// Fuse a foreign RowSet with the local candidate set the SAME way for EVERY foreign kind:
/// `join=false` ⇒ the foreign rows REPLACE the input (a pure source); `join=true` ⇒
/// intersect keyed on id, preserving the input's order (a foreign∩local JOIN). An empty
/// input under `join=true` keeps the source behaviour (MEDULLA-405: an empty intermediate
/// re-seeds).
pub(crate) fn fuse_foreign(input: RowSet, foreign: RowSet, join: bool) -> RowSet {
    if join && !input.is_empty() {
        let keep = foreign.id_set();
        input.intersect_keep_order(&keep)
    } else {
        foreign
    }
}
