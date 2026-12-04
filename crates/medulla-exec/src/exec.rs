//! The fused executor (CONCEPT:AU-KG.compute.vector) — sequences the EXISTING legs into ONE
//! pipeline over a single off-lock snapshot. Each operator takes the previous
//! [`RowSet`] and returns the next:
//!
//! * `Scan` — label scan over the `GraphView` property blobs (dep-free).
//! * `Filter` — **real DataFusion** via `medulla_sql::sql::exec_sql` over the schema-on-read
//!   `nodes` provider. DataFusion stays the relational sub-engine; this op SEQUENCES
//!   it, it does not reimplement SQL.
//! * `Traverse` — petgraph BFS over the `GraphView` topology (variable-length hops,
//!   matching medulla-query/cypher's `rel_matches`), dep-free.
//! * `Rank` — the vector kNN of the `SemanticStore` (`semantic_search`).
//! * `Limit` — order-respecting top-k.
//!
//! The intermediate is always a `RowSet` (ids + optional scores) — the cross-modal
//! currency — so the legs compose with no impedance mismatch beyond "Arrow id column
//! → ids" at the relational boundary. The whole module is gated behind `query`
//! because the FILTER leg needs DataFusion; without it, the algebra/cost/IR still
//! compile dep-free (the Pi contract).

use std::collections::HashSet;

use medulla_graph_core::graph::GraphView;
use medulla_semantic_index::semantic::SemanticStore;

use crate::rowset::RowSet;
use medulla_query_types::wire::TimeAxis;
use medulla_query_types::wire::{Op, Plan, Pred};

// EH-523 — the `ATTRIBUTE` stage (contribution attribution over the incoming rows).
pub(crate) mod attribution;
// EH-066 — the `DECISIONS` source over the caller's visible decision log.
mod decisions;
mod edges;
// EH-525 — `SOURCE RELIABILITY`, learned from the decision log when one is bound.
#[cfg(feature = "epistemic")]
pub mod reliability;
// The OWL membership closure behind `REASON` (and its `WITH PROOF` explanation, EH-448).
#[cfg(feature = "owl")]
pub mod reason;
pub use decisions::DecisionSource;
// MEDULLA-TYPED-PACKS-R108.8 — the `USAGE` source over the caller's usage log.
mod usage;
pub use usage::{UsageSeries, UsageSource, UsageWindow};
// MEDULLA-FEDERATED-QUERY-R078.7 — the `COMPANY CONTEXT` source over the pinned snapshot.
mod company_context;
// MEDULLA-FEDERATED-QUERY-R078.6 — the plan scope's allow set at every scan and vector leaf.
pub(crate) mod dispatch;
mod scope_allow;
// MEDULLA-FEDERATED-QUERY-R720.2/.3/.5 — the `DECAY` and `CLUSTER BY EMBEDDING` stages.
mod decay_cluster;
// MEDULLA-BUSINESS-OPS-R002.7 — the `EVALUATE RULE` executor over medulla-numeric's rule registry.
#[cfg(feature = "numeric")]
mod evaluate_rule;
mod expand;
#[cfg(feature = "federation")]
pub mod foreign;
mod group;
mod order;
mod pred_sql;
pub mod propagate;
pub mod propagate_history;
mod string_eq;
// EH-522 — the `DERIVE` per-series incremental operators.
#[cfg(feature = "timeseries")]
mod derive;
#[cfg(feature = "timeseries")]
pub use derive::derive_op;
// EH-522 — the `SKILL` predictive-skill report stage.
#[cfg(feature = "timeseries")]
mod skill;
#[cfg(feature = "timeseries")]
pub(crate) use skill::skill_op;
// MEDULLA-FINANCE-PRIMITIVES-R002.2.3.15 — the `EVALUATE` kernel report stage.
#[cfg(feature = "timeseries")]
mod evaluate;
// EH-529 — the `MOTIF` / `DISCORD` query-by-example and matrix-profile search stage.
#[cfg(feature = "timeseries")]
mod motif;
#[cfg(feature = "timeseries")]
pub(crate) use motif::motif_op;
// EH-529 — the `EVENTS` shape-event stage (feeds the existing `CEP` NFA).
#[cfg(feature = "timeseries")]
mod events;
#[cfg(feature = "timeseries")]
pub(crate) use events::events_op;
// MEDULLA-FEDERATED-QUERY-R040.1.2 — hard retrieval constraints compiled to an id set.
pub mod constraints;
// MEDULLA-FEDERATED-QUERY-R040.2.1 — topic fusion backends.
pub mod topic;
// EH-521 — the `TSSCAN` source and the in-txn staged-series overlay it reads.
#[cfg(feature = "timeseries")]
mod tsscan;
pub mod vector_rank;
pub use dispatch::{apply, apply_with_channels, StageChannels};
pub(crate) use pred_sql::{sql_literal, where_clause};
#[cfg(feature = "timeseries")]
pub use tsscan::StagedSeries;
#[cfg(feature = "timeseries")]
pub(crate) use tsscan::{tsdb_scan_op, CommittedSeries};
pub use vector_rank::rank_op;

/// Everything an operator might touch, gathered from ONE consistent snapshot. In a
/// handler this is exactly what is already available off-lock: the `GraphView`
/// (topology + property blobs) and a `SemanticStore` clone, both taken at one
/// `GraphCore::version()` — so the cross-modal read is snapshot-isolated for free
/// (CONCEPT:MEDULLA-KG.txn.multi-op-occ-acid). `Clone` so a served path can bind one more
/// per-request source (the decision log, EH-066) onto an already-bound context.
#[derive(Clone)]
pub struct PlanCtx<'a> {
    pub view: &'a GraphView,
    pub semantic: &'a SemanticStore,
    /// Resource bounds (UQL-09): result rows and per-traversal visits. Defaults to
    /// [`crate::budget::Budget::default`]; a server binds its own via [`Self::with_budget`].
    pub budget: crate::budget::Budget,
    /// The lexical BM25 search surface for the `RankText` / `FuseRrf` ops
    /// (CONCEPT:AU-KG.query.text-spatial-time / CONCEPT:MEDULLA-KG.query.served-text-index-binding). `None` when no text
    /// index is configured — a `RankText` then yields no hits (the plan degrades,
    /// never errs), exactly as an absent embedding does for `Rank`. A TRAIT OBJECT
    /// (not a concrete `medulla_text::TextIndex`) so a facade can bind EITHER a
    /// snapshot-derived index built straight from the queried `GraphView` OR an
    /// adapter that reaches the server's MAINTAINED persistent index behind a lock
    /// (see [`TextSource`]'s docs) — the planner does not care which. Gated behind
    /// `text`, so a non-text build's `PlanCtx` is unchanged.
    #[cfg(feature = "text")]
    pub text: Option<&'a dyn TextSource>,
    /// The WASM UDF registry for the `Udf { id }` op (CONCEPT:MEDULLA-KG.query.rowset-execution). `None` when no
    /// registry is attached — a `Udf` op then errs (a UDF must be registered to run).
    /// Gated behind `wasm-udf`, so a non-wasm build's `PlanCtx` is unchanged.
    #[cfg(feature = "wasm-udf")]
    pub udf: Option<&'a medulla_wasm::UdfRegistry>,
    /// The foreign-source executor backing `Op::Foreign` (the UQL `FOREIGN "<name>"`
    /// marker) and `Op::ForeignScan` (CONCEPT:MEDULLA-KG.query.closure-backed-source):
    /// registry resolution, the federation optimizer and the per-query session live behind
    /// it. `None` when no foreign sources are bound; a name-resolving op then fails rather
    /// than silently preserving its input. Gated behind `federation`.
    #[cfg(feature = "federation")]
    pub federation: Option<&'a dyn foreign::ForeignExecutor>,
    /// CONCEPT:MEDULLA-KG.storage.derived-tensor-writeback-sink — the content-addressed [`medulla_tensor::TensorStore`] into which the
    /// tensor executor WRITES BACK every derived tensor an `Op::TensorOp` produces, so a
    /// derived tensor becomes a durable, dedup-shared CAS blob addressable by its
    /// deterministic content hash. A `TensorOp` requires this binding and fails when it
    /// is absent; derived tensors are never computed and discarded. Held behind a
    /// [`std::sync::Mutex`] so the write-back is interior-mutable through the shared
    /// `&PlanCtx` the executor threads, while `PlanCtx` itself stays `Send + Sync`. An
    /// identical derived tensor content-addresses to the SAME blob, so re-running a plan
    /// (or many rows yielding the same result) DEDUPS to one blob. Gated behind `tensor`,
    /// so a non-tensor build's `PlanCtx` is unchanged.
    #[cfg(feature = "tensor")]
    pub tensor_store: Option<&'a std::sync::Mutex<medulla_tensor::TensorStore>>,
    /// CONCEPT:MEDULLA-KG.query.native-time-series — the native time-series [`medulla_tsdb::store::SeriesStore`] backing the
    /// `Op::TsScan` SOURCE op, so a plan can seed its RowSet from tsdb series and fuse the
    /// time-series leg with the graph/vector/relational legs in ONE plan (tsdb-in-plan
    /// fusion). `None` (the default) makes a `TsScan` yield no rows — the plan degrades,
    /// never errs, exactly as an absent embedding does for `Rank` or an absent text index
    /// for `RankText`. A server/facade owns the store and threads it in via
    /// [`Self::with_tsdb`]; Lane A's `run_unified` reconcile calls it. Gated behind
    /// `timeseries` (the medulla-plan→medulla-tsdb `redb-store` edge), so a non-timeseries build's
    /// `PlanCtx` is unchanged.
    #[cfg(feature = "timeseries")]
    pub tsdb: Option<&'a medulla_tsdb::store::SeriesStore>,
    /// Verified tenant scope paired with [`Self::tsdb_graph`]. Both must be set by
    /// served callers before committed TsScan data can be addressed.
    #[cfg(feature = "timeseries")]
    pub tsdb_tenant: Option<&'a str>,
    /// Graph scope paired with a verified tenant for committed `TsScan` reads.
    /// A graph string alone never grants access to a raw SeriesStore namespace.
    #[cfg(feature = "timeseries")]
    pub tsdb_graph: Option<&'a str>,
    /// CONCEPT:MEDULLA-KG.query.txn-tsdb-read-your — an in-memory STAGED-series overlay consulted by `Op::TsScan`
    /// BEFORE the committed [`Self::tsdb`] store, so an in-txn UQL reading a series sees
    /// the transaction's OWN uncommitted staged points (read-your-own-writes). `None` (the
    /// default) makes a `TsScan` read committed series only — byte-for-byte the prior
    /// behavior. Lane A's `run_unified_overlaid` builds this from the resolved txn's staged
    /// `GraphTxnState.measurements` and threads it in via [`Self::with_staged_series`].
    /// Gated behind `timeseries` (same edge as `tsdb`), so a non-timeseries build's
    /// `PlanCtx` is unchanged.
    #[cfg(feature = "timeseries")]
    pub staged_series: Option<&'a StagedSeries>,
    /// CONCEPT:MEDULLA-KG.compute.no-embedder-bound-op — the server-side text→vector embedder backing the `Op::RankEmbed`
    /// op (the UQL `RANK BY ~ "text"` NL→vector seam). Resolves a natural-language query
    /// string to a query vector at exec time, which is then kNN-ranked over `semantic`
    /// exactly like a literal-vector `Op::Rank`. `None` (the default) makes an
    /// `Op::RankEmbed` a clean typed error — the documented "no embedder bound" behavior —
    /// while every other op is unaffected, so a default ctx is byte-for-byte the old one.
    /// The facade owns the model and threads it in via [`Self::with_embedder`]. Dep-free
    /// (a trait object), so no feature gate: a plan that never uses `Op::RankEmbed` is
    /// unchanged whether or not an embedder is bound.
    pub embedder: Option<&'a dyn TextEmbedder>,
    /// The server-side cross-encoder that scores `(query, text)` pairs for a retrieval round's
    /// selection step (MEDULLA-FEDERATED-QUERY-R081.7.3). `None` when no reranker is bound; a
    /// round that asks for selection then refuses `RETRIEVAL_SCORE_PAIR_REQUIRED`.
    pub reranker: Option<&'a dyn Reranker>,
    /// The "now" (epoch milliseconds) a `DECAY HALF_LIFE` stage measures row age against
    /// (MEDULLA-FEDERATED-QUERY-R720.2). `None` (the default) reads the wall clock; a test
    /// or a replay pins it via [`Self::with_now_ms`] so the decay repeats exactly.
    pub now_ms: Option<i64>,
    /// The graph's own SHACL shapes for a `VALIDATE SHAPE` stage that names no `USING`
    /// shapes graph (EH-196): a served query binds an adapter over the graph's composed
    /// GraphSchema shapes. `None` makes such a stage a clean typed error. Gated on `owl`
    /// with the operator itself.
    #[cfg(feature = "owl")]
    pub shape_source: Option<&'a dyn ShapeSource>,
    /// The caller's visible decision log for a `DECISIONS` source (EH-066); `None` makes
    /// that source a typed error. Bound per request by the served path.
    pub decisions: Option<&'a dyn DecisionSource>,
    /// The caller's usage log for a `USAGE` source (MEDULLA-TYPED-PACKS-R108.8); `None` makes
    /// that source a typed error. Bound per request by the served path.
    pub usage: Option<&'a dyn UsageSource>,
    /// MEDULLA-DURABLE-KERNEL-R079: the instants an `AS OF` stage of the plan pins, per
    /// axis. A traversal follows, and an emitted edge row passes, only edges live at the
    /// pinned instants. `None` (the default) pins nothing. [`execute`] and the DAG
    /// executor derive it from the plan's `Op::AsOf` stages.
    pub as_of_pin: Option<AsOfPin>,
    /// CONCEPT:MEDULLA-KG.query.reason-decay-in-plan — the wall-clock `(now, default_half_life)`
    /// that makes an `Op::Reason` compute TIME-DECAYED OWL confidence IN-PLAN, so a single
    /// fused plan can BOTH bi-temporal `AsOf`-reselect liveness AND Ebbinghaus-decay-reweight
    /// confidence (the [`crate::exec`] reason path threads it into
    /// `medulla_reasoner::owl::asserted_types_with_confidence_from_view`/`instances_of_weighted`). `None`
    /// (the default) keeps `Op::Reason` DECAY-NEUTRAL (`now = 0`, `half_life = 0` ⇒ recency
    /// weight `1.0`) — byte-for-byte the prior leaf-stable `Reason`, so a bare `Reason` stays a
    /// deterministic source and every existing plan is unchanged. Bound via [`Self::with_decay`].
    /// Gated behind `owl` (only the reasoner op consumes it), so a non-owl build's `PlanCtx` is
    /// unchanged. `now`/`half_life` share a unit (typically epoch seconds, the unit graph-node
    /// `last_access`/`valid_from` use); a per-node `half_life` blob field overrides the default.
    #[cfg(feature = "owl")]
    pub decay: Option<(u64, f64)>,
    /// CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate — the confidence-weighting
    /// [`medulla_epistemic::AuthorityPolicy`] the `Op::{ConfidenceOp,SourceReliability,BeliefAsOf,
    /// ExplainBelief}` ops apply during propagation (source reliability multiplier / attack
    /// discount / prior strength). `None` (the default) uses `AuthorityPolicy::default()`, so
    /// a default ctx behaves exactly as an explicit default policy would. A tenant-specific
    /// policy is never persisted on the graph — the facade threads one in per request via
    /// [`Self::with_belief_policy`]. Gated behind `epistemic`, so a non-epistemic build's
    /// `PlanCtx` is unchanged.
    #[cfg(feature = "epistemic")]
    pub belief_policy: Option<medulla_epistemic::AuthorityPolicy>,
    /// The persistent spatial-index search surface for `Op::SpatialScan` (CONCEPT:MEDULLA-KG.storage.incremental-spatial,
    /// L37 — mirrors [`Self::text`]'s served-index-binding shape). `None` (the default)
    /// makes `Op::SpatialScan` fall back to its prior v1 behavior: build an ephemeral
    /// packed Hilbert R-tree from the queried snapshot on EVERY call (see
    /// [`spatial_scan`]). `Some` pushes the bbox query DOWN into a facade adapter that
    /// reaches a MAINTAINED index living behind a lock elsewhere (e.g. the server's
    /// per-graph `GraphSpatialIndex`, kept incrementally up to date by the write
    /// coalescer), so a served spatial scan does not rebuild the tree per query. A TRAIT
    /// OBJECT (not a concrete type) for the SAME reason `text` is: the planner does not
    /// care whether the bound index is snapshot-derived or server-maintained. Gated
    /// behind `geo`, so a non-geo build's `PlanCtx` is unchanged.
    #[cfg(feature = "geo")]
    pub spatial: Option<&'a dyn SpatialSource>,
    /// MEDULLA-FEDERATED-QUERY-R706.3 — the tag-based column-mask + row-filter policy
    /// set the caller's tenant carries (loaded per tenant,
    /// MEDULLA-FEDERATED-QUERY-R706.7). `None` (the default) binds no tag policy:
    /// [`execute`] runs the plan byte-for-byte as lowered, so a default ctx is
    /// the old one.
    pub policies: Option<&'a crate::policy_mask::PolicySet>,
    /// MEDULLA-FEDERATED-QUERY-R706.3 — the verified principal the query runs as,
    /// matched against `MaskPolicy::principals_exempt`. `None` (the default) exempts
    /// no one: the served path binds it from the verified caller, and an unbound
    /// principal (the empty id) matches no exemption entry, so a bound policy set
    /// without a bound principal masks everything (fail closed, never a wildcard).
    pub principal: Option<crate::policy_mask::PrincipalRef<'a>>,
    /// MEDULLA-FEDERATED-QUERY-R706.11 — where each evaluation of the shape policies is
    /// recorded, once per request. `None` (the default) records nowhere; the served path
    /// binds a log it appends to the audit chain.
    pub policy_audit: Option<&'a dyn crate::policy_mask::PolicyAuditSink>,
    /// MEDULLA-FEDERATED-QUERY-R040.2.1 — how a topic backend's answer is cut
    /// before fusion (`None`: no topic fusion is bound).
    pub topic_policy: Option<topic::TopicRankingPolicy>,
    /// MEDULLA-FEDERATED-QUERY-R040.2.3 — the topic backend and the corpus revision it
    /// must carry, bound with the policy by the served planner (`None`: no backend).
    pub topic_fusion: Option<topic::TopicFusion<'a>>,
    /// MEDULLA-FEDERATED-QUERY-R040.1.2 — the ids that satisfy the request's hard
    /// retrieval constraints (`None`: nothing is constrained). A ranking step takes
    /// it as an id filter, so an excluded candidate never reaches a ranked result.
    pub constraints: Option<constraints::ConstraintSet>,
    /// MEDULLA-FEDERATED-QUERY-R040.1.7 — the query and target modality the served
    /// request named (`None`: no modality pair is bound). The rank step compares the
    /// pair's embedding-space bindings (R039.1.2).
    pub modality_pair: Option<medulla_index_types::retrieval_request::ModalityPair>,
    /// MEDULLA-FEDERATED-QUERY-R039.1.5 — records each call the bound registry encoder
    /// serves for this request (`None`: nothing is recorded).
    pub encoding_recorder: Option<std::sync::Arc<EncodingRecorder>>,
    /// MEDULLA-FEDERATED-QUERY-R039 — how a top-`k` rank replenishes candidates the
    /// filter stranded (the registry knobs `retrieval.replenish_max_rounds` and
    /// `retrieval.oversample_factor`, resolved by the served planner).
    pub replenish: vector_rank::ReplenishPolicy,
    /// MEDULLA-FEDERATED-QUERY-R078.7 — the verified caller scope the executed plan
    /// carries (`Plan.scope`, stamped by the served Uql path). `execute` binds it from the
    /// plan; the company-context view reads its clearance labels. `None` means the plan
    /// never passed scope injection, and that view then refuses `PLAN_SCOPE_UNVERIFIED`.
    pub plan_scope: Option<medulla_query_types::wire::PlanScope>,
    /// MEDULLA-FEDERATED-QUERY-R078.7 — the revision of the one snapshot this read is
    /// pinned to, the `source_revision` a company-context row reports when its node names none.
    pub snapshot_revision: Option<u64>,
    /// MEDULLA-FEDERATED-QUERY-R078.7 — the commit instant (epoch milliseconds) of the
    /// snapshot revision, read from the graph's version commit record. The company-context
    /// view reads the latest time-series point at or before it; `None` means the record
    /// does not reach that revision.
    pub snapshot_commit_ms: Option<i64>,
    /// MEDULLA-FEDERATED-QUERY-R732.1 — the verified tenant of a served read. `execute`
    /// records the run in the plan record store only when this is set.
    pub tenant: Option<&'a str>,
    /// MEDULLA-FEDERATED-QUERY-R732.3 — whether the run answers a live interactive query.
    /// Downtime, replay and gate runs leave it `false` and are never sampled for a shadow run.
    pub interactive: bool,
    /// MEDULLA-FEDERATED-QUERY-R732.1 — collects each executed operator's estimate and
    /// measured time for the plan record; bound by `execute` when a tenant is set.
    pub op_costs: Option<std::sync::Arc<crate::learned_cost::OpCostRecorder>>,
    /// MEDULLA-FEDERATED-QUERY-R732.3 — the cost head a shadow run plans under; `None` on
    /// every run that answers a query, which reads the champion.
    pub cost_head: Option<std::sync::Arc<crate::learned_cost::CostHeadRevision>>,
}

/// The lexical BM25 search surface [`PlanCtx::text`] binds (CONCEPT:MEDULLA-KG.query.served-text-index-binding) —
/// abstracts OVER a concrete `medulla_text::TextIndex` so the executor's `RankText`/`FuseRrf`
/// legs work identically whether the bound index is:
///   * a plain `medulla_text::TextIndex` (an ephemeral snapshot-derived index, or an
///     in-process test fixture) — searched directly, `&self`, no locking needed; or
///   * a facade adapter that reaches a MAINTAINED, persistent index living behind a
///     lock/`Arc` elsewhere (e.g. the server's per-graph `GraphTextIndex`, which is
///     kept incrementally up to date by the write-coalescer) — the adapter takes
///     its own lock internally, per call, and returns owned hits.
///
/// This is what lets a served query push the lexical leg DOWN into the already-
/// maintained index instead of paying a snapshot-rebuild on every request — the
/// same shape [`crate::knowledge_batch`]'s Arrow projection and the vector `Rank`
/// leg's `SemanticStore` guard-borrow use elsewhere in this workstream (bind the
/// LIVE structure, don't clone/rebuild it per query).
/// A source of SHACL shapes for `VALIDATE SHAPE` (EH-196) — the graph's composed
/// GraphSchema shapes on the served path. Resolved lazily: only a stage that names no
/// `USING` shapes graph asks, so a query without one never composes the schema.
#[cfg(feature = "owl")]
pub trait ShapeSource: Send + Sync {
    /// The shapes graph, or why the graph has none to offer.
    fn shapes(&self) -> Result<medulla_rdf::oxrdf::Graph, String>;
}

#[cfg(feature = "text")]
pub trait TextSource: Send + Sync {
    /// BM25 top-`k` for `query` evaluated WITHIN `candidates` (EH-532,
    /// CONCEPT:MEDULLA-KG.query.filtered-text-search) — same contract as
    /// `medulla_text::TextIndex::search_within`: `(id, bm25_score)` descending, exactly the
    /// full-corpus ranking restricted to the candidate ids, empty on an
    /// empty/unparsable query or an empty candidate set.
    fn search_within(
        &self,
        query: &str,
        candidates: &[&str],
        k: usize,
    ) -> Vec<medulla_text::TextHit>;
}

#[cfg(feature = "text")]
impl TextSource for medulla_text::TextIndex {
    fn search_within(
        &self,
        query: &str,
        candidates: &[&str],
        k: usize,
    ) -> Vec<medulla_text::TextHit> {
        medulla_text::TextIndex::search_within(self, query, candidates, k)
    }
}

/// The spatial bbox search surface [`PlanCtx::spatial`] binds (CONCEPT:MEDULLA-KG.storage.incremental-spatial, L37) —
/// mirrors [`TextSource`]'s shape: abstracts OVER the concrete backing so `Op::SpatialScan`
/// works identically whether the bound index is a facade adapter over the server's
/// MAINTAINED per-graph `GraphSpatialIndex` (kept incrementally up to date by the write
/// coalescer, never rebuilt per query) or — via `spatial_scan`'s OWN fallback when
/// `PlanCtx::spatial` is `None` — an ephemeral snapshot-derived R-tree.
#[cfg(feature = "geo")]
pub trait SpatialSource: Send + Sync {
    /// Every node id in `layer` (the conventional `type` property, matching
    /// [`scan_label`]'s convention) whose maintained bounding box intersects `bbox`.
    /// Empty when `layer` is unknown to this index (never an error — degrades exactly
    /// like an absent index would).
    fn query_bbox(&self, layer: &str, bbox: [f64; 4]) -> Vec<String>;
}

/// MEDULLA-FEDERATED-QUERY-R039.1.5: the record of the calls one registry encoder served
/// for one request. The executor pushes one [`medulla_types::retrieval::EncodingCall`] per
/// successful `embed`, so each model call appears once; `execute_ranked` reads the list into
/// the receipt.
#[derive(Debug)]
pub struct EncodingRecorder {
    model: String,
    revision: String,
    modality: String,
    calls: std::sync::Mutex<Vec<medulla_types::retrieval::EncodingCall>>,
}

impl EncodingRecorder {
    /// A recorder for the encoder `model` at `revision`, encoding `modality` (lowercase name).
    pub fn new(model: String, revision: String, modality: String) -> Self {
        Self {
            model,
            revision,
            modality,
            calls: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// Record one call that received exactly `input`.
    pub fn record(&self, input: &str) {
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(medulla_types::retrieval::EncodingCall {
                model: self.model.clone(),
                modality: self.modality.clone(),
                input_digest: medulla_types::retrieval::sha256_hex(input.as_bytes()),
            });
        }
    }

    /// The recorded calls, in call order.
    pub fn calls(&self) -> Vec<medulla_types::retrieval::EncodingCall> {
        self.calls
            .lock()
            .map(|calls| calls.clone())
            .unwrap_or_default()
    }

    /// The encoder revision, reported when at least one call was recorded.
    pub fn revision(&self) -> &str {
        &self.revision
    }
}

/// A server-side text→vector embedder (CONCEPT:MEDULLA-KG.compute.no-embedder-bound-op) — the seam that resolves a UQL
/// `RANK BY ~ "text"` query string to a query vector at plan-exec time, so a caller need
/// not pre-embed client-side and pass a literal `~[…]` vector. A facade binds a concrete
/// implementation (an ONNX/remote embedding-service model that produces vectors in the
/// SAME space the graph's stored embeddings live in) onto the [`PlanCtx`] via
/// [`PlanCtx::with_embedder`]; the executor calls [`TextEmbedder::embed`] for each
/// `Op::RankEmbed`. `Send + Sync` so the shared `&dyn TextEmbedder` threads through the
/// off-lock plan the executor runs on the blocking pool.
pub trait TextEmbedder: Send + Sync {
    /// Resolve `text` to a query vector (in the graph's embedding space). An `Err`
    /// (e.g. an unreachable model service) surfaces as a clean typed plan error — never a
    /// panic.
    fn embed(&self, text: &str) -> Result<Vec<f32>, String>;

    /// Resolve one window of a chunked document (MEDULLA-FEDERATED-QUERY-R039.2.5): the
    /// window's token ids with the position of the first one. An encoder that reads no
    /// positions keeps this default, which renders the ids as space-separated decimals
    /// and embeds that text.
    fn embed_window(&self, window: &[u32], _position_base: usize) -> Result<Vec<f32>, String> {
        let text = window
            .iter()
            .map(u32::to_string)
            .collect::<Vec<String>>()
            .join(" ");
        self.embed(&text)
    }
}

/// A server-side cross-encoder (MEDULLA-FEDERATED-QUERY-R081.7.3): scores each text against
/// the query on one scale, one score per text in input order. The server binds the one named
/// by config key `retrieval.reranker_model`; the same binding provides the `ModelScorer`
/// artifact of `MEDULLA-FEDERATED-QUERY-R652.7`. `revision` names the model and its
/// preprocessing so a stale score is detectable.
pub trait Reranker: Send + Sync {
    /// One score per entry of `texts`, in order.
    fn score(&self, query: &str, texts: &[&str]) -> Vec<f32>;
    /// The pinned model revision the scores came from.
    fn revision(&self) -> String;
}

/// The `retrieval.reranker_model` value that binds [`LexicalOverlapReranker`].
pub const LEXICAL_OVERLAP_RERANKER: &str = "builtin:lexical-overlap";

/// A deterministic, dependency-free [`Reranker`] for tests and offline use: the score is the
/// share of the query's distinct lowercase alphanumeric tokens that the text contains. It has
/// no semantic model; it exercises the selection seam end to end, as [`HashEmbedder`] does for
/// the embedding seam.
#[derive(Clone, Copy, Debug, Default)]
pub struct LexicalOverlapReranker;

fn overlap_tokens(text: &str) -> std::collections::BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_lowercase)
        .collect()
}

impl Reranker for LexicalOverlapReranker {
    fn score(&self, query: &str, texts: &[&str]) -> Vec<f32> {
        let wanted = overlap_tokens(query);
        texts
            .iter()
            .map(|text| {
                if wanted.is_empty() {
                    return 0.0;
                }
                let have = overlap_tokens(text);
                wanted.intersection(&have).count() as f32 / wanted.len() as f32
            })
            .collect()
    }

    fn revision(&self) -> String {
        format!("{LEXICAL_OVERLAP_RERANKER}@1")
    }
}

/// A deterministic, dependency-free [`TextEmbedder`] fallback (CONCEPT:MEDULLA-KG.compute.no-embedder-bound-op) for tests
/// and offline use: it hashes `text` into a fixed-dimension unit-norm vector, so the same
/// text always yields the same vector and two different texts (almost always) yield
/// different ones. It carries NO semantic meaning — it exists to exercise the resolver
/// seam end-to-end without a real model, and to be the documented drop-in a facade
/// swaps for a real embedding model. `dim` defaults to a small, cheap width.
#[derive(Clone, Copy, Debug)]
pub struct HashEmbedder {
    dim: usize,
}

impl Default for HashEmbedder {
    fn default() -> Self {
        Self { dim: 8 }
    }
}

impl HashEmbedder {
    /// A hash embedder producing `dim`-dimensional vectors (`dim` clamped to ≥ 1).
    pub fn new(dim: usize) -> Self {
        Self { dim: dim.max(1) }
    }
}

impl TextEmbedder for HashEmbedder {
    fn embed(&self, text: &str) -> Result<Vec<f32>, String> {
        use std::hash::{Hash, Hasher};
        // One independent component per dimension: hash (text, dim_index) with a distinct
        // seed so components are decorrelated, map to [-1, 1], then L2-normalize.
        let mut v: Vec<f32> = (0..self.dim)
            .map(|d| {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (d as u64).hash(&mut h);
                text.hash(&mut h);
                // u64 → [-1, 1]
                (h.finish() as f64 / u64::MAX as f64) as f32 * 2.0 - 1.0
            })
            .collect();
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 0.0 {
            for x in &mut v {
                *x /= norm;
            }
        }
        Ok(v)
    }
}

impl<'a> PlanCtx<'a> {
    /// Construct a ctx with NO text index (the common case + every non-text plan).
    /// Keeps call-sites (and existing tests) feature-agnostic: the `text` field, when
    /// the feature is on, defaults to `None`. Use [`Self::with_text`] to attach one.
    pub fn new(view: &'a GraphView, semantic: &'a SemanticStore) -> Self {
        Self {
            view,
            semantic,
            budget: crate::budget::Budget::default(),
            #[cfg(feature = "text")]
            text: None,
            #[cfg(feature = "wasm-udf")]
            udf: None,
            #[cfg(feature = "federation")]
            federation: None,
            #[cfg(feature = "tensor")]
            tensor_store: None,
            #[cfg(feature = "timeseries")]
            tsdb: None,
            #[cfg(feature = "timeseries")]
            tsdb_tenant: None,
            #[cfg(feature = "timeseries")]
            tsdb_graph: None,
            #[cfg(feature = "timeseries")]
            staged_series: None,
            embedder: None,
            reranker: None,
            now_ms: None,
            #[cfg(feature = "owl")]
            decay: None,
            #[cfg(feature = "owl")]
            shape_source: None,
            decisions: None,
            usage: None,
            as_of_pin: None,
            #[cfg(feature = "epistemic")]
            belief_policy: None,
            #[cfg(feature = "geo")]
            spatial: None,
            policies: None,
            principal: None,
            policy_audit: None,
            topic_policy: None,
            topic_fusion: None,
            constraints: None,
            modality_pair: None,
            encoding_recorder: None,
            replenish: vector_rank::ReplenishPolicy::default(),
            plan_scope: None,
            snapshot_revision: None,
            snapshot_commit_ms: None,
            tenant: None,
            interactive: false,
            op_costs: None,
            cost_head: None,
        }
    }

    /// Bind the verified tenant of a served read (MEDULLA-FEDERATED-QUERY-R732.1).
    pub fn with_tenant(mut self, tenant: &'a str) -> Self {
        self.tenant = Some(tenant);
        self
    }

    /// Mark the run as answering a live interactive query (MEDULLA-FEDERATED-QUERY-R732.3).
    pub fn with_interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    /// Bind the revision of the snapshot this read is pinned to (MEDULLA-FEDERATED-QUERY-R078.7).
    pub fn with_snapshot_revision(mut self, revision: u64) -> Self {
        self.snapshot_revision = Some(revision);
        self
    }

    /// Bind the commit instant of the snapshot revision (MEDULLA-FEDERATED-QUERY-R078.7).
    pub fn with_snapshot_commit_ms(mut self, committed_at_ms: Option<i64>) -> Self {
        self.snapshot_commit_ms = committed_at_ms;
        self
    }

    /// Bind the cost head a shadow run plans under (MEDULLA-FEDERATED-QUERY-R732.3).
    pub fn with_cost_head(
        mut self,
        head: Option<std::sync::Arc<crate::learned_cost::CostHeadRevision>>,
    ) -> Self {
        self.cost_head = head;
        self
    }

    /// Bind the per-run operator cost recorder (MEDULLA-FEDERATED-QUERY-R732.1).
    pub fn with_op_costs(
        mut self,
        recorder: std::sync::Arc<crate::learned_cost::OpCostRecorder>,
    ) -> Self {
        self.op_costs = Some(recorder);
        self
    }

    /// Bind the verified caller scope the executed plan carries (MEDULLA-FEDERATED-QUERY-R078.7).
    pub fn with_plan_scope(mut self, scope: medulla_query_types::wire::PlanScope) -> Self {
        self.plan_scope = Some(scope);
        self
    }

    /// Pin the instants edges must be live at (MEDULLA-DURABLE-KERNEL-R079).
    pub fn with_as_of_pin(mut self, pin: Option<AsOfPin>) -> Self {
        self.as_of_pin = pin;
        self
    }

    /// Pin the "now" a `DECAY` stage measures age against (epoch milliseconds).
    pub fn with_now_ms(mut self, now_ms: i64) -> Self {
        self.now_ms = Some(now_ms);
        self
    }

    /// Bind the execution budget (UQL-09) — result-row, traversal and `MOTIF`/`DISCORD`
    /// series-work bounds.
    pub fn with_budget(mut self, budget: crate::budget::Budget) -> Self {
        self.budget = budget;
        self
    }

    /// Bind the caller's tenant tag-based column-mask + row-filter policy set
    /// (MEDULLA-FEDERATED-QUERY-R706.3, loaded per tenant by
    /// MEDULLA-FEDERATED-QUERY-R706.7). Without this call the plan runs
    /// byte-for-byte as lowered — the rewrite is a no-op.
    pub fn with_policies(mut self, policies: &'a crate::policy_mask::PolicySet) -> Self {
        self.policies = Some(policies);
        self
    }

    /// Bind the compiled hard retrieval constraints
    /// (MEDULLA-FEDERATED-QUERY-R040.1.2).
    pub fn with_constraints(mut self, constraints: constraints::ConstraintSet) -> Self {
        self.constraints = Some(constraints);
        self
    }

    /// Record the registry encoder's calls into `recorder` (MEDULLA-FEDERATED-QUERY-R039.1.5).
    #[must_use]
    pub fn with_encoding_recorder(mut self, recorder: std::sync::Arc<EncodingRecorder>) -> Self {
        self.encoding_recorder = Some(recorder);
        self
    }

    /// Bind the served request's modality pair
    /// (MEDULLA-FEDERATED-QUERY-R040.1.7).
    pub fn with_modality_pair(
        mut self,
        pair: medulla_index_types::retrieval_request::ModalityPair,
    ) -> Self {
        self.modality_pair = Some(pair);
        self
    }

    /// Bind how a top-`k` rank replenishes stranded candidates
    /// (MEDULLA-FEDERATED-QUERY-R039).
    pub fn with_replenish(mut self, replenish: vector_rank::ReplenishPolicy) -> Self {
        self.replenish = replenish;
        self
    }

    /// Bind how topic fusion cuts a backend's answer
    /// (MEDULLA-FEDERATED-QUERY-R040.2.1).
    pub fn with_topic_policy(mut self, policy: topic::TopicRankingPolicy) -> Self {
        self.topic_policy = Some(policy);
        self
    }

    /// Bind the topic backend a ranking step fuses in
    /// (MEDULLA-FEDERATED-QUERY-R040.2.3).
    pub fn with_topic_fusion(mut self, fusion: topic::TopicFusion<'a>) -> Self {
        self.topic_fusion = Some(fusion);
        self
    }

    /// Bind the verified principal the query runs as
    /// (MEDULLA-FEDERATED-QUERY-R706.3), matched against
    /// `MaskPolicy::principals_exempt`. Without this call nothing is exempt —
    /// a bound policy set masks everything (fail closed).
    pub fn with_principal(mut self, principal: &'a str) -> Self {
        self.principal = Some(crate::policy_mask::PrincipalRef(principal));
        self
    }

    /// Bind the sink that receives the record of each shape-policy evaluation
    /// (MEDULLA-FEDERATED-QUERY-R706.11).
    pub fn with_policy_audit(mut self, sink: &'a dyn crate::policy_mask::PolicyAuditSink) -> Self {
        self.policy_audit = Some(sink);
        self
    }

    /// Attach a server-side text→vector [`TextEmbedder`] so an `Op::RankEmbed` (the UQL
    /// `RANK BY ~ "text"` clause) resolves its query string to a vector at exec time
    /// (CONCEPT:MEDULLA-KG.compute.no-embedder-bound-op). Without this call an `Op::RankEmbed` is a clean typed error, so a
    /// default ctx is byte-for-byte the old one.
    pub fn with_embedder(mut self, embedder: &'a dyn TextEmbedder) -> Self {
        self.embedder = Some(embedder);
        self
    }

    /// Attach the [`Reranker`] a retrieval round's selection step scores chunks with
    /// (MEDULLA-FEDERATED-QUERY-R081.7.3).
    pub fn with_reranker(mut self, reranker: &'a dyn Reranker) -> Self {
        self.reranker = Some(reranker);
        self
    }

    /// Attach a lexical BM25 [`TextSource`] so `RankText` / `FuseRrf` ops can run —
    /// either a plain `medulla_text::TextIndex` or a facade adapter over a maintained
    /// persistent index (CONCEPT:MEDULLA-KG.query.served-text-index-binding).
    #[cfg(feature = "text")]
    pub fn with_text(mut self, text: &'a dyn TextSource) -> Self {
        self.text = Some(text);
        self
    }

    /// Attach a persistent [`SpatialSource`] so `Op::SpatialScan` pushes its bbox query
    /// down into a MAINTAINED index (CONCEPT:MEDULLA-KG.storage.incremental-spatial, L37) instead of
    /// `spatial_scan`'s per-call ephemeral R-tree build. Without this call a `SpatialScan`
    /// keeps that prior behavior, so a default ctx is byte-for-byte the old one.
    #[cfg(feature = "geo")]
    pub fn with_spatial(mut self, spatial: &'a dyn SpatialSource) -> Self {
        self.spatial = Some(spatial);
        self
    }

    /// Attach the graph-stored SHACL shapes a `VALIDATE SHAPE` stage without its own
    /// `USING` document validates against (EH-196). Without this call such a stage is a
    /// typed error, so a default ctx is byte-for-byte the old one.
    #[cfg(feature = "owl")]
    pub fn with_shape_source(mut self, shapes: &'a dyn ShapeSource) -> Self {
        self.shape_source = Some(shapes);
        self
    }

    /// Attach the caller's visible decision log for a `DECISIONS` source (EH-066).
    pub fn with_decisions(mut self, decisions: &'a dyn DecisionSource) -> Self {
        self.decisions = Some(decisions);
        self
    }

    /// Attach the caller's usage log for a `USAGE` source (MEDULLA-TYPED-PACKS-R108.8).
    pub fn with_usage(mut self, usage: &'a dyn UsageSource) -> Self {
        self.usage = Some(usage);
        self
    }

    /// Attach a `(now, default_half_life)` decay context so an `Op::Reason` computes
    /// TIME-DECAYED OWL confidence IN-PLAN (CONCEPT:MEDULLA-KG.query.reason-decay-in-plan) — the
    /// same fused plan can then reason with Ebbinghaus-decayed confidence ALONGSIDE a
    /// bi-temporal `Op::AsOf` liveness filter. Without this call an `Op::Reason` runs
    /// decay-neutral (`now = 0`, `half_life = 0`), so a default ctx is byte-for-byte the old
    /// one. The SAME plan executed under two different `now` values yields different decayed
    /// `Reason` scores — decay becomes a first-class in-plan signal, not an out-of-band
    /// reasoner-surface step. A per-node `half_life` property overrides `default_half_life`.
    #[cfg(feature = "owl")]
    pub fn with_decay(mut self, now: u64, default_half_life: f64) -> Self {
        self.decay = Some((now, default_half_life));
        self
    }

    /// Attach a tenant-specific [`medulla_epistemic::AuthorityPolicy`] for the epistemic ops
    /// (CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate). Without this call they run under
    /// `AuthorityPolicy::default()`, so a default ctx is byte-for-byte the old one.
    #[cfg(feature = "epistemic")]
    pub fn with_belief_policy(mut self, policy: medulla_epistemic::AuthorityPolicy) -> Self {
        self.belief_policy = Some(policy);
        self
    }

    /// Attach a WASM UDF registry so a `Udf { id }` op can run a sandboxed function.
    #[cfg(feature = "wasm-udf")]
    pub fn with_udf(mut self, udf: &'a medulla_wasm::UdfRegistry) -> Self {
        self.udf = Some(udf);
        self
    }

    /// Attach the foreign-source executor so `Op::Foreign` / `Op::ForeignScan` resolve
    /// their sources through it (CONCEPT:MEDULLA-KG.query.closure-backed-source). A
    /// server/facade builds it once per query — the library seam that keeps the
    /// name→source binding out of the wire DTO.
    #[cfg(feature = "federation")]
    pub fn with_foreign_executor(mut self, executor: &'a dyn foreign::ForeignExecutor) -> Self {
        self.federation = Some(executor);
        self
    }

    /// Attach a content-addressed [`medulla_tensor::TensorStore`] so the tensor executor
    /// WRITES BACK each derived tensor an `Op::TensorOp` produces into the CAS
    /// (CONCEPT:MEDULLA-KG.storage.derived-tensor-writeback-sink). A server/facade owns the store (behind a [`std::sync::Mutex`])
    /// and can later `persist` it to disk for durability. `Op::TensorOp` requires this
    /// binding.
    #[cfg(feature = "tensor")]
    pub fn with_tensor_store(
        mut self,
        store: &'a std::sync::Mutex<medulla_tensor::TensorStore>,
    ) -> Self {
        self.tensor_store = Some(store);
        self
    }

    /// Attach a native time-series [`medulla_tsdb::store::SeriesStore`] so an `Op::TsScan` op
    /// resolves its series → `(ts, value)` rows through it (CONCEPT:MEDULLA-KG.query.native-time-series). A
    /// server/facade opens the store once at setup and threads it in here — the library
    /// seam that keeps the store binding out of the wire DTO. Without this call a
    /// `TsScan` yields no rows (degrade, never err), so a default ctx is byte-for-byte
    /// the old one.
    #[cfg(feature = "timeseries")]
    pub fn with_tsdb(mut self, store: &'a medulla_tsdb::store::SeriesStore) -> Self {
        self.tsdb = Some(store);
        self
    }

    /// Bind the verified `(tenant, graph)` storage scope for committed `TsScan`
    /// reads. Tenant ownership is never inferred from a caller-controlled graph string.
    #[cfg(feature = "timeseries")]
    pub fn with_tsdb_scope(mut self, tenant: &'a str, graph: &'a str) -> Self {
        self.tsdb_tenant = Some(tenant);
        self.tsdb_graph = Some(graph);
        self
    }

    /// Attach a [`StagedSeries`] overlay so an `Op::TsScan` reads a transaction's OWN
    /// staged, uncommitted time-series points BEFORE/merged-with the committed store
    /// (CONCEPT:MEDULLA-KG.query.txn-tsdb-read-your — in-txn tsdb read-your-own-writes). Without this call a `TsScan`
    /// reads committed series only, so a default ctx is byte-for-byte the old one.
    #[cfg(feature = "timeseries")]
    pub fn with_staged_series(mut self, staged: &'a StagedSeries) -> Self {
        self.staged_series = Some(staged);
        self
    }
}

/// MEDULLA-FEDERATED-QUERY-R706.3 / R706.5: the plan `execute` runs and the policies it was
/// rewritten under. The pushed plan carries the masked projection. No bound policy set
/// leaves the plan byte-for-byte as lowered and the list empty (the default ctx is
/// unchanged); the rewrite is pure and writes nothing. `EXPLAIN` lists the same records,
/// so the list a statement reports is the one its execution applies.
pub fn mask_plan(
    plan: &Plan,
    ctx: &PlanCtx,
) -> (Plan, Vec<medulla_query_types::wire::AppliedPolicy>) {
    let mut plan = plan.clone();
    let applied = match ctx.policies {
        Some(set) => {
            let principal = ctx
                .principal
                .unwrap_or(crate::policy_mask::PrincipalRef(""));
            let mut applied = crate::policy_mask::apply_policies(&mut plan, set, &principal);
            // MEDULLA-FEDERATED-QUERY-R706.8: the shape policies rewrite no plan; `EXPLAIN`
            // lists them so a statement reports every policy its result is held to.
            applied.extend(set.shapes.iter().map(|shape| {
                medulla_query_types::wire::AppliedPolicy {
                    tag: shape.policy_id.clone(),
                    kind: medulla_query_types::wire::PolicyKind::Shape,
                    column: match shape.effect {
                        crate::policy_mask::ShapeEffect::Filter => "filter".to_string(),
                        crate::policy_mask::ShapeEffect::Refuse => "refuse".to_string(),
                    },
                }
            }));
            applied
        }
        None => Vec::new(),
    };
    (plan, applied)
}

/// Execute a [`Plan`] over `ctx`, returning the final `RowSet`. A free function (not
/// an inherent method) because `Plan` is the wire DTO defined in medulla-types — the
/// orphan rule forbids an `impl Plan` here; behavior attaches to the foreign type
/// from this crate this way. See [`crate::PlanExt`] for the `plan.execute(&ctx)`
/// ergonomic form.
///
/// Runs the plan in TWO seamed phases so the cost optimizer (Lane A) and the physical
/// runtime (Lane B) can hang off ONE stable pipeline without re-touching the per-op
/// arms:
///  1. [`plan_optimize`] rewrites the logical plan (identity in this tier — Lane A fills
///     the body). A gets an OWNED plan to rewrite, hence the [`Plan::clone`].
///  2. [`crate::runtime::execute_ops`] dispatches the (possibly-rewritten) op list to a
///     physical [`Driver`] chosen from the environment (CONCEPT:MEDULLA-KG.query.parallel-runtime):
///     the Lane-0 [`SerialDriver`] by default (byte-for-byte the prior fold — the Pi
///     contract), or Lane B's rayon-morsel `ParallelDriver` when the opt-in `par-runtime`
///     feature is built and the environment asks for it.
pub fn execute(plan: &Plan, ctx: &PlanCtx) -> Result<RowSet, String> {
    // MEDULLA-FEDERATED-QUERY-R078.7: the scope the plan carries reaches the operators that
    // read it (the company-context view), read before any rewrite below can drop it.
    let scoped;
    let ctx = match &plan.scope {
        Some(scope) if ctx.plan_scope.is_none() => {
            scoped = ctx.clone().with_plan_scope(scope.clone());
            &scoped
        }
        _ => ctx,
    };
    // MEDULLA-FEDERATED-QUERY-R706.3 — tag-based column masking + row filters: the
    // ONE rewrite, at the top of execute, BEFORE pushdown (see [`mask_plan`]).
    let (plan, _applied) = mask_plan(plan, ctx);
    let pinned;
    let ctx = match AsOfPin::of_ops(plan.ops.iter()) {
        Some(pin) if ctx.as_of_pin.is_none() => {
            pinned = ctx.clone().with_as_of_pin(Some(pin));
            &pinned
        }
        _ => ctx,
    };
    // MEDULLA-FEDERATED-QUERY-R731: an interactive plan runs no live reasoning.
    #[cfg(feature = "owl")]
    if ctx.budget.max_interactive_nodes.is_some()
        && plan.ops.iter().any(|op| matches!(op, Op::Reason { .. }))
    {
        return Err(format!(
            "{}: the plan holds live reasoning; resubmit with latency_class analytical",
            crate::budget::QUERY_BUDGET_EXCEEDED
        ));
    }
    // MEDULLA-FEDERATED-QUERY-R732.3: an interactive run may be shadowed by the challenger
    // cost head; the plan is kept for that second planning, after the champion's rows are final.
    let shadow_plan = (ctx.interactive
        && ctx.tenant.is_some()
        && crate::learned_cost::PlanRecordStore::global()
            .challenger()
            .is_some())
    .then(|| plan.clone());
    let optimized = plan_optimize(plan, ctx);
    #[cfg(feature = "federation")]
    if let Some(foreign) = ctx.federation {
        foreign.prepare(ctx, &optimized.ops);
    }
    // MEDULLA-FEDERATED-QUERY-R732.1: a served read (one carrying a tenant) is recorded.
    let recorded;
    let ctx = match ctx.tenant {
        Some(_) if ctx.op_costs.is_none() => {
            recorded = ctx.clone().with_op_costs(Default::default());
            &recorded
        }
        _ => ctx,
    };
    let started = std::time::Instant::now();
    let rows = crate::runtime::execute_ops(&optimized.ops, ctx)?;
    let measured_us = elapsed_us(started);
    // MEDULLA-FEDERATED-QUERY-R706.9: the shape policies rewrite the result, after the plan ran.
    let rows = apply_result_shapes(ctx, rows)?;
    ctx.budget.check_result(rows.len())?;
    let champion_run = record_plan_run(&optimized.ops, ctx, &rows, measured_us);
    if let (Some(plan), Some(run)) = (shadow_plan, champion_run) {
        shadow_run(plan, ctx, &rows, &run, &challenger_run);
    }
    Ok(rows)
}

/// MEDULLA-FEDERATED-QUERY-R706.9 / R706.11: run the bound shape policies over the result,
/// record the evaluation once, and refuse the whole request on a violation. No shape policy
/// bound leaves the result as it is and records nothing.
#[cfg(feature = "owl")]
fn apply_result_shapes(ctx: &PlanCtx, rows: RowSet) -> Result<RowSet, String> {
    let Some(set) = ctx.policies.filter(|set| set.has_shapes()) else {
        return Ok(rows);
    };
    let evaluation = crate::policy_mask::apply_shape_policies(rows, set, ctx.view)?;
    if let Some(sink) = ctx.policy_audit {
        sink.record(crate::policy_mask::PolicyEvaluation {
            policy_digest: crate::policy_mask::policy_digest(set),
            principal: ctx.principal.map_or_else(String::new, |p| p.0.to_string()),
            counts: evaluation.counts,
        });
    }
    match evaluation.violated_policy {
        Some(policy_id) => Err(crate::policy_mask::violation_refusal(&policy_id)),
        None => Ok(evaluation.rows),
    }
}

/// A build without `owl` has no SHACL engine: a bound shape policy cannot be evaluated, so the
/// request is refused rather than answered unchecked (the load refused it already).
#[cfg(not(feature = "owl"))]
fn apply_result_shapes(ctx: &PlanCtx, rows: RowSet) -> Result<RowSet, String> {
    match ctx.policies.filter(|set| set.has_shapes()) {
        Some(_) => Err(format!(
            "{}: this build has no SHACL engine",
            medulla_types_contract::contract::ServerErrorCode::PolicyShapeInvalid.as_str()
        )),
        None => Ok(rows),
    }
}

/// What a challenger run answers: the plan digest and the rows it produced.
type ChallengerOutcome = Result<(String, RowSet), String>;

/// A run of one plan under a context, the shape of both the real challenger and a test double.
type ChallengerRunner = dyn Fn(Plan, &PlanCtx) -> ChallengerOutcome;

/// The real challenger run: plan under the context's bound cost head, then execute.
fn challenger_run(plan: Plan, ctx: &PlanCtx) -> ChallengerOutcome {
    let optimized = plan_optimize(plan, ctx);
    let plan_digest = crate::learned_cost::plan_digest(&optimized.ops)?;
    let rows = crate::runtime::execute_ops(&optimized.ops, ctx)?;
    Ok((plan_digest, rows))
}

/// Plan and run `plan` under the challenger cost head on the same context and snapshot, and
/// record how it compares with the champion's served run (MEDULLA-FEDERATED-QUERY-R732.3).
/// The challenger never answers: its rows are digested and dropped, and an error or panic
/// of the shadow run only sets `challenger_failed`.
fn shadow_run(
    plan: Plan,
    ctx: &PlanCtx,
    champion_rows: &RowSet,
    run: &crate::learned_cost::PlanExecutionRecord,
    runner: &ChallengerRunner,
) {
    use crate::learned_cost as lc;
    let store = lc::PlanRecordStore::global();
    let (Some(challenger), Some(tenant)) = (store.challenger(), ctx.tenant) else {
        return;
    };
    if !store.in_shadow_sample(&run.plan_digest) {
        return;
    }
    let recorder = std::sync::Arc::new(lc::OpCostRecorder::default());
    let shadow_ctx = ctx
        .clone()
        .with_cost_head(Some(challenger))
        .with_op_costs(recorder.clone());
    let started = std::time::Instant::now();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runner(plan, &shadow_ctx).map(|(plan_digest, rows)| (plan_digest, rows.result_digest()))
    }));
    let cost_us = elapsed_us(started);
    let (challenger_plan_digest, result_digest, failed) = match outcome {
        Ok(Ok((plan_digest, digest))) => (plan_digest, Some(digest.to_hex()), false),
        Ok(Err(error)) => {
            tracing::warn!(error = %error, "shadow run failed; the champion's answer stands");
            (String::new(), None, true)
        }
        Err(_) => {
            tracing::warn!("shadow run panicked; the champion's answer stands");
            (String::new(), None, true)
        }
    };
    let champion_digest = champion_rows.result_digest().to_hex();
    store.record_shadow(lc::ShadowComparison {
        tenant: tenant.to_string(),
        shape_digest: run.shape_digest.clone(),
        champion_plan_digest: run.plan_digest.clone(),
        challenger_plan_digest,
        champion_estimated_cost: run.estimated_cost,
        challenger_estimated_cost: recorder.costs().iter().map(|cost| cost.estimated).sum(),
        champion_cost_us: run.measured_cost_us,
        challenger_cost_us: cost_us,
        result_match: result_digest.as_deref() == Some(champion_digest.as_str()),
        challenger_result_digest: result_digest,
        challenger_failed: failed,
        recorded_at_ms: ctx.now_ms.unwrap_or_else(wall_clock_ms),
    });
}

/// Keep one served run in the plan record store (MEDULLA-FEDERATED-QUERY-R732.1). A run
/// with no tenant is not recorded; a digest that cannot be computed is logged, and the
/// answer is returned either way, because a record never changes an answer.
fn record_plan_run(
    ops: &[Op],
    ctx: &PlanCtx,
    rows: &RowSet,
    measured_us: u64,
) -> Option<crate::learned_cost::PlanExecutionRecord> {
    use crate::learned_cost as lc;
    let (Some(tenant), Some(recorder)) = (ctx.tenant, ctx.op_costs.as_ref()) else {
        return None;
    };
    let store = lc::PlanRecordStore::global();
    let digests = (|| -> Result<(String, String, String), String> {
        Ok((
            lc::plan_digest(ops)?,
            lc::shape_digest(ops)?,
            lc::PlanRecordStore::global().champion().digest.clone(),
        ))
    })();
    let (plan_digest, shape_digest, cost_head_revision) = match digests {
        Ok(digests) => digests,
        Err(error) => {
            tracing::warn!(error = %error, "plan record skipped: a digest could not be computed");
            return None;
        }
    };
    let op_costs = recorder.costs();
    let record = lc::PlanExecutionRecord {
        tenant: tenant.to_string(),
        shape_digest,
        plan_digest,
        estimated_cost: op_costs.iter().map(|cost| cost.estimated).sum(),
        op_costs,
        measured_cost_us: measured_us,
        result_rows: rows.len() as u64,
        result_digest: rows.result_digest().to_hex(),
        knob_revision: String::new(),
        cost_head_revision,
        recorded_at_ms: ctx.now_ms.unwrap_or_else(wall_clock_ms),
    };
    store.record(record.clone());
    Some(record)
}

/// Microseconds since `started`.
fn elapsed_us(started: std::time::Instant) -> u64 {
    u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX)
}

/// Epoch milliseconds now.
fn wall_clock_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// The logical-plan OPTIMIZATION seam (CONCEPT:MEDULLA-KG.query.plan-optimize-seam) — the single
/// point where a cost-based rewrite (Lane A's cross-modal optimizer) transforms a logical
/// [`Plan`] into a cheaper-but-equivalent one BEFORE execution. In this foundation tier it
/// is an IDENTITY passthrough: the plan runs exactly as lowered, so [`execute`] is
/// byte-for-byte the prior fold. Lane A fills the body (reordering `Filter`/`AsOf` ahead
/// of `Rank`, fusing RRF branches, …) WITHOUT re-touching the per-op arms or [`execute`];
/// the differential oracle proves the rewritten plan returns the same result set.
pub fn plan_optimize(plan: Plan, ctx: &PlanCtx) -> Plan {
    // Lane A fills the seam: the cross-modal cost optimizer rewrites the logical plan into a
    // cheaper-but-equivalent one (CONCEPT:MEDULLA-KG.query.xmodal-cost-optimizer). The runtime
    // kill-switch `MEDULLA_COST_OPT=0` short-circuits back to the Lane-0 identity
    // passthrough — byte-for-byte the pre-optimizer fold — leaving `execute` unchanged.
    if crate::optimizer::enabled() {
        crate::optimizer::optimize(&plan, ctx)
    } else {
        plan
    }
}

/// The physical EXECUTION-driver seam (CONCEPT:MEDULLA-KG.query.exec-driver-seam) — the trait a
/// plan's op list runs THROUGH, so the scheduling/materialization strategy is swappable
/// without touching either the per-op arms ([`apply`]) or [`execute`]. Lane B replaces the
/// [`SerialDriver`] impl with a parallel (rayon-morsel, memory-accounted, spilling) driver
/// behind this SAME trait; the physical per-op fns stay modality-specific.
pub trait Driver {
    /// Run `ops` in sequence over one [`PlanCtx`], threading each op's output [`RowSet`]
    /// into the next, and return the final `RowSet`.
    fn run(&self, ops: &[Op], ctx: &PlanCtx) -> Result<RowSet, String>;
}

/// The serial driver (CONCEPT:MEDULLA-KG.query.exec-driver-seam) — reproduces today's execution
/// EXACTLY when the runtime feedback loop finds nothing to correct: a left fold that seeds
/// an empty [`RowSet`] and applies each op in order via [`apply`].
///
/// **Adaptive re-optimization is auto-wired here (CONCEPT:MEDULLA-KG.query.adaptive-reoptimization), not
/// opt-in.** After EVERY op the driver compares the RowSet's ACTUAL output length against
/// the plan-time [`crate::cost::ModalityCardinality`] estimate for that op, and — when they
/// diverge by more than [`crate::optimizer::ADAPTIVE_REOPT_THRESHOLD`] — hands the
/// not-yet-executed tail to [`crate::optimizer::reoptimize_remaining`], which re-costs (and,
/// if beneficial, re-orders) it from the CORRECTED actual cardinality before it runs. Below
/// the threshold `reoptimize_remaining` is a no-op clone, so ordinary execution (the common
/// case — plan-time estimates are usually close enough) is byte-for-byte the prior left
/// fold; the differential oracle (`tests/differential_oracle.rs`) covers this driver, so the
/// existing answer-preserving proof applies to the auto-wired path too (`reoptimize_remaining`
/// reuses the SAME `best_permutation`/MEDULLA-405-safe machinery `optimize()` already used at
/// plan time — see that fn's docs).
///
/// Gating: like `plan_optimize` itself, this is active by default and driven off the SAME
/// `MEDULLA_COST_OPT` kill-switch ([`crate::optimizer::enabled`]) — a caller who
/// disabled the plan-time cost optimizer gets its runtime-feedback half disabled too
/// (`MEDULLA_COST_OPT=0` ⇒ the plain left fold, no per-op cardinality bookkeeping).
/// [`crate::runtime::ParallelDriver`] (the opt-in `par-runtime` feature) runs this SAME loop
/// too (CONCEPT:MEDULLA-KG.query.adaptive-reoptimization, L35 — both drivers now call
/// [`run_with_adaptive_reopt`], differing only in how ONE op is applied: this driver's `step`
/// is the plain serial [`apply`]; the parallel driver's morsel-splits a row-parallel op's
/// input across the rayon pool first (`crate::runtime::exec_op`) and memory-accounts the
/// result (`crate::runtime::spill_if_needed`) — see that module's docs for why "the actual
/// cardinality after op i" is still a single scalar there (the loop iterates over WHOLE ops,
/// never morsels, regardless of which driver runs them).
///
/// **Learned-cost tier (W4.12 phase 2, `learned-cost` feature + `MEDULLA_LEARNED_COST=1`,
/// opt-in on top of the above).** The SAME per-op `(estimate, actual)` pair this loop already
/// computes for the divergence check ALSO trains [`crate::learned_cost::LearnedCostStore`] —
/// a small KAN correction curve per op-kind — so a bias observed here nudges
/// [`crate::cost::ModalityCardinality::rows_out`]'s estimate on every LATER op and every
/// LATER query, not just this one query's reactive re-plan. See `crate::learned_cost`'s
/// module doc for the design and its queryable-artifact surface.
pub struct SerialDriver;

impl Driver for SerialDriver {
    fn run(&self, ops: &[Op], ctx: &PlanCtx) -> Result<RowSet, String> {
        run_with_adaptive_reopt(ops, ctx, apply)
    }
}

/// Apply `ops[at]` (== `op`) through the driver's `step`, except that a vector `Rank`
/// immediately followed by `Limit k` runs as one top-`k` rank (EH-565): only the top `k`
/// is ever read, so a large candidate set may take the filtered-ANN path instead of
/// scoring every candidate.
fn step_at<F>(
    ops: &[Op],
    at: usize,
    op: &Op,
    cur: RowSet,
    ctx: &PlanCtx,
    step: &mut F,
) -> Result<RowSet, String>
where
    F: FnMut(&Op, RowSet, &PlanCtx) -> Result<RowSet, String>,
{
    match vector_rank::rank_then_limit(ops, at) {
        Some((query, k)) => vector_rank::rank_limit(ctx, query, cur, k),
        None => step(op, cur, ctx),
    }
}

/// The adaptive-reoptimization runtime-feedback loop (CONCEPT:MEDULLA-KG.query.adaptive-reoptimization) —
/// factored out of [`SerialDriver::run`] so [`crate::runtime::ParallelDriver`]'s physical
/// driver (L35, `par-runtime`) runs the IDENTICAL policy instead of a re-implemented copy.
/// `step` applies ONE op to the current [`RowSet`] — the only thing that differs between the
/// two physical drivers (a plain serial [`apply`] here, vs the parallel driver's
/// morsel-aware `exec_op` + spill accounting) — everything else (the divergence check, the
/// `reoptimize_remaining` tail-splice, the kill-switch fallback) is shared verbatim, so the
/// two drivers can never drift out of sync on WHEN/HOW re-optimization triggers.
///
/// Gated off the SAME `MEDULLA_COST_OPT` kill-switch ([`crate::optimizer::enabled`])
/// as `plan_optimize`: disabled ⇒ a plain left fold over `step`, byte-for-byte the pre-
/// optimizer behavior for BOTH drivers.
pub(crate) fn run_with_adaptive_reopt<F>(
    ops: &[Op],
    ctx: &PlanCtx,
    mut step: F,
) -> Result<RowSet, String>
where
    F: FnMut(&Op, RowSet, &PlanCtx) -> Result<RowSet, String>,
{
    // MEDULLA-FEDERATED-QUERY-R731: one meter over every executed stage's output rows; an
    // interactive run refuses the moment the sum passes its bound.
    let mut touched = 0_usize;
    let mut step = move |op: &Op, cur: RowSet, ctx: &PlanCtx| -> Result<RowSet, String> {
        let out = step(op, cur, ctx)?;
        touched = touched.saturating_add(out.len());
        ctx.budget.check_interactive(touched)?;
        Ok(out)
    };
    if !crate::optimizer::enabled() {
        // The global cost-optimizer kill-switch also disables the runtime feedback
        // loop below — byte-for-byte the pre-optimizer left fold.
        let mut cur = RowSet::new();
        for (at, op) in ops.iter().enumerate() {
            let started = std::time::Instant::now();
            cur = step_at(ops, at, op, cur, ctx, &mut step)?;
            if let Some(recorder) = &ctx.op_costs {
                recorder.record(op, 0.0, elapsed_us(started));
            }
        }
        return Ok(cur);
    }

    use crate::cost::{Cardinality, ModalityCardinality, PlanStats};

    let card = ModalityCardinality::new(PlanStats::collect(ctx));
    let mut cur = RowSet::new();
    let mut estimated_in = 0.0_f64;
    // The not-yet-executed op list — `reoptimize_remaining` may replace its TAIL
    // (everything after the op about to run) each iteration, so this can grow/shrink
    // in content (never in a way that changes correctness — see the doc above) across
    // the loop, unlike the plain `ops` slice.
    let mut remaining: Vec<Op> = ops.to_vec();
    let mut i = 0;
    while i < remaining.len() {
        let op = remaining[i].clone();
        let estimated_out = card.rows_out(&op, estimated_in, ctx);
        let started = std::time::Instant::now();
        cur = step_at(&remaining, i, &op, cur, ctx, &mut step)?;
        if let Some(recorder) = &ctx.op_costs {
            recorder.record(&op, estimated_out, elapsed_us(started));
        }
        let actual_out = cur.len() as f64;

        // Learned-cost online training (CONCEPT:MEDULLA-KG.query.adaptive-reoptimization, W4.12
        // phase 2, opt-in): feed this op's real (static-estimate, actual) pair to the
        // per-op-kind KAN correction so a bias learned HERE nudges every FUTURE
        // `rows_out` call — this query's later ops and every later query — see
        // `crate::learned_cost`'s module doc. Trains on `static_rows_out`, never on
        // `estimated_out` above (which may already be corrected when the flag is on),
        // so the curve fits the TRUE static-model bias instead of recursively
        // correcting its own output. A cheap recompute of a pure function, paid only
        // when the opt-in flag is actually on.
        #[cfg(feature = "learned-cost")]
        if crate::learned_cost::enabled() {
            if let Some(kind) = crate::learned_cost::op_kind(&op) {
                let raw_estimate = card.static_rows_out(&op, estimated_in, ctx);
                crate::learned_cost::LearnedCostStore::global().observe(
                    kind,
                    raw_estimate,
                    actual_out,
                );
            }
        }

        // `reopt` stays `false` for the last op (no tail left to re-cost) and whenever
        // `reoptimize_remaining` takes its below-threshold no-op path; it flips `true`
        // only on a genuine re-order — a plain slice compare against the borrowed
        // pre-splice tail, no extra clone, so this costs nothing beyond the tracing
        // event itself.
        let mut reopt = false;
        if i + 1 < remaining.len() {
            let tail = crate::optimizer::reoptimize_remaining(
                &remaining[i + 1..],
                estimated_out,
                actual_out,
                &card,
                ctx,
            );
            reopt = remaining[i + 1..] != tail[..];
            remaining.splice(i + 1.., tail);
        }
        tracing::debug!(
            op = ?op,
            estimate = estimated_out,
            actual = actual_out,
            reopt,
            "adaptive-reopt per-op cardinality check (CONCEPT:MEDULLA-KG.query.adaptive-reoptimization)"
        );
        estimated_in = actual_out;
        i += 1;
    }
    Ok(cur)
}

/// Ergonomic `plan.execute(&ctx)` over the foreign [`Plan`] wire DTO (the orphan
/// rule forbids an inherent method; an extension trait is the idiomatic way to hang
/// behavior on a type from another crate).
pub trait PlanExt {
    fn execute(&self, ctx: &PlanCtx) -> Result<RowSet, String>;
}

impl PlanExt for Plan {
    fn execute(&self, ctx: &PlanCtx) -> Result<RowSet, String> {
        execute(self, ctx)
    }
}

/// GRAPH TRAVERSE (CONCEPT:MEDULLA-KG.query.exec-arm-dispatch) — petgraph BFS over the `GraphView`
/// topology for `min..=max` hops of relationship `rel`, seeded by the current candidate ids.
/// The behavior-identical extraction of the `Op::Traverse` arm so [`apply`] is a thin
/// dispatch table (Lane 0 de-conflict); the BFS itself lives in [`bfs_reached`].
fn traverse_op(
    ctx: &PlanCtx,
    rel: &str,
    min: usize,
    max: usize,
    input: RowSet,
) -> Result<RowSet, String> {
    let reached = bfs_reached_bounded(
        ctx.view,
        &input.ids(),
        rel,
        min,
        max,
        ctx.as_of_pin,
        &ctx.budget,
    )?;
    Ok(RowSet::from_ids(reached))
}

/// RANK (vector-from-text, CONCEPT:MEDULLA-KG.compute.no-embedder-bound-op) — the UQL `RANK BY ~ "text"`
/// NL→vector seam. Resolve the text to a query vector via the server-side embedder bound on
/// the ctx, then kNN-rank the candidate set exactly like [`rank_op`]. With NO embedder bound
/// this is a clean typed error (never a panic) — the documented "no embedder bound" behavior.
/// The behavior-identical extraction of the `Op::RankEmbed` arm (Lane 0 de-conflict) so
/// [`apply`] is a thin dispatch table.
fn rank_embed_op(ctx: &PlanCtx, text: &str, input: RowSet) -> Result<RowSet, String> {
    let embedder = ctx.embedder.ok_or_else(|| {
        format!(
            "RANK BY ~ \"{text}\": no server-side text embedder is bound on this \
             query (bind one via PlanCtx::with_embedder, or pass an inline literal \
             vector `RANK BY ~[…]`)"
        )
    })?;
    let query = embedder.embed(text)?;
    if let Some(recorder) = &ctx.encoding_recorder {
        recorder.record(text);
    }
    rank_op(ctx, &query, input)
}

/// UDF (WASM): transform the current `RowSet` through a registered, SANDBOXED wasm
/// function (CONCEPT:MEDULLA-KG.query.rowset-execution). Serializes the input rows `[(id, score?), …]` to
/// MessagePack, runs the UDF `id` under fuel + memory limits with NO host caps, and
/// deserializes the SAME-shape output rows back into the pipeline. A registry-less ctx
/// or an unknown UDF id errs (a UDF must be registered to run). The bytes contract is
/// the engine's — a UDF reads `Vec<(String, Option<f32>)>` and returns the same.
#[cfg(feature = "wasm-udf")]
fn udf_transform(ctx: &PlanCtx, input: &RowSet, id: &str) -> Result<RowSet, String> {
    let Some(registry) = ctx.udf else {
        return Err("Udf op requires a UDF registry on the PlanCtx (none attached)".into());
    };
    let rows: Vec<(String, Option<f32>)> = input
        .rows()
        .iter()
        .map(|r| (r.id.clone(), r.score))
        .collect();
    let payload = rmp_serde::to_vec_named(&rows).map_err(|e| format!("udf input encode: {e}"))?;
    let out = registry.run(id, &payload).map_err(|e| e.to_string())?;
    let out_rows: Vec<(String, Option<f32>)> = medulla_types::msgpack::decode_bounded(
        &out,
        medulla_types::msgpack::MsgpackLimits::new(
            medulla_types::msgpack::MAX_PROPERTY_BYTES,
            medulla_types::msgpack::MAX_PROPERTY_ITEMS,
            medulla_types::msgpack::DEFAULT_MAX_DEPTH,
        ),
    )
    .map_err(|_| "udf output decode failed".to_string())?;
    Ok(RowSet::from_rows(out_rows))
}

/// RANK (lexical, BM25): re-order the candidate set by BM25 relevance to `query`.
/// With no text index configured the result is empty (degrade, never err), mirroring
/// `Rank` over an empty embedding store.
///
/// **Evaluated within the candidate set** (EH-532, CONCEPT:MEDULLA-KG.query.filtered-text-search):
/// the index scores only the incoming candidates, so every candidate that matches
/// `query` is returned in full-corpus BM25 order. It replaces a global top-`n` over-fetch
/// intersected with the candidates, which dropped candidates that ranked behind more than
/// `n` non-candidates — a filtered text query returned 4–8 of its 10 correct hits.
#[cfg(feature = "text")]
fn rank_text(ctx: &PlanCtx, input: &RowSet, query: &str) -> RowSet {
    let Some(index) = ctx.text else {
        return RowSet::new();
    };
    // MEDULLA-FEDERATED-QUERY-R040.1.3: the text leg ranks the same constrained set the
    // vector leg does.
    let candidates: Vec<&str> = vector_rank::eligible_ids(ctx, input).into_iter().collect();
    let scored: Vec<(String, f32)> = index
        .search_within(query, &candidates, candidates.len())
        .into_iter()
        .map(|hit| (hit.id, hit.score))
        .collect();
    RowSet::from_scored(scored)
}

/// FUSE (hybrid): run each of the N SUB-PLAN `branches` over the SAME `input` seed
/// (snapshot-isolated, same `ctx`), then reciprocal-rank-fuse their ranked id lists
/// into one RowSet (CONCEPT:AU-KG.query.text-spatial-time / KG-2.253). Each branch is a normal `Vec<Op>`
/// plan, so the canonical tri-modal hybrid is `[[Rank{vec}], [RankText{q}],
/// [RankNodeDistance{c}]]`, but any number of ranking sub-plans compose. RRF fuses the
/// RANKS (not the incomparable cosine/BM25/distance scales), so a doc strong across
/// MORE branches out-ranks one strong in only one — the property that makes the fused
/// query beat any single branch alone.
#[cfg(feature = "text")]
fn fuse_rrf(ctx: &PlanCtx, input: &RowSet, branches: &[Vec<Op>], k: f32) -> Result<RowSet, String> {
    let mut ranked: Vec<Vec<String>> = Vec::with_capacity(branches.len());
    for branch in branches {
        let mut cur = input.clone();
        for op in branch {
            cur = apply(op, cur, ctx)?;
        }
        ranked.push(cur.ids());
    }
    let k = if k > 0.0 { k } else { medulla_text::RRF_K };
    let refs: Vec<&[String]> = ranked.iter().map(|v| v.as_slice()).collect();
    // MEDULLA-FEDERATED-QUERY-R040.1.3: a branch that ranks without a vector or text leg
    // (a distance rank) is still held to the hard constraints.
    let fused: Vec<(String, f32)> = medulla_text::rrf_fuse(&refs, k)
        .into_iter()
        .filter(|(id, _)| ctx.constraints.as_ref().is_none_or(|set| set.contains(id)))
        .collect();
    // MEDULLA-FEDERATED-QUERY-R040.2.3: topic fusion follows the rank fusion; the topics are
    // weighed against the query vector of the first vector branch.
    if ctx.topic_policy.is_some() {
        let query = branches
            .iter()
            .flatten()
            .find_map(|op| match op {
                Op::Rank { query } => Some(query.as_slice()),
                _ => None,
            })
            .ok_or_else(|| {
                topic::TopicRefusal::BackendUnavailable(
                    "topic fusion over a fused rank needs a vector branch to weigh the topics against"
                        .to_string(),
                )
                .to_string()
            })?;
        let (fused, receipt) = topic::fuse_ranked(ctx, query, fused)?;
        return Ok(RowSet::from_scored(fused).with_topic_receipt(receipt));
    }
    Ok(RowSet::from_scored(fused))
}

/// SOURCE **or** FILTER (OWL, CONCEPT:MEDULLA-KG.query.native-time-series) — dispatches on whether `input` carries
/// rows. With an EMPTY input it is a pure SOURCE (today's behavior, unchanged): every
/// OWL-inferred, confidence-scored member of `target_class` seeds the RowSet. With a
/// NON-EMPTY input it acts MID-PIPELINE as a confidence-preserving FILTER: keep only the
/// incoming rows that are ALSO inferred members, preserving the incoming order/scores via
/// [`RowSet::intersect_keep_order`] — the SAME idiom `as_of_filter` uses. That makes
/// `Rank → Reason → Traverse` legal: reasoning narrows a vector-ranked candidate set in
/// the middle of a plan, not only as a leaf source. The reasoner runs identically either
/// way; only the compose step differs, so the empty-input path is byte-for-byte the old
/// `reason_source`.
#[cfg(feature = "owl")]
fn reason_op(
    view: &GraphView,
    // CONCEPT:MEDULLA-KG.query.reason-decay-in-plan — the ctx's `(now, half_life)` decay context, so
    // the inferred-membership scores are Ebbinghaus-decayed IN-PLAN. `None` ⇒ decay-neutral.
    decay: Option<(u64, f64)>,
    input: RowSet,
    target_class: &str,
    ontology: &str,
) -> Result<RowSet, String> {
    if input.is_empty() {
        return reason_source(view, decay, target_class, ontology);
    }
    let inferred = reason_source(view, decay, target_class, ontology)?;
    let keep = inferred.id_set();
    Ok(input.intersect_keep_order(&keep))
}

/// SOURCE (OWL): the individuals the native OWL 2 reasoner INFERS to be members of
/// `target_class` (CONCEPT:MEDULLA-KG.ontology.concept-12), confidence-scored — see
/// [`reason::ReasonMembership`], which `WITH PROOF` reuses to explain each membership.
#[cfg(feature = "owl")]
fn reason_source(
    view: &GraphView,
    decay: Option<(u64, f64)>,
    target_class: &str,
    ontology: &str,
) -> Result<RowSet, String> {
    Ok(reason::ReasonMembership::of(view, decay, target_class, ontology)?.members())
}

/// SOURCE (SPARQL): the node bindings of `var` in the SPARQL `query` over the view
/// (CONCEPT:MEDULLA-KG.ontology.concept-12) — a SPARQL-selected candidate set as a RowSet. Only resource
/// (node) bindings become ids; literal bindings are skipped (an id set is node ids).
#[cfg(feature = "owl")]
fn sparql_source(view: &GraphView, query: &str, var: &str) -> Result<RowSet, String> {
    let res = medulla_rdf::sparql::execute(
        &medulla_rdf::sparql::Dataset::new(view, Vec::new()),
        query,
        &medulla_rdf::sparql::Projection::raw(),
        None,
    )?
    .into_table();
    // MEDULLA-FEDERATED-QUERY-R721.2: the RDF modality's output folds into the RowSet
    // through its `ModalityContract`; only resource bindings are rows.
    let nodes: Vec<(String, &medulla_rdf::sparql::Binding)> = res
        .solutions
        .iter()
        .filter_map(|sol| {
            let b = sol.get(var)?;
            Some((b.node_key()?, b))
        })
        .collect();
    let values: Vec<(&str, &dyn medulla_modality::ModalityContract)> = nodes
        .iter()
        .map(|(id, b)| (id.as_str(), *b as &dyn medulla_modality::ModalityContract))
        .collect();
    crate::modality_fold::fold_modality(RDF_STORAGE_KIND, &values).map_err(|e| e.to_string())
}

/// The `ModalityContract::storage_kind` of the RDF modality (`PlanModality::Rdf`).
#[cfg(feature = "owl")]
const RDF_STORAGE_KIND: &str = "rdf";

/// Every node in `view` that carries `label` (see [`scan_label`]), paired with its
/// decoded property object. The one label filter every label/layer source shares.
fn labelled_nodes<'a>(
    view: &'a GraphView,
    label: &'a str,
) -> impl Iterator<Item = (&'a String, serde_json::Value)> + 'a {
    view.node_properties.iter().filter_map(move |(id, blob)| {
        let v = medulla_types::msgpack::decode_property_value(blob.as_slice()).ok()?;
        medulla_graph_core::graph::node_carries_label(&v, label).then_some((id, v))
    })
}

/// SOURCE: all node ids that carry `label` — under `type`, `node_type` or
/// `label`, or in the `labels` array — exactly the set the engine's label
/// index files them under (`medulla_graph_core::graph::node_carries_label`). Writers
/// store `node_type`, so matching `type` alone returned no rows for them.
///
/// A scan is an unranked source, so the underlying `GraphView` map's discovery order
/// is not part of its contract.  Canonicalizing the ids here makes `Scan -> Limit`
/// reproducible for local and distributed plans alike; the exchange wire therefore
/// carries this same producer order instead of inventing a different remote order.
fn scan_label(view: &GraphView, label: &str) -> RowSet {
    let mut ids: Vec<String> = labelled_nodes(view, label)
        .map(|(id, _)| id.clone())
        .collect();
    ids.sort_unstable();
    RowSet::from_ids(ids)
}

// ── the temporal AS OF leg — bi-temporal point-in-time filter (KG-2.250) ────────

/// MEDULLA-DURABLE-KERNEL-R079: the instants a plan's `AS OF` stages pin, one per axis.
/// An edge is visible when its windows (assembled by
/// [`medulla_epistemic::BiTemporalRecord::from_properties`]) are live at every
/// pinned instant; an axis with no pin is not filtered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AsOfPin {
    pub valid: Option<u64>,
    pub tx: Option<u64>,
}

impl AsOfPin {
    /// The pin of a plan's `AS OF` stages (the last stage of an axis wins); `None`
    /// when the plan has none.
    pub fn of_ops<'o>(ops: impl Iterator<Item = &'o Op>) -> Option<Self> {
        let mut pin = Self::default();
        let mut any = false;
        for op in ops {
            if let Op::AsOf { ts, axis } = op {
                let ts = Some(ts.max(0.0) as u64);
                match axis {
                    TimeAxis::Valid => pin.valid = ts,
                    TimeAxis::Transaction => pin.tx = ts,
                }
                any = true;
            }
        }
        any.then_some(pin)
    }

    /// Whether an edge version with these stored properties is visible under the pin.
    pub fn admits(&self, properties: &serde_json::Map<String, serde_json::Value>) -> bool {
        medulla_epistemic::BiTemporalRecord::from_properties(properties)
            .live_at(self.valid, self.tx)
    }
}

/// An optional pin admits an edge version; no pin admits every version.
pub(crate) fn pin_admits(
    pin: Option<AsOfPin>,
    properties: &serde_json::Map<String, serde_json::Value>,
) -> bool {
    pin.is_none_or(|p| p.admits(properties))
}

/// True when the fact in `blob` is live at instant `ts` on the chosen timeline.
/// Half-open window `[from, until)` in epoch seconds: a missing `from` means
/// "has always been" (0); a missing `until` means "still current" (open). Decodes
/// the SAME blob `scan_label` reads — dep-free, so the time path runs in the Pi tier.
fn live_at(blob: &[u8], ts: u64, from_key: &str, until_key: &str) -> bool {
    let Ok(v) = medulla_types::msgpack::decode_property_value(blob) else {
        return false;
    };
    let from = v.get(from_key).and_then(|x| x.as_u64()).unwrap_or(0);
    let until = v.get(until_key).and_then(|x| x.as_u64());
    from <= ts && until.is_none_or(|u| ts < u)
}

/// Narrow `input` to rows live at `ts` on the `axis` timeline (CONCEPT:AU-KG.compute.kg-2).
/// Order-preserving (a vector-`Rank`-then-`AS OF` plan stays ranked, via
/// [`RowSet::intersect_keep_order`]). When `input` is empty the op acts as a source,
/// yielding every node live at `ts`.
fn as_of_filter(view: &GraphView, input: RowSet, ts: f64, axis: TimeAxis) -> RowSet {
    let ts = ts.max(0.0) as u64;
    let (from_key, until_key) = match axis {
        TimeAxis::Valid => ("valid_from", "valid_until"),
        TimeAxis::Transaction => ("tx_from", "tx_to"),
    };
    if input.is_empty() {
        let ids = view
            .node_properties
            .iter()
            .filter(|(_, blob)| live_at(blob.as_slice(), ts, from_key, until_key))
            .map(|(id, _)| id.clone());
        return RowSet::from_ids(ids);
    }
    let kept: HashSet<&str> = input
        .rows()
        .iter()
        .filter(|r| {
            view.node_properties
                .get(r.id.as_str())
                .is_some_and(|b| live_at(b.as_slice(), ts, from_key, until_key))
        })
        .map(|r| r.id.as_str())
        .collect();
    input.intersect_keep_order(&kept)
}

// ── the WINDOW physical fns — modality availability lives HERE, not in the driver loop ──

/// WINDOW physical op (CONCEPT:MEDULLA-KG.query.driver-modality-fn) — the `Op::Window`
/// modality-availability boundary. With `timeseries` it runs the native tumbling-MEAN
/// windowed aggregate ([`window_aggregate`]); without it the op passes the rows through
/// unchanged. Keeping the `#[cfg]` in the PHYSICAL fn (not as a fallback arm in [`apply`])
/// is Lane B's rule: the driver loop carries ONE arm per op, and a modality's absence
/// degrades inside its own fn — so a non-timeseries build's plan still runs, byte-for-byte
/// the prior pass-through.
#[cfg(feature = "timeseries")]
fn window_op(ctx: &PlanCtx, input: RowSet, secs: f64) -> RowSet {
    window_aggregate(ctx.view, input, secs, medulla_tsdb::query::Agg::Mean)
}
#[cfg(not(feature = "timeseries"))]
fn window_op(_ctx: &PlanCtx, input: RowSet, _secs: f64) -> RowSet {
    input
}

/// WINDOW-with-aggregate physical op (CONCEPT:MEDULLA-KG.query.driver-modality-fn) — the
/// `Op::WindowAgg` modality-availability boundary, mirroring [`window_op`]: with `timeseries`
/// it resolves the `agg` selector ([`parse_window_agg`]) and runs the SAME tumbling windower;
/// without it the op passes the rows through unchanged.
#[cfg(feature = "timeseries")]
fn window_agg_op(ctx: &PlanCtx, input: RowSet, secs: f64, agg: &str) -> RowSet {
    window_aggregate(ctx.view, input, secs, parse_window_agg(agg))
}
#[cfg(not(feature = "timeseries"))]
fn window_agg_op(_ctx: &PlanCtx, input: RowSet, _secs: f64, _agg: &str) -> RowSet {
    input
}

// ── the TIME WINDOW leg — native medulla-tsdb windowed aggregate (CONCEPT:MEDULLA-KG.query.streaming-execution) ─────

/// TIME (`WINDOW <dur> [agg]`): a REAL tumbling windowed aggregate over the input
/// RowSet's `(ts, value)` rows, replacing the pass-through seam (CONCEPT:MEDULLA-KG.query.streaming-execution /
/// MEDULLA-413 / MEDULLA-414). Two row shapes are consumed, in this order:
///
///  1. **A graph-node row** — `view.node_properties` has the row's `id`. The event time
///     is read from that node's `valid_from` property blob (exactly as `Op::AsOf`'s Valid
///     axis; see [`live_at`]), the value from the row's carried `score` (what `Op::Rank`
///     produces), falling back to a numeric `value` property so a STANDALONE `Window`
///     over graph nodes (no preceding `Rank`) still aggregates. This path is byte-for-byte
///     the prior behavior.
///  2. **A time-series SOURCE row** — the row's `id` is NOT a graph node but is a series
///     row id (`series@ts`, EH-521) or a bare integer ts, and carries a value. This is
///     exactly what `Op::TsScan` (`series@ts`, exact value channel `v0`) and a prior
///     `Op::Window` (bare bucket start, `score`) emit. Adding this
///     path is CONCEPT:MEDULLA-KG.compute.tsscan-series-window-60s — it makes `TsScan(series) → Window(secs)` actually
///     consume the tsdb series and produce windowed aggregates (before, a TsScan row's
///     numeric id was not a node, so every row was dropped and the window was empty).
///
/// The resolved `(ts, value)` pairs become `medulla_tsdb::Point`s, are ts-sorted (RowSet order
/// is rank/discovery order, but `time_bucket` needs a sorted series), and are fed to the
/// engine's Pi-path `time_bucket` primitive (`medulla_tsdb::query` — no DataFusion) with
/// `width = secs` and the caller's [`Agg`] (`Op::Window` ⇒ `Mean`; `Op::WindowAgg` ⇒ the
/// selected aggregate). Each non-empty bucket becomes one output row — `id` = the
/// bucket's aligned start, `score` = the aggregate — so a downstream `Limit`/`Rank`
/// composes over the windowed series. `secs <= 0`, or no timed-and-valued rows, yields an
/// empty RowSet (degrade, never err — mirroring `Rank` over an empty store).
#[cfg(feature = "timeseries")]
fn window_aggregate(
    view: &GraphView,
    input: RowSet,
    secs: f64,
    agg: medulla_tsdb::query::Agg,
) -> RowSet {
    use medulla_tsdb::point::Point;
    use medulla_tsdb::query::time_bucket;

    let width = secs.max(0.0) as i64;
    let mut pts: Vec<Point> = input
        .rows()
        .iter()
        .filter_map(|r| match view.node_properties.get(r.id.as_str()) {
            // (1) GRAPH-NODE row — ts from `valid_from`, value from `score`|`value` prop.
            // Byte-for-byte the prior behavior (a present node without a valid ts/value is
            // still dropped here, never reinterpreted as a ts).
            Some(blob) => {
                let v = medulla_types::msgpack::decode_property_value(blob.as_slice()).ok()?;
                let ts = v.get("valid_from").and_then(|x| x.as_i64())?;
                let value = r
                    .score
                    .map(|s| s as f64)
                    .or_else(|| v.get("value").and_then(|x| x.as_f64()))?;
                Some(Point::single(ts, value))
            }
            // (2) TIME-SERIES SOURCE row (`Op::TsScan`/`Op::Window` output) — the id IS the
            // ts, the score IS the value. Only reached when the id is not a graph node.
            // `Op::TsScan` emits medulla-tsdb NANOSECOND timestamps, but a `WINDOW <secs>` width
            // is in SECONDS (the unit graph-node `valid_from` / `Op::AsOf` use), so the ts
            // is normalized ns → s here — both sources then bucket consistently, and the
            // emitted bucket-start ids are in the same (second) unit as the width.
            None => {
                let (_, ts_ns) = crate::rowset::parse_series_row_id(&r.id)?;
                let value = input
                    .value(&r.id, "v0")
                    .or_else(|| r.score.map(f64::from))?;
                Some(Point::single(ts_ns / 1_000_000_000, value))
            }
        })
        .collect();
    pts.sort_by_key(|p| p.ts);
    let scored = time_bucket(&pts, width, agg)
        .into_iter()
        .map(|b| (b.bucket_start.to_string(), b.value as f32));
    RowSet::from_scored(scored)
}

/// Resolve a UQL/wire `WINDOW … <agg>` selector string to an medulla-tsdb [`Agg`]
/// (CONCEPT:MEDULLA-KG.compute.trailing-aggregate-selector-lowers). Case-insensitive; an unknown selector defaults to `Mean` (so a
/// forward-compat or mistyped selector degrades to the canonical aggregate rather than
/// erroring).
#[cfg(feature = "timeseries")]
fn parse_window_agg(agg: &str) -> medulla_tsdb::query::Agg {
    use medulla_tsdb::query::Agg;
    match agg.to_ascii_lowercase().as_str() {
        "sum" => Agg::Sum,
        "min" | "minimum" => Agg::Min,
        "max" | "maximum" => Agg::Max,
        "count" => Agg::Count,
        "first" => Agg::First,
        "last" => Agg::Last,
        // "mean" | "avg" | "average" and anything unknown ⇒ the canonical aggregate.
        _ => Agg::Mean,
    }
}

// ── the sensor-fusion leg — native medulla-tsdb ASOF alignment (CONCEPT:MEDULLA-KG.query.multi-rate-sensor-stream) ───────

/// FUSE (multimodal sensor fusion): time-align N heterogeneous sensor `streams` to ONE
/// common clock and emit fused multi-channel rows (CONCEPT:MEDULLA-KG.query.multi-rate-sensor-stream). Each named stream is
/// a node LAYER (matched on the `type` property, exactly as [`scan_label`]) whose nodes
/// carry a `valid_from` event time (ns, the same column `Op::AsOf`/`Op::Window` read) and
/// EITHER a numeric `value` (a scalar reading) OR an opaque tensor-frame reference in a
/// `tensor`/`frame` string property (an MEDULLA-085 camera/LiDAR blob id, carried through
/// untouched). The resolved, ts-sorted per-stream samples feed medulla-tsdb's Pi-path
/// `sensor_fuse` (`medulla_tsdb::query` — no DataFusion), which reuses the ASOF backward-join to
/// carry each stream's latest sample at-or-before every reference instant within
/// `tolerance_ns` (`0` ⇒ exact-instant matches only). Each fused instant becomes one output
/// row — `id` = the aligned ts, `score` = the count of PRESENT (non-gap) channels — so a
/// downstream `Limit`/`Rank` composes over the fused series. No timed streams ⇒ an empty
/// RowSet (degrade, never err — mirroring `window_aggregate`).
#[cfg(feature = "timeseries")]
fn sensor_fuse_op(view: &GraphView, streams: &[String], tolerance_ns: u64) -> RowSet {
    use medulla_tsdb::query::{sensor_fuse, Cell, Sample, SeriesRef};

    // Resolve each named stream (a node layer / `type`) into a ts-sorted sample series.
    let series: Vec<SeriesRef> = streams
        .iter()
        .map(|name| {
            let mut samples: Vec<Sample> = Vec::new();
            for (_, v) in labelled_nodes(view, name.as_str()) {
                let Some(ts) = v.get("valid_from").and_then(|x| x.as_i64()) else {
                    continue;
                };
                // Scalar reading, else an opaque tensor/frame blob reference.
                let cell = if let Some(val) = v.get("value").and_then(|x| x.as_f64()) {
                    Cell::Scalar(val)
                } else if let Some(r) = v
                    .get("tensor")
                    .or_else(|| v.get("frame"))
                    .and_then(|x| x.as_str())
                {
                    Cell::Blob(r.to_string())
                } else {
                    continue;
                };
                samples.push(Sample { ts, cell });
            }
            samples.sort_by_key(|s| s.ts);
            SeriesRef {
                name: name.clone(),
                samples,
            }
        })
        .collect();

    let scored = sensor_fuse(&series, Some(tolerance_ns as i64))
        .into_iter()
        .map(|row| {
            let present = row.channels.iter().filter(|c| c.is_some()).count();
            (row.ts.to_string(), present as f32)
        });
    RowSet::from_scored(scored)
}

// ── the declared-clock fusion leg — medulla-tsdb alignment + medulla-tensor stacking ───────────
// (CONCEPT:MEDULLA-KG.query.multi-rate-sensor-stream)

/// Resolve ONE sensor layer off the snapshot into its ts-sorted SCALAR series — the
/// interpolable half of what [`sensor_fuse_op`] resolves. A node belongs to the layer when
/// its `type` property matches (exactly as [`scan_label`]); it contributes a sample when it
/// carries BOTH a `valid_from` event time (ns) and a numeric `value`.
///
/// Deliberately scalar-only: unlike the ASOF/union-clock `Op::SensorFuse`, which can carry an
/// opaque tensor-frame blob reference forward untouched, a DECLARED-clock resample has to
/// produce a reading AT an instant no sample sits on — `Nearest` can only pick, but `Linear`
/// must arithmetically blend, and an opaque blob id cannot be blended. A blob-only layer
/// therefore resolves to NO samples and fuses as an all-gap channel, which the validity mask
/// reports honestly rather than silently degrading interpolation to a hold.
#[cfg(feature = "timeseries")]
fn scalar_stream_points(view: &GraphView, layer: &str) -> Vec<medulla_tsdb::point::Point> {
    let mut points: Vec<medulla_tsdb::point::Point> = Vec::new();
    for (_, v) in labelled_nodes(view, layer) {
        let Some(ts) = v.get("valid_from").and_then(|x| x.as_i64()) else {
            continue;
        };
        let Some(value) = v.get("value").and_then(|x| x.as_f64()) else {
            continue;
        };
        points.push(medulla_tsdb::point::Point::single(ts, value));
    }
    points.sort_by_key(|p| p.ts);
    points
}

/// The `[T × C]` value + validity buffers of a fused frame, or `None` if either tensor is
/// not the dtype `medulla_tensor::fusion::fuse_aligned` builds (it always is — this keeps the
/// projection total instead of panicking on a shape it did not construct).
#[cfg(feature = "timeseries")]
fn fused_buffers(fused: &medulla_tensor::FusedFrame) -> Option<(&[f64], &[u8])> {
    match (&fused.frame.data, &fused.mask.data) {
        (medulla_tensor::Buffer::F64(frame), medulla_tensor::Buffer::U8(mask)) => {
            Some((frame.as_slice(), mask.as_slice()))
        }
        _ => None,
    }
}

/// Project a fused `[T × C]` frame to one row per CLOCK INSTANT: `id` = the instant ts,
/// `score` = the PRIMARY channel's (stream 0) fused reading, `None` where that channel
/// gapped. An instant at which EVERY channel is a gap emits no row — the validity mask is
/// what decides emission, so a grid extending past the sample span does not manufacture rows.
#[cfg(feature = "timeseries")]
fn fused_instant_rows(fused: &medulla_tensor::FusedFrame) -> Vec<(String, Option<f32>)> {
    let (t, c) = fused.dims();
    let Some((frame, mask)) = fused_buffers(fused) else {
        return Vec::new();
    };
    let mut rows = Vec::with_capacity(t);
    for ti in 0..t {
        let row = &mask[ti * c..ti * c + c];
        if row.iter().all(|&m| m == 0) {
            continue; // every channel gapped at this instant — no fused reading at all
        }
        let primary = (row[0] == 1).then(|| frame[ti * c] as f32);
        rows.push((fused.grid[ti].to_string(), primary));
    }
    rows
}

/// Project ONE tumbling window to ONE row: `id` = the window START ts, `score` = the MEAN of
/// the PRIMARY channel's valid sub-grid readings inside the window (the `Op::Window` "score =
/// the aggregate (MEAN)" contract, applied to the fused frame), `None` when the primary
/// channel has no valid reading in the window. A window in which EVERY channel is a gap
/// everywhere emits no row.
#[cfg(feature = "timeseries")]
fn fused_window_row(window: &medulla_tensor::WindowFrame) -> Option<(String, Option<f32>)> {
    let (t, c) = window.frame.dims();
    let (frame, mask) = fused_buffers(&window.frame)?;
    if c == 0 || mask.iter().all(|&m| m == 0) {
        return None;
    }
    let mut sum = 0.0f64;
    let mut n = 0usize;
    for ti in 0..t {
        if mask[ti * c] == 1 {
            sum += frame[ti * c];
            n += 1;
        }
    }
    let score = (n > 0).then(|| (sum / n as f64) as f32);
    Some((window.window_start.to_string(), score))
}

/// FUSE (multimodal sensor fusion on a DECLARED clock, CONCEPT:MEDULLA-KG.query.multi-rate-sensor-stream) — the
/// fixed-grid / tumbling-window sibling of [`sensor_fuse_op`].
///
/// `sensor_fuse_op` fuses onto the UNION clock of the samples themselves: the output instants
/// are wherever the sensors happened to fire, and every channel is carried by a backward ASOF
/// hold. THIS op fuses onto the clock the caller DECLARES — a uniform `[from, to)` grid, or
/// MEDULLA-067 tumbling windows — and resamples each stream under its OWN interpolation mode, so a
/// `Linear` channel yields a genuinely interpolated reading at an instant no sample sits on.
/// Those are different semantics, which is why this is a sibling op and not a flag.
///
/// The pipeline is the restored pair, end to end: [`medulla_tsdb::fusion::align_multirate`] does
/// the time half (per-channel `Nearest`/`Linear`/`AsofHold` resample with a staleness bound)
/// and [`medulla_tensor::fusion`] the modality half (stack the aligned channels into a
/// `[timesteps × channels]` `F64` frame + a `U8` validity mask). The RowSet projection reads
/// BOTH tensors — see [`fused_instant_rows`] / [`fused_window_row`].
///
/// `tolerance_ns` is the per-channel staleness bound in ns (`None` = unbounded). A malformed
/// alignment, no streams, or a degenerate clock (`step <= 0`, an empty span) all yield an
/// EMPTY RowSet — degrade, never err, exactly as `sensor_fuse_op` over no timed streams.
#[cfg(feature = "timeseries")]
fn sensor_align_op(
    view: &GraphView,
    streams: &[medulla_query_types::wire::FuseStream],
    clock: &medulla_query_types::wire::FuseClock,
    tolerance_ns: Option<u64>,
) -> RowSet {
    use medulla_query_types::wire::{FuseClock, FuseInterp};
    use medulla_tsdb::fusion::{uniform_grid, InterpMode, StreamSpec};

    let tolerance = tolerance_ns.map(|t| t as i64);
    let specs: Vec<StreamSpec> = streams
        .iter()
        .map(|s| {
            let mode = match s.interp {
                FuseInterp::Nearest => InterpMode::Nearest,
                FuseInterp::Linear => InterpMode::Linear,
                FuseInterp::AsofHold => InterpMode::AsofHold,
            };
            StreamSpec::new(
                s.layer.clone(),
                scalar_stream_points(view, &s.layer),
                mode,
                tolerance,
            )
        })
        .collect();

    let rows: Vec<(String, Option<f32>)> = match clock {
        FuseClock::Uniform {
            from_ns,
            to_ns,
            step_ns,
        } => {
            let grid = uniform_grid(*from_ns, *to_ns, *step_ns);
            match medulla_tensor::fusion::fuse_on_grid(&specs, &grid) {
                Ok(fused) => fused_instant_rows(&fused),
                Err(_) => Vec::new(),
            }
        }
        FuseClock::Tumbling { width_ns, step_ns } => {
            match medulla_tensor::fusion::windowed_fusion(&specs, *width_ns, *step_ns) {
                Ok(windows) => windows.iter().filter_map(fused_window_row).collect(),
                Err(_) => Vec::new(),
            }
        }
    };
    RowSet::from_rows(rows)
}

// ── the time-series SOURCE leg — native medulla-tsdb SeriesStore scan (CONCEPT:MEDULLA-KG.query.native-time-series) ─

// ── graph-native rerankers (CONCEPT:MEDULLA-KG.query.uql-parser-ops) ───────────────────────────────────

/// RANK by inverse shortest-path hop distance from `center` over the topology
/// (Graphiti's `node_distance`). Score `1/(1+hops)`; an unreachable or absent-center
/// candidate scores 0 but is kept (degrade, never err — mirrors `Rank` over an empty
/// store). Unweighted BFS from `center` following OUTGOING edges (the same topology
/// the `Traverse` leg walks). Order follows score desc, ties by id for determinism.
/// BFS hop distances from `center` over the whole topology, following OUTGOING edges.
/// `center` itself is distance 0; unreached nodes are absent from the map.
fn bfs_hop_distances(view: &GraphView, center: &str) -> std::collections::HashMap<String, usize> {
    use petgraph::visit::EdgeRef;
    let mut dist: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let Some(&start) = view.node_map.get(center) else {
        return dist;
    };
    let mut visited: HashSet<petgraph::stable_graph::NodeIndex> = HashSet::new();
    visited.insert(start);
    dist.insert(center.to_string(), 0);
    let mut frontier = vec![start];
    let mut depth = 0usize;
    while !frontier.is_empty() {
        depth += 1;
        let mut next = Vec::new();
        for &node in &frontier {
            for e in view
                .graph
                .edges_directed(node, petgraph::Direction::Outgoing)
            {
                let nbr = e.target();
                if visited.insert(nbr) {
                    dist.entry(view.graph[nbr].clone()).or_insert(depth);
                    next.push(nbr);
                }
            }
        }
        frontier = next;
    }
    dist
}

fn rank_node_distance(view: &GraphView, input: RowSet, center: &str) -> RowSet {
    let candidates = input.id_set();
    if candidates.is_empty() {
        return input;
    }
    let dist = bfs_hop_distances(view, center);
    let scored: Vec<(String, f32)> = input
        .rows()
        .iter()
        .map(|r| {
            let s = match dist.get(&r.id) {
                Some(&h) => 1.0 / (1.0 + h as f32),
                None => 0.0,
            };
            (r.id.clone(), s)
        })
        .collect();
    RowSet::from_scored(sort_by_score_desc(scored))
}

/// RANK by provenance salience: how many edges point AT each candidate (incoming-edge
/// count), normalized to the max in the set (Graphiti's `episode_mentions`). Pure
/// topology, dep-free. Ties broken by id for determinism.
fn rank_mentions(view: &GraphView, input: RowSet) -> RowSet {
    let counts: Vec<(String, f32)> = input
        .rows()
        .iter()
        .map(|r| {
            let c = view
                .node_map
                .get(&r.id)
                .map(|&idx| {
                    view.graph
                        .edges_directed(idx, petgraph::Direction::Incoming)
                        .count()
                })
                .unwrap_or(0);
            (r.id.clone(), c as f32)
        })
        .collect();
    let max = counts.iter().map(|(_, c)| *c).fold(0.0f32, f32::max);
    let scored: Vec<(String, f32)> = counts
        .into_iter()
        .map(|(id, c)| (id, if max > 0.0 { c / max } else { 0.0 }))
        .collect();
    RowSet::from_scored(sort_by_score_desc(scored))
}

/// RANK by Maximal Marginal Relevance (CONCEPT:AU-KG.retrieval.mmr-diversification): greedily re-order the
/// candidates trading off relevance against diversity. Relevance is each row's
/// incoming score (from a prior `Rank`; defaults to a uniform rank-decay when scores
/// are absent). Similarity is cosine over the candidates' stored embeddings. Picks the
/// item maximizing `lambda*rel - (1-lambda)*max_sim_to_selected` each step. `k` caps
/// the output (0 ⇒ all). Candidates with no embedding still participate (sim treated as
/// 0, so they are neither boosted nor penalized for diversity). Degrades to the input
/// order when there are no embeddings at all (never errs).
fn rank_mmr(semantic: &SemanticStore, input: RowSet, lambda: f32, k: usize) -> RowSet {
    let rows = input.rows();
    let n = rows.len();
    if n <= 1 {
        return input;
    }
    let lambda = lambda.clamp(0.0, 1.0);
    // Relevance per row: use the carried score; if a row lacks one, fall back to a
    // position-based decay so earlier (already-ranked) rows are more relevant.
    let rel: Vec<f32> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| r.score.unwrap_or(1.0 / (1.0 + i as f32)))
        .collect();
    let embs: Vec<Option<Vec<f32>>> = rows.iter().map(|r| semantic.get_embedding(&r.id)).collect();
    let limit = if k == 0 { n } else { k.min(n) };

    let mut selected: Vec<usize> = Vec::with_capacity(limit);
    let mut remaining: Vec<usize> = (0..n).collect();
    while selected.len() < limit && !remaining.is_empty() {
        // pick the remaining index with the best MMR score
        let mut best_pos = 0usize;
        let mut best_val = f32::NEG_INFINITY;
        for (pos, &idx) in remaining.iter().enumerate() {
            let max_sim = selected
                .iter()
                .filter_map(|&s| match (&embs[idx], &embs[s]) {
                    (Some(a), Some(b)) => Some(cosine(a, b)),
                    _ => None,
                })
                .fold(0.0f32, f32::max);
            let mmr = lambda * rel[idx] - (1.0 - lambda) * max_sim;
            // tie-break deterministically by id
            if mmr > best_val || (mmr == best_val && rows[idx].id < rows[remaining[best_pos]].id) {
                best_val = mmr;
                best_pos = pos;
            }
        }
        selected.push(remaining.remove(best_pos));
    }
    let out: Vec<(String, f32)> = selected
        .iter()
        .enumerate()
        .map(|(rank, &idx)| (rows[idx].id.clone(), 1.0 / (1.0 + rank as f32)))
        .collect();
    RowSet::from_scored(out)
}

/// Cosine similarity over two equal-length vectors (0 on degenerate input).
fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb: f32 = b.iter().map(|y| y * y).sum::<f32>().sqrt();
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na * nb)
    }
}

/// Stable score-desc sort (ties by id) so a reranker's output is deterministic.
fn sort_by_score_desc(mut scored: Vec<(String, f32)>) -> Vec<(String, f32)> {
    scored.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    scored
}

// ── the FILTER op — relational (DataFusion) + spatial (medulla-geo) preds ─────────────

/// Execute a `Filter` op. Relational preds (`Eq`/`GtNum`/`LtNum`) run through real
/// DataFusion (`sql_filter_ids`), preserving the input order + candidate-set pushdown.
/// Spatial preds (`SpatialWithin`/`SpatialDWithin`, CONCEPT:MEDULLA-KG.ontology.singles-concept) are split OUT and
/// applied per-row by medulla-geo against each row's stored geometry — DataFusion has no
/// spatial. A build without medulla-plan's own `geo` feature has no REAL medulla-geo executor, but
/// (NE-216) `Pred::Spatial*` variants can still be present on the wire (`medulla-types/geo` is
/// requested unconditionally now — see `Cargo.toml`), so such a build errors explicitly on
/// a spatial predicate instead of silently treating it as relational.
fn filter_op(ctx: &PlanCtx, preds: &[Pred], input: RowSet) -> Result<RowSet, String> {
    // Partition per-row preds (spatial via medulla-geo, JSON via medulla-core::jsonpath —
    // CONCEPT:MEDULLA-KG.compute.json-deep-indexing) from relational preds lowered to SQL.
    // DataFusion has neither spatial nor JSONPath, so each is split out and applied
    // per-row against the stored blob. This partition is UNCONDITIONAL (NE-216):
    // `Pred::Spatial*` variants always exist now (see `Cargo.toml`'s `medulla-types`
    // dependency comment), regardless of whether medulla-plan's own `geo` feature — the REAL
    // medulla-geo executor — is enabled, so a spatial predicate must always be recognized and
    // pulled out of `relational` here; whether it can actually be EVALUATED is decided
    // below, at the point it would be applied, not at partition time.
    let mut relational: Vec<Pred> = Vec::with_capacity(preds.len());
    let mut spatial: Vec<Pred> = Vec::new();
    let mut jsonpath: Vec<Pred> = Vec::new();
    for p in preds {
        if crate::pred_eval::is_spatial(p) {
            spatial.push(p.clone());
            continue;
        }
        if is_jsonpath_pred(p) {
            jsonpath.push(p.clone());
            continue;
        }
        relational.push(p.clone());
    }

    // Predicate pushdown across the modality boundary: when the input is already a
    // candidate set (from a prior TRAVERSE/RANK), restrict the relational scan to those
    // ids (`id IN (...)`) instead of the whole graph.
    let restrict: Option<Vec<String>> = if input.is_empty() {
        None
    } else {
        Some(input.ids())
    };
    // ID/POINT-LOOKUP FAST PATH (CONCEPT:MEDULLA-KG.query.point-lookup-fast-path, RANK-10
    // assimilation): a lone equality on the graph's own reserved `id` column is exactly
    // what `sql_filter_ids` below would build as `SELECT id FROM nodes WHERE id =
    // '<value>' [AND id IN (restrict)]` — a full DataFusion parse/plan/execute round
    // trip for what is, structurally, an O(1) `HashMap` membership check. Bypass
    // DataFusion entirely for this exact shape; every other predicate shape (including
    // an equality on a SAME-NAMED ordinary JSON property, which this must never
    // misfire on) still goes through the real SQL leg unchanged.
    let passed = relational_ids(ctx.view, &relational, restrict.as_deref())?;
    // Preserve the input's order (so a vector-first plan stays ranked); if there was no
    // input (Filter is the source), the SQL order is the order.
    let mut out = if input.is_empty() {
        RowSet::from_ids(passed)
    } else {
        let passed_set: HashSet<&str> = passed.iter().map(String::as_str).collect();
        input.intersect_keep_order(&passed_set)
    };

    // Apply each spatial predicate against the stored per-row geometry (order-preserving).
    // A build without medulla-plan's own `geo` feature has no medulla-geo executor even though the
    // `Pred::Spatial*` variant may exist on the wire (NE-216, see the partition comment
    // above) — reject explicitly rather than silently letting `where_clause`'s "1=1"
    // NO-OP stand in as the filtering decision (it never is; this is).
    #[cfg(feature = "geo")]
    for p in &spatial {
        out = spatial_filter(ctx.view, out, p)?;
    }
    #[cfg(not(feature = "geo"))]
    if !spatial.is_empty() {
        return Err(
            "filter predicate requires the geo modality feature, not enabled in this build".into(),
        );
    }
    // Apply each JSONPath predicate against the stored per-row JSON (CONCEPT:MEDULLA-KG.compute.json-deep-indexing),
    // order- and score-preserving — exactly the spatial leg's shape.
    for p in &jsonpath {
        out = jsonpath_filter(ctx.view, out, p)?;
    }
    Ok(out)
}

// ── the document/JSON leg — medulla-core::jsonpath over the GraphView blobs (MEDULLA-084) ──

/// Is `pred` a JSONPath predicate (evaluated per-row by `medulla_graph_core::jsonpath`, NOT lowered
/// to SQL)? (CONCEPT:MEDULLA-KG.compute.json-deep-indexing.)
fn is_jsonpath_pred(pred: &Pred) -> bool {
    matches!(pred, Pred::JsonPath { .. })
}

/// FILTER (document/JSON, CONCEPT:MEDULLA-KG.compute.json-deep-indexing): keep rows whose stored JSON satisfies the
/// JSONPath predicate `pred`. Each row's blob is decoded to a `serde_json::Value` and the
/// path/op is evaluated by `medulla_graph_core::jsonpath` (existence / `->>`-equality / `@>`
/// containment). Rows with no/undecodable blob are dropped. Order- and score-preserving
/// via [`RowSet::intersect_keep_order`] — the same shape as `spatial_filter`.
fn jsonpath_filter(view: &GraphView, input: RowSet, pred: &Pred) -> Result<RowSet, String> {
    use medulla_query_types::wire::JsonPathOp;
    let Pred::JsonPath { path, op } = pred else {
        // Non-JSON preds never reach here (`filter_op` splits them out).
        return Ok(input);
    };
    let keep: HashSet<&str> = input
        .rows()
        .iter()
        .filter(|r| {
            row_value(view, &r.id).is_some_and(|v| match op {
                JsonPathOp::Exists => medulla_graph_core::jsonpath::path_exists(&v, path),
                JsonPathOp::Eq { value } => medulla_graph_core::jsonpath::path_eq(&v, path, value),
                JsonPathOp::Contains { value } => {
                    medulla_graph_core::jsonpath::path_contains(&v, path, value)
                }
            })
        })
        .map(|r| r.id.as_str())
        .collect();
    Ok(input.intersect_keep_order(&keep))
}

/// Decode node `id`'s stored property blob once at the executor's row-reading seam.
fn row_value(view: &GraphView, id: &str) -> Option<serde_json::Value> {
    let blob = view.node_properties.get(id)?;
    medulla_types::msgpack::decode_property_value(blob.as_slice()).ok()
}

// ── the spatial leg — medulla-geo geometry / R-tree over the GraphView blobs (MEDULLA-083) ─

/// SOURCE (spatial): every node in `layer` (matched on the `type` property, exactly as
/// [`scan_label`]) whose stored geometry's bounding box intersects `bbox`, found via
/// medulla-geo's packed Hilbert R-tree (CONCEPT:MEDULLA-KG.ontology.singles-concept).
///
/// L37 (CONCEPT:MEDULLA-KG.storage.incremental-spatial) — when `ctx.spatial` is bound (a served
/// query with a `ServerIndexFactory`-installed `GraphSpatialIndex`, via the
/// `ServedSpatialIndex` adapter), the bbox query pushes straight down into that
/// MAINTAINED persistent index — no per-call rebuild. Otherwise (`ctx.spatial` is
/// `None` — a bare test harness, or a graph created before the factory was wired) this
/// keeps the prior v1 behavior: each node's geometry is read as a WKT string from a
/// conventional `geometry` (or `geom`) property — a dep-free view scan, mirroring how
/// `scan_label`/`as_of_filter` decode the blob — and an EPHEMERAL R-tree is built over
/// the layer's geometries and queried once, exactly as before this fix.
#[cfg(feature = "geo")]
fn spatial_scan(ctx: &PlanCtx, layer: &str, bbox: [f64; 4]) -> RowSet {
    if let Some(src) = ctx.spatial {
        return RowSet::from_ids(src.query_bbox(layer, bbox));
    }
    let view = ctx.view;
    let mut ids: Vec<String> = Vec::new();
    let mut boxes: Vec<(usize, medulla_geo::Bbox)> = Vec::new();
    for (id, v) in labelled_nodes(view, layer) {
        let Some(bb) = geometry_from_value(&v).and_then(|g| g.bbox()) else {
            continue;
        };
        let idx = ids.len();
        ids.push(id.clone());
        boxes.push((idx, bb));
    }
    let rtree = medulla_geo::RTree::build(&boxes);
    let hits = rtree.query_bbox(&medulla_geo::Bbox::from_array(bbox));
    RowSet::from_ids(hits.into_iter().map(|i| ids[i].clone()))
}

/// FILTER (spatial): keep rows whose stored geometry satisfies `pred` (CONCEPT:MEDULLA-KG.ontology.singles-concept for
/// within/dwithin; CONCEPT:MEDULLA-KG.ontology.de-9im-relations for the DE-9IM relations), reading each row's geometry
/// as WKT from the node property named by the pred's `column`. The relation is evaluated
/// as `relation(row_geometry, query_geometry)` — e.g. `SpatialContains` keeps rows whose
/// geometry CONTAINS the query. Rows with no/invalid geometry are dropped. Order- and
/// score-preserving via [`RowSet::intersect_keep_order`].
#[cfg(feature = "geo")]
fn spatial_filter(view: &GraphView, input: RowSet, pred: &Pred) -> Result<RowSet, String> {
    /// The relation to test between the row geometry and the query geometry.
    enum Rel {
        Within,
        DWithin(f64),
        Contains,
        Covers,
        Touches,
        Crosses,
        Overlaps,
        Equals,
        Disjoint,
    }
    let (column, wkt, rel): (&str, &str, Rel) = match pred {
        Pred::SpatialWithin { column, wkt } => (column, wkt, Rel::Within),
        Pred::SpatialDWithin {
            column,
            wkt,
            distance,
        } => (column, wkt, Rel::DWithin(*distance)),
        Pred::SpatialContains { column, wkt } => (column, wkt, Rel::Contains),
        Pred::SpatialCovers { column, wkt } => (column, wkt, Rel::Covers),
        Pred::SpatialTouches { column, wkt } => (column, wkt, Rel::Touches),
        Pred::SpatialCrosses { column, wkt } => (column, wkt, Rel::Crosses),
        Pred::SpatialOverlaps { column, wkt } => (column, wkt, Rel::Overlaps),
        Pred::SpatialEquals { column, wkt } => (column, wkt, Rel::Equals),
        Pred::SpatialDisjoint { column, wkt } => (column, wkt, Rel::Disjoint),
        // Relational preds never reach here (`filter_op` splits them out).
        _ => return Ok(input),
    };
    let query_geom = medulla_geo::parse_wkt(wkt)?;
    let keep: HashSet<&str> = input
        .rows()
        .iter()
        .filter(|r| {
            row_geometry(view, &r.id, column).is_some_and(|g| match rel {
                Rel::Within => medulla_geo::within(&g, &query_geom),
                Rel::DWithin(d) => medulla_geo::distance(&g, &query_geom) <= d,
                Rel::Contains => medulla_geo::contains(&g, &query_geom),
                Rel::Covers => medulla_geo::covers(&g, &query_geom),
                Rel::Touches => medulla_geo::touches(&g, &query_geom),
                Rel::Crosses => medulla_geo::crosses(&g, &query_geom),
                Rel::Overlaps => medulla_geo::overlaps(&g, &query_geom),
                Rel::Equals => medulla_geo::equals(&g, &query_geom),
                Rel::Disjoint => medulla_geo::disjoint(&g, &query_geom),
            })
        })
        .map(|r| r.id.as_str())
        .collect();
    Ok(input.intersect_keep_order(&keep))
}

/// TRANSFORM (spatial CRS, CONCEPT:MEDULLA-KG.domains.coordinate-reference-system): reproject each row's stored geometry into
/// `to_epsg`. The source CRS is the row geometry's EWKT `SRID=…;` tag, or `from_epsg` when
/// given (an explicit override always wins). Rows with no geometry, no resolvable source
/// CRS, or an unsupported/failed reprojection are DROPPED — order- and score-preserving,
/// exactly as the tensor/spatial legs. A v1 executor does NOT persist the reprojected
/// geometry back to the blob (mirroring `tensor_op`); it validates the transform per row.
#[cfg(feature = "geo")]
fn spatial_reproject(
    view: &GraphView,
    input: RowSet,
    to_epsg: u32,
    from_epsg: Option<u32>,
) -> RowSet {
    let to = medulla_geo::Crs::from_epsg(to_epsg);
    let keep: HashSet<&str> = input
        .rows()
        .iter()
        .filter(|r| {
            row_geometry_srid(view, &r.id).is_some_and(|(srid, g)| {
                match from_epsg.or(srid).map(medulla_geo::Crs::from_epsg) {
                    Some(from) => medulla_geo::reproject(&g, from, to).is_ok(),
                    None => false, // unknown source CRS ⇒ cannot reproject
                }
            })
        })
        .map(|r| r.id.as_str())
        .collect();
    input.intersect_keep_order(&keep)
}

/// TRANSFORM (constructive, CONCEPT:MEDULLA-KG.ontology.concept-9): apply the medulla-geo `algebra` op `kind` to each
/// row's stored geometry (conventional `geometry`/`geom` property), producing a derived
/// geometry. Rows whose geometry is missing/invalid or where the op yields nothing (e.g.
/// an empty intersection, a degenerate centroid) are DROPPED — order- and score-preserving,
/// exactly as [`tensor_op`]. The derived geometry validates the op per row; a v1 executor
/// does NOT persist it back to the blob (the documented follow-up).
#[cfg(feature = "geo")]
fn spatial_op(
    view: &GraphView,
    input: RowSet,
    kind: &medulla_query_types::wire::SpatialOpKind,
) -> RowSet {
    let keep: HashSet<&str> = input
        .rows()
        .iter()
        .filter(|r| {
            row_geometry_conv(view, &r.id).is_some_and(|g| apply_spatial_op(&g, kind).is_some())
        })
        .map(|r| r.id.as_str())
        .collect();
    input.intersect_keep_order(&keep)
}

/// Map the pure-serde wire `SpatialOpKind` (medulla-types) to the medulla-geo `algebra` op and run
/// it, returning the derived geometry (`None` when the op has no result). Unary ops always
/// succeed; the binary WKT-operand ops parse the second geometry then apply the op.
#[cfg(feature = "geo")]
fn apply_spatial_op(
    g: &medulla_geo::Geometry,
    kind: &medulla_query_types::wire::SpatialOpKind,
) -> Option<medulla_geo::Geometry> {
    use medulla_query_types::wire::SpatialOpKind;
    match kind {
        SpatialOpKind::Buffer { distance } => Some(medulla_geo::buffer(g, *distance)),
        SpatialOpKind::ConvexHull => Some(medulla_geo::convex_hull(g)),
        SpatialOpKind::Simplify { tolerance } => Some(medulla_geo::simplify(g, *tolerance)),
        SpatialOpKind::Centroid => medulla_geo::centroid(g).map(medulla_geo::Geometry::Point),
        SpatialOpKind::Union { wkt } => medulla_geo::parse_wkt(wkt)
            .ok()
            .map(|o| medulla_geo::union(g, &o)),
        SpatialOpKind::Intersection { wkt } => medulla_geo::parse_wkt(wkt)
            .ok()
            .and_then(|o| medulla_geo::intersection(g, &o)),
        SpatialOpKind::Difference { wkt } => medulla_geo::parse_wkt(wkt)
            .ok()
            .and_then(|o| medulla_geo::difference(g, &o)),
    }
}

/// Read node `id`'s geometry from the WKT string in property `column` of its blob.
#[cfg(feature = "geo")]
fn row_geometry(view: &GraphView, id: &str, column: &str) -> Option<medulla_geo::Geometry> {
    let v = row_value(view, id)?;
    let wkt = v.get(column)?.as_str()?;
    medulla_geo::parse_wkt(wkt).ok()
}

/// Read a geometry from a node's decoded blob via the conventional `geometry`/`geom`
/// WKT property (used by the layer-wide `SpatialScan`).
#[cfg(feature = "geo")]
fn geometry_from_value(v: &serde_json::Value) -> Option<medulla_geo::Geometry> {
    let wkt = v.get("geometry").or_else(|| v.get("geom"))?.as_str()?;
    medulla_geo::parse_wkt(wkt).ok()
}

/// Read node `id`'s geometry from the conventional `geometry`/`geom` WKT property (the
/// column-free read used by `Op::SpatialOp`, CONCEPT:MEDULLA-KG.ontology.concept-9).
#[cfg(feature = "geo")]
fn row_geometry_conv(view: &GraphView, id: &str) -> Option<medulla_geo::Geometry> {
    let v = row_value(view, id)?;
    geometry_from_value(&v)
}

/// Read node `id`'s geometry AND its EWKT `SRID=…;` CRS tag from the conventional
/// `geometry`/`geom` WKT property (used by `Op::Reproject`, CONCEPT:MEDULLA-KG.domains.coordinate-reference-system). The `srid`
/// is `None` when the stored WKT carries no EWKT prefix.
#[cfg(feature = "geo")]
fn row_geometry_srid(view: &GraphView, id: &str) -> Option<(Option<u32>, medulla_geo::Geometry)> {
    let v = row_value(view, id)?;
    let wkt = v.get("geometry").or_else(|| v.get("geom"))?.as_str()?;
    medulla_geo::parse_with_srid(wkt).ok()
}

// ── the tensor leg — medulla-tensor N-D arrays over the GraphView blobs (MEDULLA-085) ──────

/// SOURCE (tensor): every node in `layer` (matched on the `type` property, exactly as
/// [`scan_label`]) that carries a valid dense N-D array in the conventional `tensor`
/// property (CONCEPT:MEDULLA-KG.storage.content-addressed-dedup). A dep-free view scan, mirroring `spatial_scan` — the
/// matching ids seed the RowSet; the tensor itself is read per-row by [`tensor_op`].
/// (Content-addressing the tensor bytes in the blob CAS — `ChunkStore` + MEDULLA-071 — is a
/// documented follow-up; v1 reads the tensor as a typed node property off the live
/// snapshot.)
#[cfg(feature = "tensor")]
fn tensor_scan(view: &GraphView, layer: &str) -> RowSet {
    let mut ids: Vec<String> = Vec::new();
    for (id, v) in labelled_nodes(view, layer) {
        if tensor_from_value(&v).is_some() {
            ids.push(id.clone());
        }
    }
    RowSet::from_ids(ids)
}

/// TRANSFORM (tensor): apply the medulla-tensor op `kind` (slice/reduce/elementwise) to each
/// row's stored tensor (CONCEPT:MEDULLA-KG.storage.content-addressed-dedup). Rows whose tensor is missing/invalid or where
/// the op fails (e.g. a slice out of bounds) are DROPPED — order- and score-preserving
/// via [`RowSet::intersect_keep_order`], exactly as the spatial `Filter` leg drops rows
/// with no geometry.
///
/// CONCEPT:MEDULLA-KG.storage.derived-tensor-writeback-sink — CAS write-back: each derived
/// tensor that the op successfully produces is WRITTEN BACK into the required
/// content-addressed [`medulla_tensor::TensorStore`] (via [`medulla_tensor::TensorStore::put`]),
/// so the result becomes a durable, dedup-shared blob addressable by its deterministic
/// content hash. The write-back is additive and does NOT change which rows survive: a
/// row is kept iff the op succeeds. Deterministic:
/// identical derived tensors content-address to one blob (idempotent dedup) regardless of
/// row order or how many times the plan runs.
#[cfg(feature = "tensor")]
fn tensor_op(
    ctx: &PlanCtx,
    input: RowSet,
    kind: &medulla_query_types::wire::TensorOpKind,
) -> Result<RowSet, String> {
    let store = ctx
        .tensor_store
        .ok_or_else(|| "TensorOp requires a bound tensor store".to_string())?;
    let keep: HashSet<&str> = input
        .rows()
        .iter()
        .filter(|r| {
            // Compute the derived tensor and write every successful result back to the
            // CAS (CONCEPT:MEDULLA-KG.storage.derived-tensor-writeback-sink).
            match row_tensor(ctx.view, &r.id) {
                Some(t) => match apply_tensor_op(&t, kind) {
                    Ok(derived) => {
                        // Recover from a poisoned lock: `put` is infallible, so the
                        // guard is never left in a bad state; keep the write-back
                        // durable rather than propagating a poison panic.
                        //
                        // `into_inner` is a `disallowed_methods` entry whose fix is
                        // the root crate's `lock_recovery`, which medulla-plan sits BELOW
                        // in the crate DAG and so cannot reach (the medulla-wasm
                        // precedent). What the rule actually forbids is recovering
                        // SILENTLY; the report below is what makes this a decision.
                        // The CAS is a content-addressed store, so a half-applied
                        // `put` is re-derivable rather than corrupting. Invariant
                        // `reporting-recovery`: docs/architecture/liveness_invariants.md.
                        #[allow(clippy::disallowed_methods)]
                        store
                            .lock()
                            .unwrap_or_else(|poisoned| {
                                eprintln!(
                                    "medulla-plan: recovered the poisoned derived-tensor CAS \
                                     mutex; a previous holder panicked mid-put, so a \
                                     write-back may be incomplete. The CAS is \
                                     content-addressed and re-derivable, so serving \
                                     continues."
                                );
                                poisoned.into_inner()
                            })
                            .put(&derived);
                        true
                    }
                    Err(_) => false,
                },
                None => false,
            }
        })
        .map(|r| r.id.as_str())
        .collect();
    Ok(input.intersect_keep_order(&keep))
}

/// Read node `id`'s tensor from the conventional `tensor` property of its blob
/// (CONCEPT:MEDULLA-KG.storage.content-addressed-dedup), decoding the typed serde form.
#[cfg(feature = "tensor")]
fn row_tensor(view: &GraphView, id: &str) -> Option<medulla_tensor::Tensor> {
    let v = row_value(view, id)?;
    tensor_from_value(&v)
}

/// Read a tensor from a node's decoded blob via the conventional `tensor` property.
#[cfg(feature = "tensor")]
fn tensor_from_value(v: &serde_json::Value) -> Option<medulla_tensor::Tensor> {
    serde_json::from_value::<medulla_tensor::Tensor>(v.get("tensor")?.clone()).ok()
}

/// Map the pure-serde wire `TensorOpKind` (medulla-types) to the medulla-tensor op and run it.
/// The wire enums are defined in medulla-types (Pi-safe, no medulla-tensor dep); this seam turns
/// them into the real N-D array math behind the `tensor` gate.
#[cfg(feature = "tensor")]
fn apply_tensor_op(
    t: &medulla_tensor::Tensor,
    kind: &medulla_query_types::wire::TensorOpKind,
) -> Result<medulla_tensor::Tensor, String> {
    use medulla_query_types::wire::{TensorElementwiseOp, TensorOpKind, TensorReduceKind};
    match kind {
        TensorOpKind::Slice { ranges } => t.slice(ranges),
        TensorOpKind::Reduce { axis, kind } => {
            let k = match kind {
                TensorReduceKind::Sum => medulla_tensor::ReduceKind::Sum,
                TensorReduceKind::Mean => medulla_tensor::ReduceKind::Mean,
                TensorReduceKind::Max => medulla_tensor::ReduceKind::Max,
                TensorReduceKind::Min => medulla_tensor::ReduceKind::Min,
            };
            t.reduce(*axis, k)
        }
        TensorOpKind::Elementwise { op, scalar } => {
            let o = match op {
                TensorElementwiseOp::Add => medulla_tensor::ElementwiseOp::Add,
                TensorElementwiseOp::Sub => medulla_tensor::ElementwiseOp::Sub,
                TensorElementwiseOp::Mul => medulla_tensor::ElementwiseOp::Mul,
                TensorElementwiseOp::Div => medulla_tensor::ElementwiseOp::Div,
            };
            Ok(t.elementwise(o, *scalar))
        }
    }
}

// ── the probabilistic leg — medulla-types Distribution + medulla-compute Bayes (MEDULLA-086) ────

/// TRANSFORM (probabilistic, CONCEPT:MEDULLA-KG.compute.uncertainty-values): evaluate `query` against each row's stored
/// `Distribution` value and SCORE the row with the closed-form result, returning the rows
/// re-ordered by that score DESCENDING — a ranked RowSet a downstream `Limit` respects,
/// exactly like `Rank`. Rows whose `distribution` property is missing/invalid, or where
/// the query does not apply (an unsupported `Conditional` conjugate pair), are DROPPED.
/// Deterministic: a `Sample { seed }` draws the SAME value every run (no RNG-from-clock).
#[cfg(feature = "probabilistic")]
fn probabilistic_op(
    view: &GraphView,
    input: RowSet,
    query: &medulla_query_types::wire::ProbQuery,
) -> RowSet {
    let mut scored: Vec<(String, f32)> = input
        .rows()
        .iter()
        .filter_map(|r| {
            let dist = row_distribution(view, &r.id)?;
            let val = eval_prob_query(&dist, query)?;
            Some((r.id.clone(), val as f32))
        })
        .collect();
    // Descending by score → a ranked order (a NaN score sorts last, never above a real one).
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    RowSet::from_scored(scored)
}

/// Read node `id`'s distribution from the conventional `distribution` property of its
/// blob (CONCEPT:MEDULLA-KG.compute.uncertainty-values), decoding the tagged serde form of `medulla_types::Distribution`.
#[cfg(feature = "probabilistic")]
fn row_distribution(
    view: &GraphView,
    id: &str,
) -> Option<medulla_catalog_source_types::distribution::Distribution> {
    let v = row_value(view, id)?;
    serde_json::from_value::<medulla_catalog_source_types::distribution::Distribution>(
        v.get("distribution")?.clone(),
    )
    .ok()
}

/// Lower the pure-serde wire `ProbQuery` (medulla-types) onto the real distribution math: the
/// `Distribution` moment/pdf/pmf/sample methods (medulla-types) + the conjugate
/// `bayesian_update` (medulla-compute) behind the `probabilistic` gate (CONCEPT:MEDULLA-KG.compute.uncertainty-values).
/// Returns `None` when the query does not apply (unsupported conjugate pair) so the
/// caller drops the row.
#[cfg(feature = "probabilistic")]
fn eval_prob_query(
    dist: &medulla_catalog_source_types::distribution::Distribution,
    query: &medulla_query_types::wire::ProbQuery,
) -> Option<f64> {
    use medulla_query_types::wire::{ProbEvidenceSpec, ProbQuery};
    match query {
        ProbQuery::Expectation => Some(dist.mean()),
        ProbQuery::Marginal { at, label } => Some(match label {
            Some(l) => dist.pmf(l),
            None => dist.pdf(*at),
        }),
        ProbQuery::Conditional { evidence } => {
            let ev = match evidence {
                ProbEvidenceSpec::Bernoulli {
                    successes,
                    failures,
                } => medulla_compute_assemble::probabilistic::Evidence::Bernoulli {
                    successes: *successes,
                    failures: *failures,
                },
                ProbEvidenceSpec::Gaussian {
                    observations,
                    known_variance,
                } => medulla_compute_assemble::probabilistic::Evidence::Gaussian {
                    observations: observations.clone(),
                    known_variance: *known_variance,
                },
            };
            medulla_compute_assemble::probabilistic::bayesian_update(dist, &ev)
                .ok()
                .map(|post| post.mean())
        }
        ProbQuery::Sample { seed } => Some(dist.sample(*seed)),
    }
}

// ── the epistemic leg — belief/evidence over the support/contradiction/attack graph
// (CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate, E2) ────────────────────────────────

/// The [`medulla_epistemic::AuthorityPolicy`] an epistemic op runs under: the ctx-attached
/// policy (`PlanCtx::with_belief_policy`) or `AuthorityPolicy::default()`.
#[cfg(feature = "epistemic")]
fn belief_policy(ctx: &PlanCtx) -> medulla_epistemic::AuthorityPolicy {
    ctx.belief_policy.unwrap_or_default()
}

/// Which direction an epistemic edge-lookup reads (CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate):
/// `Incoming` — edges pointing AT `id` (evidence bearing ON it, `EvidenceFor`/`Contradicts`);
/// `Outgoing` — edges pointing FROM `id` (what `id` itself supports, `SupportedBy`).
/// [`medulla_epistemic::BeliefGraph`] only indexes incoming edges (the propagation walk only
/// ever needs a node's OWN evidence), so the outgoing direction is a linear scan over
/// every target's incoming list — cheap at plan scale (the belief substrate is a thin
/// projection, not a full traversal index).
#[cfg(feature = "epistemic")]
enum EdgeDir {
    Incoming,
    Outgoing,
}

/// Collect the ids linked to `id` by an edge classified as one of `kinds`, in `dir`
/// (CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate). The shared lookup behind `EvidenceFor`/
/// `Contradicts` (incoming) and `SupportedBy` (outgoing).
#[cfg(feature = "epistemic")]
fn linked_ids(
    bg: &medulla_epistemic::BeliefGraph,
    id: &str,
    kinds: &[medulla_epistemic::EdgeKind],
    dir: EdgeDir,
) -> HashSet<String> {
    match dir {
        EdgeDir::Incoming => bg
            .in_edges
            .get(id)
            .into_iter()
            .flatten()
            .filter(|(_, k)| kinds.contains(k))
            .map(|(src, _)| src.clone())
            .collect(),
        EdgeDir::Outgoing => bg
            .in_edges
            .iter()
            .flat_map(|(target, edges)| {
                edges
                    .iter()
                    .filter(|(src, k)| src == id && kinds.contains(k))
                    .map(move |_| target.clone())
            })
            .collect(),
    }
}

/// SOURCE/FILTER shape shared by `EvidenceFor`/`Contradicts`/`SupportedBy`/`ExplainBelief`
/// (CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate): an empty `input` (leaf position) SEEDS the
/// RowSet with `matches`; a non-empty `input` (mid-pipeline) narrows it to the rows that are
/// ALSO in `matches`, preserving `input`'s order — the same seed-or-filter shape
/// `as_of_filter` already uses.
#[cfg(feature = "epistemic")]
fn seed_or_filter(input: RowSet, matches: &HashSet<String>) -> RowSet {
    if input.is_empty() {
        return RowSet::from_ids(matches.iter().cloned());
    }
    let keep: HashSet<&str> = matches.iter().map(|s| s.as_str()).collect();
    input.intersect_keep_order(&keep)
}

/// Run one belief-edge lookup through the shared graph construction and seed/filter seam.
#[cfg(feature = "epistemic")]
fn linked_op(
    view: &GraphView,
    input: RowSet,
    node_id: &str,
    kinds: &[medulla_epistemic::EdgeKind],
    direction: EdgeDir,
) -> RowSet {
    let bg = medulla_epistemic::BeliefGraph::from_graph_view(view);
    let matches = linked_ids(&bg, node_id, kinds, direction);
    seed_or_filter(input, &matches)
}

/// `EvidenceFor { claim_id }` — the nodes with an INCOMING `Supports` edge into
/// `claim_id` (CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate).
#[cfg(feature = "epistemic")]
fn evidence_for_op(view: &GraphView, input: RowSet, claim_id: &str) -> RowSet {
    linked_op(
        view,
        input,
        claim_id,
        &[medulla_epistemic::EdgeKind::Supports],
        EdgeDir::Incoming,
    )
}

/// The per-input-row reading shared by `EvidenceForEach` and `ContradictsEach`: for each input
/// row, in input order, the nodes with an INCOMING edge of one of `kinds` into it, ids of one
/// row sorted by byte order, each id emitted once. Output rows carry no score; an empty input
/// gives an empty output.
#[cfg(feature = "epistemic")]
fn linked_each_op(
    view: &GraphView,
    input: RowSet,
    kinds: &[medulla_epistemic::EdgeKind],
) -> RowSet {
    if input.is_empty() {
        return RowSet::new();
    }
    let bg = medulla_epistemic::BeliefGraph::from_graph_view(view);
    let mut emitted: HashSet<String> = HashSet::new();
    let mut ids: Vec<String> = Vec::new();
    for row in input.rows() {
        let mut linked: Vec<String> = linked_ids(&bg, &row.id, kinds, EdgeDir::Incoming)
            .into_iter()
            .collect();
        linked.sort();
        for id in linked {
            if emitted.insert(id.clone()) {
                ids.push(id);
            }
        }
    }
    RowSet::from_ids(ids)
}

/// `EvidenceForEach` (MEDULLA-CQ-XSRC-R009.6) — for each input row, the nodes with an INCOMING
/// `Supports` edge into it.
#[cfg(feature = "epistemic")]
pub(crate) fn evidence_for_each_op(view: &GraphView, input: RowSet) -> RowSet {
    linked_each_op(view, input, &[medulla_epistemic::EdgeKind::Supports])
}

/// `ContradictsEach` (MEDULLA-CQ-XSRC-R009.3) — for each input row, the nodes with an INCOMING
/// `Contradicts` or `Attacks` edge into it, the per-row reading of `Contradicts`.
#[cfg(feature = "epistemic")]
pub(crate) fn contradicts_each_op(view: &GraphView, input: RowSet) -> RowSet {
    linked_each_op(
        view,
        input,
        &[
            medulla_epistemic::EdgeKind::Contradicts,
            medulla_epistemic::EdgeKind::Attacks,
        ],
    )
}

/// `Contradicts { node_id }` — the nodes with an INCOMING `Contradicts` OR `Attacks` edge
/// into `node_id` (an attack is a stronger contradiction, so both count,
/// CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate).
#[cfg(feature = "epistemic")]
fn contradicts_op(view: &GraphView, input: RowSet, node_id: &str) -> RowSet {
    linked_op(
        view,
        input,
        node_id,
        &[
            medulla_epistemic::EdgeKind::Contradicts,
            medulla_epistemic::EdgeKind::Attacks,
        ],
        EdgeDir::Incoming,
    )
}

/// `SupportedBy { node_id }` — the nodes reached by an OUTGOING `Supports` edge FROM
/// `node_id` (the mirror direction of `EvidenceFor`, CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate).
#[cfg(feature = "epistemic")]
fn supported_by_op(view: &GraphView, input: RowSet, node_id: &str) -> RowSet {
    linked_op(
        view,
        input,
        node_id,
        &[medulla_epistemic::EdgeKind::Supports],
        EdgeDir::Outgoing,
    )
}

/// `BELIEF AS OF <ts>` (`Op::BeliefAsOf`) — pin the TRANSACTION-time axis (reuses
/// [`as_of_filter`]) then RE-SCORE every surviving row by its propagated belief confidence
/// at that instant (CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate). The `BeliefGraph` is built
/// once over the WHOLE snapshot (propagation may need to walk beyond the post-filter
/// candidate set to reach a supporting/contradicting node not itself live at `ts`) and
/// pinned via [`medulla_epistemic::BeliefGraph::pinned_at`] for provenance.
#[cfg(feature = "epistemic")]
fn belief_as_of_op(ctx: &PlanCtx, input: RowSet, ts: f64) -> RowSet {
    let filtered = as_of_filter(ctx.view, input, ts, TimeAxis::Transaction);
    let bg = medulla_epistemic::BeliefGraph::from_graph_view(ctx.view)
        .pinned_at(medulla_epistemic::TimeAxis::Transaction, ts.max(0.0) as u64);
    let policy = belief_policy(ctx);
    rescore_by_confidence(&bg, filtered, &policy)
}

/// `CONFIDENCE` (`Op::ConfidenceOp`) — re-score EACH row in `input` by its OWN propagated
/// belief confidence, ranked descending (CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate).
#[cfg(feature = "epistemic")]
fn confidence_op(ctx: &PlanCtx, input: RowSet, threshold: Option<f64>) -> RowSet {
    let bg = medulla_epistemic::BeliefGraph::from_graph_view(ctx.view);
    let policy = belief_policy(ctx);
    let scored = rescore_by_confidence(&bg, input, &policy);
    match threshold {
        None => scored,
        Some(t) => {
            let kept: Vec<(String, f32)> = scored
                .rows()
                .iter()
                .filter_map(|r| {
                    r.score
                        .filter(|s| f64::from(*s) >= t)
                        .map(|s| (r.id.clone(), s))
                })
                .collect();
            RowSet::from_scored(kept)
        }
    }
}

/// Re-score every row in `input` by its own propagated belief confidence, ranked
/// descending — the shared scoring pass `BeliefAsOf` and `ConfidenceOp` both reduce to.
#[cfg(feature = "epistemic")]
fn rescore_by_confidence(
    bg: &medulla_epistemic::BeliefGraph,
    input: RowSet,
    policy: &medulla_epistemic::AuthorityPolicy,
) -> RowSet {
    let mut scored: Vec<(String, f32)> = input
        .rows()
        .iter()
        .map(|row| {
            let c = medulla_epistemic::propagate_confidence(bg, &row.id, policy).confidence;
            (row.id.clone(), c as f32)
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    RowSet::from_scored(scored)
}

/// The FULL recursive [`medulla_epistemic::JustificationGraph`] rooted at `node_id`
/// (CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate, E1) — the un-flattened tree
/// `Op::ExplainBelief` (E2) projects down into the flat `RowSet` currency via
/// [`flatten_proof`]. A standalone `Method::ExplainBelief` (E5 phase 4, mirroring
/// `Method::OwlExplain`'s `ProofNodeWire`) wants the verbatim tree — rule names, premise
/// structure, per-node confidence — which the plan-`Op` surface cannot carry (E2's
/// documented scope boundary). Public so the facade handler can build the wire
/// projection directly, reusing the SAME [`belief_policy`] resolution `explain_belief_op`
/// uses.
#[cfg(feature = "epistemic")]
pub fn explain_belief_tree(ctx: &PlanCtx, node_id: &str) -> medulla_epistemic::JustificationGraph {
    let bg = medulla_epistemic::BeliefGraph::from_graph_view(ctx.view);
    let policy = belief_policy(ctx);
    medulla_epistemic::explain_belief(&bg, node_id, &policy)
}

/// `EXPLAIN BELIEF <node_id>` (`Op::ExplainBelief`) — build the recursive justification
/// tree ([`medulla_epistemic::explain_belief`]) rooted at `node_id`, flatten it pre-order
/// (deduped) to `(claim_id, confidence)` pairs, and seed-or-filter the RowSet exactly like
/// `EvidenceFor`/`Contradicts` (CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate). The FULL nested
/// tree (rule names, premise structure) does not fit the flat `RowSet` currency — this is
/// the queryable, composes-in-plan projection of it; [`explain_belief_tree`] above returns
/// the verbatim tree for the standalone `Method::ExplainBelief` wire surface.
#[cfg(feature = "epistemic")]
fn explain_belief_op(ctx: &PlanCtx, input: RowSet, node_id: &str) -> RowSet {
    let bg = medulla_epistemic::BeliefGraph::from_graph_view(ctx.view);
    let policy = belief_policy(ctx);
    let jg = medulla_epistemic::explain_belief(&bg, node_id, &policy);
    let mut flat: Vec<(String, f32)> = Vec::new();
    let mut seen = HashSet::new();
    flatten_proof(&jg.root, &mut flat, &mut seen);
    if input.is_empty() {
        return RowSet::from_scored(flat);
    }
    let scores: std::collections::HashMap<&str, f32> =
        flat.iter().map(|(id, s)| (id.as_str(), *s)).collect();
    let scored = input
        .rows()
        .iter()
        .filter_map(|r| scores.get(r.id.as_str()).map(|s| (r.id.clone(), *s)));
    RowSet::from_scored(scored)
}

/// Pre-order flatten of a [`medulla_epistemic::ProofNode`] tree into `(claim_id, confidence)`
/// pairs, deduped by first occurrence (CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate) — the
/// RowSet-currency projection of `ExplainBelief`'s justification tree.
#[cfg(feature = "epistemic")]
fn flatten_proof(
    node: &medulla_epistemic::ProofNode,
    out: &mut Vec<(String, f32)>,
    seen: &mut HashSet<String>,
) {
    if seen.insert(node.claim.clone()) {
        out.push((node.claim.clone(), node.confidence as f32));
    }
    for premise in &node.premises {
        flatten_proof(premise, out, seen);
    }
}

// ── the stream / CEP leg — medulla-stream bounded NFA over the GraphView blobs (MEDULLA-088) ─

/// The reserved attribute key under which [`cep_op`] stashes each event's originating
/// node id, so a detected [`medulla_stream::Match`]'s events can be mapped back to the input
/// rows that participated. Namespaced with a leading `_` to avoid colliding with a
/// user's own event attributes.
#[cfg(feature = "stream")]
const CEP_ID_ATTR: &str = "_eg_row_id";

/// TRANSFORM (stream, CONCEPT:MEDULLA-KG.query.pipelined-execution): interpret the input RowSet as a time-ordered
/// event stream — each row's node blob supplies `ts` (u64), `key` (string) and `attrs`
/// (object) — run the medulla-stream bounded NFA for `spec.pattern` over `spec.window`, and
/// keep the input rows that PARTICIPATE in a detected match (order- and score-preserving
/// via [`RowSet::intersect_keep_order`], exactly as the spatial/tensor legs narrow their
/// input). Rows whose blob lacks a numeric `ts` are not events and never match.
/// (MEDULLA-067 `Op::Window` is the plan-side windowing primitive; a live standing CEP query
/// fed by the MEDULLA-064 CDC `ChangeNotifier` bus — matching incrementally as the bus
/// advances the window — is the documented follow-up; this batch executor is what lands.)
#[cfg(feature = "stream")]
fn cep_op(
    view: &GraphView,
    input: RowSet,
    spec: &medulla_query_types::wire::CepPatternSpec,
) -> RowSet {
    // Build the event stream from the input rows, tagging each event with its source row
    // id so matches map back. `run` sorts by `ts` internally. A row with no graph-node
    // blob falls back to a `MOTIF`/`DISCORD`/`EVENTS` row id (EH-529): still an event,
    // with no new NFA (`series_event`).
    let values = input.values();
    let mut events: Vec<medulla_stream::Event> = Vec::new();
    for r in input.rows() {
        if let Some(mut ev) = row_event(view, &r.id).or_else(|| series_event(&r.id, &values)) {
            ev.attrs.insert(
                CEP_ID_ATTR.to_string(),
                serde_json::Value::String(r.id.clone()),
            );
            events.push(ev);
        }
    }
    let pattern = cep_pattern_from_spec(&spec.pattern);
    let window = cep_window_from_spec(spec.window);
    let matches = medulla_stream::run(&pattern, &events, window);

    let keep_ids: HashSet<String> = matches
        .iter()
        .flat_map(|m| m.events.iter())
        .filter_map(|e| e.attrs.get(CEP_ID_ATTR).and_then(|v| v.as_str()))
        .map(|s| s.to_string())
        .collect();
    let keep: HashSet<&str> = keep_ids.iter().map(|s| s.as_str()).collect();
    input.intersect_keep_order(&keep)
}

/// Read node `id`'s event from its blob (CONCEPT:MEDULLA-KG.query.pipelined-execution): the conventional `ts` (u64,
/// required — a node with no numeric `ts` is not an event), `key` (string, defaults to
/// empty) and `attrs` (object, defaults to empty).
#[cfg(feature = "stream")]
fn row_event(view: &GraphView, id: &str) -> Option<medulla_stream::Event> {
    let v = row_value(view, id)?;
    let ts = v.get("ts").and_then(|t| t.as_u64())?;
    let key = v
        .get("key")
        .and_then(|k| k.as_str())
        .unwrap_or_default()
        .to_string();
    let attrs = v
        .get("attrs")
        .and_then(|a| a.as_object())
        .cloned()
        .unwrap_or_default();
    Some(medulla_stream::Event { ts, key, attrs })
}

/// Read `id`'s event from a `MOTIF`/`DISCORD`/`EVENTS` row id (EH-529, ANALYTICS-HARVEST
/// AH-09): `series#key@ts` (`crate::rowset::parse_series_event_row_id`) needs no
/// graph-node blob at all — `ts` and `key` come straight from the id, `attrs` from the
/// row's own value channels (`distance`/`start`/`end`/`neighbor`/`approximate` for a
/// `MOTIF`/`DISCORD` hit; the carried `DERIVE` channels for an `EVENTS` row). This is
/// the "no new NFA" reuse ANALYTICS-HARVEST-20260924 §4 AH-09 asks for: [`row_event`]'s
/// graph-blob path is untouched; [`cep_op`] tries this SECOND, only when the row has no
/// blob.
#[cfg(feature = "stream")]
fn series_event(id: &str, values: &crate::rowset::ValueChannels) -> Option<medulla_stream::Event> {
    let (_, key, ts) = crate::rowset::parse_series_event_row_id(id)?;
    let ts = u64::try_from(ts).ok()?;
    let attrs = values
        .get(id)
        .map(|channels| {
            channels
                .iter()
                .filter_map(|(k, &v)| {
                    serde_json::Number::from_f64(v)
                        .map(|n| (k.clone(), serde_json::Value::Number(n)))
                })
                .collect()
        })
        .unwrap_or_default();
    Some(medulla_stream::Event {
        ts,
        key: key.to_string(),
        attrs,
    })
}

/// Map the pure-serde wire `CepWindowSpec` (medulla-types) to medulla-stream's `Window`.
#[cfg(feature = "stream")]
fn cep_window_from_spec(w: medulla_query_types::wire::CepWindowSpec) -> medulla_stream::Window {
    use medulla_query_types::wire::CepWindowSpec;
    match w {
        CepWindowSpec::Sliding { size } => medulla_stream::Window::Sliding { size },
        CepWindowSpec::Tumbling { size } => medulla_stream::Window::Tumbling { size },
    }
}

/// Map a pure-serde wire `CepMatcherSpec` (medulla-types) to medulla-stream's `EventMatcher`.
#[cfg(feature = "stream")]
fn cep_matcher_from_spec(
    m: &medulla_query_types::wire::CepMatcherSpec,
) -> medulla_stream::EventMatcher {
    use medulla_query_types::wire::CepAttrPredSpec;
    let preds = m
        .preds
        .iter()
        .map(|p| match p {
            CepAttrPredSpec::Eq { field, value } => medulla_stream::AttrPredicate::Eq {
                field: field.clone(),
                value: value.clone(),
            },
            CepAttrPredSpec::Gt { field, value } => medulla_stream::AttrPredicate::Gt {
                field: field.clone(),
                value: *value,
            },
            CepAttrPredSpec::Lt { field, value } => medulla_stream::AttrPredicate::Lt {
                field: field.clone(),
                value: *value,
            },
            CepAttrPredSpec::Exists { field } => medulla_stream::AttrPredicate::Exists {
                field: field.clone(),
            },
        })
        .collect();
    medulla_stream::EventMatcher {
        key: m.key.clone(),
        preds,
    }
}

/// Map the pure-serde wire `CepNodeSpec` tree (medulla-types) to medulla-stream's `CepPattern`.
/// The wire enums are Pi-safe (no medulla-stream dep); this seam turns them into the real NFA
/// pattern behind the `stream` gate.
#[cfg(feature = "stream")]
fn cep_pattern_from_spec(p: &medulla_query_types::wire::CepNodeSpec) -> medulla_stream::CepPattern {
    use medulla_query_types::wire::CepNodeSpec;
    match p {
        CepNodeSpec::Sequence(matchers) => medulla_stream::CepPattern::Sequence(
            matchers.iter().map(cep_matcher_from_spec).collect(),
        ),
        CepNodeSpec::Within { within, pattern } => medulla_stream::CepPattern::Within {
            within: *within,
            pattern: Box::new(cep_pattern_from_spec(pattern)),
        },
        CepNodeSpec::Absence { a, b, within } => medulla_stream::CepPattern::Absence {
            a: cep_matcher_from_spec(a),
            b: cep_matcher_from_spec(b),
            within: *within,
        },
    }
}

// ── the relational FILTER leg — real DataFusion via medulla-query ────────────────────

/// The largest candidate set the SQL leg receives as an `id IN (…)` list. Planning a
/// literal list costs time linear in its length on every query, and the list never
/// changes the answer: `filter_op` intersects the SQL ids with its non-empty input
/// anyway. Above this size the list is dropped and the intersection does the work.
const SQL_IN_LIST_MAX: usize = 1_024;

/// The relational leg's matching ids (EH-565): the `id =` point lookup, then the
/// candidate-restricted string-equality scan, else DataFusion. Predicates are
/// validated exactly as the SQL leg validates them, so a malformed predicate errs the
/// same way whichever path answers.
fn relational_ids(
    view: &GraphView,
    relational: &[Pred],
    restrict: Option<&[String]>,
) -> Result<Vec<String>, String> {
    if let [Pred::Eq { prop, value }] = relational {
        if prop == "id" {
            return Ok(point_lookup_ids(view, value, restrict));
        }
    }
    where_clause(relational)?;
    let scanned = restrict.and_then(|ids| string_eq::string_eq_ids(view, relational, ids));
    match scanned {
        Some(ids) => Ok(ids),
        None => sql_filter_ids(
            view,
            relational,
            restrict.filter(|ids| ids.len() <= SQL_IN_LIST_MAX),
        ),
    }
}

/// The O(1) fast-path RESULT for a lone `id = <id>` equality predicate
/// (CONCEPT:MEDULLA-KG.query.point-lookup-fast-path) — BYTE-IDENTICAL to what
/// `sql_filter_ids(view, &[Pred::Eq{prop:"id", value:id.into()}], restrict_to)` would
/// return (a single-element `Vec` iff `id` both exists AND — when `restrict_to`
/// narrows to a prior candidate set — is a member of it), computed via a direct
/// `HashMap` lookup instead of DataFusion's parse/plan/execute round trip.
fn point_lookup_ids(view: &GraphView, id: &str, restrict_to: Option<&[String]>) -> Vec<String> {
    if let Some(ids) = restrict_to {
        if !ids.iter().any(|i| i == id) {
            return Vec::new();
        }
    }
    if view.node_properties.contains_key(id) {
        vec![id.to_string()]
    } else {
        Vec::new()
    }
}

/// Run the FILTER leg through real DataFusion (`medulla_sql::sql::exec_sql`) over the
/// schema-on-read `nodes` provider, returning the matching node ids in scan order.
///
/// `restrict_to`: when `Some`, an `id IN (...)` is appended — the
/// predicate-pushdown-across-the-modality-boundary primitive used when a prior
/// TRAVERSE/RANK already narrowed the candidate set (filter only those, not the
/// whole graph).
fn sql_filter_ids(
    view: &GraphView,
    preds: &[Pred],
    restrict_to: Option<&[String]>,
) -> Result<Vec<String>, String> {
    // Filtering over no rows answers empty. With zero property blobs the
    // schema-on-read `nodes` table infers NO property columns, so a property
    // predicate would refuse to plan (`Schema error: No field named <prop>`)
    // instead of producing the vacuous empty result — and SQL's three-valued
    // logic says a predicate over no rows keeps no rows.
    if view.node_properties.is_empty() {
        return Ok(Vec::new());
    }
    let mut sql = format!("SELECT id FROM nodes WHERE {}", where_clause(preds)?);
    if let Some(ids) = restrict_to {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let in_list = ids
            .iter()
            .map(|id| sql_literal(id))
            .collect::<Result<Vec<_>, _>>()?
            .join(",");
        sql.push_str(&format!(" AND id IN ({in_list})"));
    }

    // `exec_sql` builds its own current-thread runtime to drive DataFusion's async
    // collect (safe to call inside spawn_blocking, exactly as the Sql handler does).
    let result =
        medulla_sql::sql::exec_sql(view, &sql, &medulla_sql::sql::CancellationToken::new())?;
    // `result.rows[i]` is a MessagePack-encoded `Vec<serde_json::Value>` aligned to
    // `result.columns` (here a single `id` column). Decode the id cell of each row.
    let mut out = Vec::with_capacity(result.rows.len());
    for row in &result.rows {
        let cells: Vec<serde_json::Value> = medulla_types::msgpack::decode_bounded(
            row,
            medulla_types::msgpack::MsgpackLimits::new(
                medulla_types::msgpack::MAX_PROPERTY_BYTES,
                medulla_types::msgpack::MAX_PROPERTY_ITEMS,
                medulla_types::msgpack::DEFAULT_MAX_DEPTH,
            ),
        )
        .map_err(|_| "decode filter row failed".to_string())?;
        match cells.first().and_then(|v| v.as_str()) {
            Some(id) => out.push(id.to_string()),
            None => return Err("filter result row had no string id cell".into()),
        }
    }
    Ok(out)
}

// ── the graph TRAVERSE leg — petgraph BFS over the GraphView topology ───────────

/// BFS over the petgraph topology following OUTGOING edges of relationship `rel`,
/// for `min..=max` hops. Returns the reached node ids — matching medulla-query/cypher's
/// variable-length-hop traversal.
///
/// IMPORTANT (a real data-model detail): the petgraph edge *weight* is the synthetic
/// `"{src}:{tgt}"` string (`GraphCore::add_edge`), NOT the relationship type — the
/// relationship lives in the edge's canonical `relationship` property
/// (CONCEPT:MEDULLA-KG.query.rel-type-projection), exactly as medulla-query/cypher's `rel_matches` reads
/// it. So the BFS matches on the blob, not the weight.
///
/// Direction is always OUTGOING — UQL's `TRAVERSE -[:REL]->{m,n}` has no `<-`/undirected
/// form (unlike Cypher's `-[..]->`/`<-[..]-`/`-[..]-`), so a typed traversal only
/// reaches neighbors the seed has an OUTGOING `rel`-typed edge to. If a seed's only
/// `rel`-typed edge to a neighbor is stored in the REVERSE direction (neighbor→seed —
/// an ingest-side convention question, not an engine bug: medulla-query/cypher's `<-[r]-`
/// already reaches such an edge, so the topology is queryable, just not via this
/// one-directional TRAVERSE), this returns `[]` for that neighbor. Widening TRAVERSE
/// to accept a direction/undirected form is a language change, not a matcher bug —
/// out of scope here; see the AU ingest writer for whether edge direction should be
/// normalized at write time instead.
pub fn bfs_reached(
    view: &GraphView,
    seeds: &[String],
    rel: &str,
    min: usize,
    max: usize,
) -> Vec<String> {
    bfs_reached_checked(view, seeds, rel, min, max, None, |_| Ok(()))
        .expect("the unbounded traversal callback cannot refuse")
}

/// The budgeted TRAVERSE implementation. The limit applies to every node discovered by the
/// walk, including intermediate hops and the seed set, rather than only to the final rows.
fn bfs_reached_bounded(
    view: &GraphView,
    seeds: &[String],
    rel: &str,
    min: usize,
    max: usize,
    pin: Option<AsOfPin>,
    budget: &crate::budget::Budget,
) -> Result<Vec<String>, String> {
    bfs_reached_checked(view, seeds, rel, min, max, pin, |visited| {
        budget.check_traversal(visited)?;
        budget.check_interactive(visited)
    })
}

fn bfs_reached_checked<F>(
    view: &GraphView,
    seeds: &[String],
    rel: &str,
    min: usize,
    max: usize,
    pin: Option<AsOfPin>,
    mut check_visited: F,
) -> Result<Vec<String>, String>
where
    F: FnMut(usize) -> Result<(), String>,
{
    use petgraph::visit::EdgeRef;
    let mut reached: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    let mut frontier: Vec<petgraph::stable_graph::NodeIndex> = seeds
        .iter()
        .filter_map(|s| view.node_map.get(s).copied())
        .collect();
    let mut visited: HashSet<petgraph::stable_graph::NodeIndex> =
        frontier.iter().copied().collect();
    check_visited(visited.len())?;

    let mut depth = 0;
    while depth < max && !frontier.is_empty() {
        depth += 1;
        let mut next = Vec::new();
        for &node in &frontier {
            for edge in view
                .graph
                .edges_directed(node, petgraph::Direction::Outgoing)
            {
                let from_id = &view.graph[edge.source()];
                let to_id = &view.graph[edge.target()];
                if !rel_matches(view, from_id, to_id, rel, pin) {
                    continue;
                }
                let nbr = edge.target();
                if visited.insert(nbr) {
                    // Refuse as soon as the walk discovers the first node beyond its
                    // allowance, before adding more work to the next frontier.
                    check_visited(visited.len())?;
                    next.push(nbr);
                }
                if depth >= min {
                    let id = view.graph[nbr].clone();
                    if reached.insert(id.clone()) {
                        out.push(id);
                    }
                }
            }
        }
        frontier = next;
    }
    Ok(out)
}

/// Does the stored edge `(from→to)` carry relationship `rel`? Reads the edge's
/// canonical `relationship` property. An ordinary `type` property is payload and
/// is never reinterpreted as edge identity.
fn rel_matches(view: &GraphView, from: &str, to: &str, rel: &str, pin: Option<AsOfPin>) -> bool {
    let Some(blobs) = view
        .edge_properties
        .get(&(from.to_string(), to.to_string()))
    else {
        return false;
    };
    blobs.iter().any(|b| {
        medulla_types::msgpack::decode_property_value(b.as_slice())
            .ok()
            .and_then(|v| v.as_object().cloned())
            .is_some_and(|props| {
                props.get("relationship").and_then(|x| x.as_str()) == Some(rel)
                    && pin_admits(pin, &props)
            })
    })
}

#[cfg(test)]
mod shadow_tests {
    use super::*;
    use crate::learned_cost::{CostHeadRevision, PlanRecordStore};
    use medulla_graph_core::graph::GraphCore;
    use serde_json::json;

    fn doc_graph() -> GraphCore {
        let core = GraphCore::new();
        for id in ["a", "b", "c"] {
            core.add_node(
                id.into(),
                rmp_serde::to_vec_named(&json!({"type": "Doc"})).unwrap(),
            );
        }
        core
    }

    #[test]
    // spec: MEDULLA-FEDERATED-QUERY-R732.3
    fn shadow_challenger_never_serves_its_result() {
        let core = doc_graph();
        let view = core.analysis_snapshot();
        let semantic = SemanticStore::new();
        let store = PlanRecordStore::global();
        store.set_per_tenant_cap(4_096);
        store.set_shadow_fraction(1.0);
        store.set_challenger(Some(CostHeadRevision::new(Vec::new(), Vec::new())));
        let plan = Plan::new(vec![
            Op::Scan {
                label: "Doc".into(),
            },
            Op::Limit { k: 3 },
        ]);
        let tenant = "shadow-test-tenant";
        let interactive = PlanCtx::new(&view, &semantic)
            .with_tenant(tenant)
            .with_interactive(true);
        let champion = plan.execute(&interactive).unwrap();
        let run = store
            .records(tenant)
            .pop()
            .expect("the champion run is recorded");

        let differing = |_: Plan, _: &PlanCtx| {
            Ok((
                "other-plan".to_string(),
                RowSet::from_ids(["z".to_string()]),
            ))
        };
        let failing = |_: Plan, _: &PlanCtx| Err::<(String, RowSet), String>("boom".into());
        let panicking =
            |_: Plan, _: &PlanCtx| -> Result<(String, RowSet), String> { panic!("boom") };
        shadow_run(plan.clone(), &interactive, &champion, &run, &differing);
        shadow_run(plan.clone(), &interactive, &champion, &run, &failing);
        shadow_run(plan.clone(), &interactive, &champion, &run, &panicking);
        let real = plan.execute(&interactive).unwrap();

        // The answer is the champion's, whatever the challenger did.
        assert_eq!(real.result_digest(), champion.result_digest());
        let shadows = store.shadows(tenant);
        assert!(shadows
            .iter()
            .any(|s| !s.result_match && !s.challenger_failed));
        assert_eq!(shadows.iter().filter(|s| s.challenger_failed).count(), 2);
        assert!(shadows
            .iter()
            .filter(|s| s.challenger_failed)
            .all(|s| s.challenger_result_digest.is_none()));
        // The real challenger agrees with the champion on the same plan.
        assert!(shadows.iter().any(|s| s.result_match));

        // A run that is not interactive records no comparison.
        let before = store.shadows("shadow-test-batch").len();
        let batch = PlanCtx::new(&view, &semantic).with_tenant("shadow-test-batch");
        plan.execute(&batch).unwrap();
        assert_eq!(store.shadows("shadow-test-batch").len(), before);
        store.set_challenger(None);
        store.set_shadow_fraction(crate::learned_cost::DEFAULT_SHADOW_FRACTION);
    }
}

#[cfg(test)]
mod scan_order_tests {
    use super::*;
    use crate::budget::{Budget, BUDGET_EXCEEDED};
    use medulla_graph_core::graph::GraphCore;
    use serde_json::json;

    fn blob(value: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    #[test]
    fn unranked_scan_limit_is_canonical_at_the_scan_producer() {
        let core = GraphCore::new();
        // Insert in reverse order to ensure the result does not inherit map discovery
        // order; the distributed exchange responder uses this same executor.
        core.add_node("b".into(), blob(json!({"type": "Doc"})));
        core.add_node("a".into(), blob(json!({"type": "Doc"})));
        let view = core.analysis_snapshot();
        let semantic = SemanticStore::new();
        let ctx = PlanCtx::new(&view, &semantic);
        let plan = Plan::new(vec![
            Op::Scan {
                label: "Doc".into(),
            },
            Op::Limit { k: 2 },
        ]);

        assert_eq!(plan.execute(&ctx).unwrap().ids(), vec!["a", "b"]);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R022.1
    #[test]
    fn scan_matches_every_label_field_writers_store() {
        let core = GraphCore::new();
        core.add_node("n1".into(), blob(json!({"node_type": "Doc"})));
        core.add_node("n2".into(), blob(json!({"type": "Doc"})));
        core.add_node("n3".into(), blob(json!({"label": "Doc"})));
        core.add_node("n4".into(), blob(json!({"labels": ["Note", "Doc"]})));
        core.add_node("n5".into(), blob(json!({"node_type": "Person"})));
        core.add_node("n6".into(), blob(json!({"name": "Doc"})));
        let view = core.analysis_snapshot();
        let semantic = SemanticStore::new();
        let ctx = PlanCtx::new(&view, &semantic);
        let scan = |label: &str| {
            Plan::new(vec![Op::Scan {
                label: label.into(),
            }])
            .execute(&ctx)
            .unwrap()
            .ids()
        };
        assert_eq!(scan("Doc"), vec!["n1", "n2", "n3", "n4"]);
        assert_eq!(scan("Person"), vec!["n5"]);
        assert!(scan("Missing").is_empty());
    }

    // spec: MEDULLA-FEDERATED-QUERY-R070
    #[test]
    fn traverse_budget_counts_intermediate_hops_before_returning_rows() {
        let core = GraphCore::new();
        for id in ["a", "b", "c"] {
            core.add_node(id.into(), blob(json!({"type": "Doc"})));
        }
        for (from, to) in [("a", "b"), ("b", "c")] {
            core.add_edge(
                from.into(),
                to.into(),
                blob(json!({"relationship": "CITES"})),
            )
            .unwrap();
        }
        let view = core.analysis_snapshot();
        let semantic = SemanticStore::new();
        let input = RowSet::from_ids(vec!["a".into()]);
        let tight = PlanCtx::new(&view, &semantic).with_budget(Budget {
            max_result_rows: 10,
            max_traversal_visits: 2,
            max_series_work: Budget::DEFAULT_MAX_SERIES_WORK,
            max_groups: Budget::DEFAULT_MAX_GROUPS,
            max_shape_nodes: Budget::DEFAULT_MAX_SHAPE_NODES,
            max_interactive_nodes: None,
        });
        let err = traverse_op(&tight, "CITES", 2, 2, input.clone()).unwrap_err();
        assert!(err.starts_with(BUDGET_EXCEEDED), "{err}");
        assert!(err.contains("max_traversal_visits = 2"), "{err}");

        let boundary = PlanCtx::new(&view, &semantic).with_budget(Budget {
            max_result_rows: 10,
            max_traversal_visits: 3,
            max_series_work: Budget::DEFAULT_MAX_SERIES_WORK,
            max_groups: Budget::DEFAULT_MAX_GROUPS,
            max_shape_nodes: Budget::DEFAULT_MAX_SHAPE_NODES,
            max_interactive_nodes: None,
        });
        assert_eq!(
            traverse_op(&boundary, "CITES", 2, 2, input).unwrap().ids(),
            vec!["c".to_string()]
        );
    }
}
