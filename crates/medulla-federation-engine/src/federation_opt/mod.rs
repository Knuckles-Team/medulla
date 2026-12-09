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

// MEDULLA-CONTRACT-R076.3 (row-17 upward-ref resolution): accel is pub because the
// origin's run::dispatch calls accel::copy_route / accel::LiveReason across crates.
pub mod accel;
// MEDULLA-CONTRACT-R076.3 (row-17 upward-ref resolution): budget, cache, session,
// snapshot, stats and trace moved down from medulla-federation — the moved partition
// (federation, columns, oq2) and their inline tests reference these items, and the
// origin crate depends on this one, so the edge can only run downward.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod budget;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod cache;
pub mod capability;
mod columns;
pub(crate) mod oq2;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod session;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod snapshot;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod stats;
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod trace;

pub use accel::CopyKnobs;
pub use budget::{
    BUDGET_EXCEEDED, EMBEDDING_SPACE_MISMATCH, REMOTE_SCORE_MISSING, REPLICA_LAG_EXCEEDED,
    REQUIRES_KEYS, RESULT_INCOMPLETE, SNAPSHOT_UNAVAILABLE, SOURCE_QUOTA_EXCEEDED,
    SOURCE_UNAVAILABLE, SOURCE_WRITE_FORBIDDEN,
};
pub use cache::FragmentCacheScope;
pub use capability::{
    connection_protocol_row, in_matrix, require_in_matrix, ConnectionProtocol,
    ForeignSourceCapability, FullFetch, KeyLookup, LimitPushdown, PageRequest, Paging,
    ProtocolPushdownRow, ProtocolTransfer, PushdownKind, RemoteRequest, SearchPush,
    SourceCapabilities, SourceCostModel, SourceRate, CONNECTION_PROTOCOL_MATRIX,
    PUSHDOWN_NOT_IN_MATRIX,
};
#[cfg(feature = "federation-sql")]
pub(crate) use columns::render_sql_columns;
pub use columns::{
    sql_filter_support, ColumnPlan, ColumnPredicate, Comparison, ForeignRow, ForeignRows,
    PushdownSupport,
};
pub use oq2::{kind, target_capabilities, Oq2ReadMode, Oq2TargetCapabilities};
pub use session::FederationSession;
pub use snapshot::{Consistency, SnapshotBound, SnapshotConn, SnapshotHandle};

use medulla_exec_incremental::rowset::RowSet;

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
