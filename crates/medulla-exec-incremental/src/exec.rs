//! The shared execution core of the incremental cut (MEDULLA-CONTRACT-R076.3 row 16):
//! the [`PlanCtx`] context every physical operator reads, the binding surfaces a served
//! path attaches to it (text / shape / spatial sources, embedder, reranker, decision and
//! usage logs), the [`AsOfPin`] bi-temporal pin, and the operator modules that execute
//! plans over the incremental layer — topic fusion, vector ranking, hard retrieval
//! constraints, SQL predicate text, the time-series stages (scan / derive / skill /
//! evaluate / motif), rule evaluation, the OWL reason closure and the foreign-source
//! seam. The stage dispatch, optimizer, cost models, DAG executor and runtime stay in
//! the upper `medulla-exec` crate, which depends on this one.

use medulla_graph_core::graph::GraphView;
use medulla_query_types::wire::{Op, TimeAxis};
use medulla_semantic_index::semantic::SemanticStore;
use serde_json::{Map, Value};

// EH-066 — the `DECISIONS` source over the caller's visible decision log.
pub mod decisions;
// The OWL membership closure behind `REASON` (and its `WITH PROOF` explanation, EH-448).
#[cfg(feature = "owl")]
pub mod reason;
// MEDULLA-TYPED-PACKS-R108.8 — the `USAGE` source over the caller's usage log.
pub mod usage;
// MEDULLA-FEDERATED-QUERY-R078.6 — the plan scope's allow set at every scan and vector leaf.
pub mod scope_allow;
// MEDULLA-BUSINESS-OPS-R002.7 — the `EVALUATE RULE` executor over medulla-numeric's rule registry.
#[cfg(feature = "numeric")]
pub mod evaluate_rule;
pub mod expand;
#[cfg(feature = "federation")]
pub mod foreign;
mod pred_sql;
// EH-522 — the `DERIVE` per-series incremental operators.
#[cfg(feature = "timeseries")]
pub mod derive;
// EH-522 — the `SKILL` predictive-skill report stage.
#[cfg(feature = "timeseries")]
mod skill;
// MEDULLA-FINANCE-PRIMITIVES-R002.2.3.15 — the `EVALUATE` kernel report stage.
#[cfg(feature = "timeseries")]
pub mod evaluate;
// EH-529 — the `MOTIF` / `DISCORD` query-by-example and matrix-profile search stage.
#[cfg(feature = "timeseries")]
mod motif;
// EH-521 — the `TSSCAN` source and the in-txn staged-series overlay it reads.
#[cfg(feature = "timeseries")]
mod tsscan;
// MEDULLA-FEDERATED-QUERY-R040.1.2 — hard retrieval constraints compiled to an id set.
pub mod constraints;
// MEDULLA-FEDERATED-QUERY-R040.2.1 — topic fusion backends.
pub mod topic;
pub mod vector_rank;

pub use decisions::DecisionSource;
#[cfg(feature = "timeseries")]
pub use derive::derive_op;
#[cfg(feature = "timeseries")]
pub use motif::motif_op;
pub use pred_sql::{referenced_properties, sql_literal, where_clause};
#[cfg(feature = "timeseries")]
pub use skill::skill_op;
#[cfg(feature = "timeseries")]
pub use tsscan::StagedSeries;
#[cfg(feature = "timeseries")]
pub use tsscan::{tsdb_scan_op, CommittedSeries};
pub use usage::{UsageSeries, UsageSource, UsageWindow};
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
    /// index is bound: a `RankText` is then refused `INDEX_NOT_READY`, because an empty answer
    /// would say that nothing matched (MEDULLA-FEDERATED-QUERY-R769.1). A TRAIT OBJECT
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
    /// fusion). `None` (the default) makes a `TsScan` a refusal `INDEX_NOT_READY`, unless the
    /// transaction has staged series of its own (MEDULLA-FEDERATED-QUERY-R769.1). A server/facade owns the store and threads it in via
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
    /// empty/unparsable query or an empty candidate set. An index that does not cover the
    /// graph is an error ([`index_not_ready`]) and never an empty list
    /// (MEDULLA-FEDERATED-QUERY-R769.1).
    fn search_within(
        &self,
        query: &str,
        candidates: &[&str],
        k: usize,
    ) -> Result<Vec<medulla_text::TextHit>, String>;
}

#[cfg(feature = "text")]
impl TextSource for medulla_text::TextIndex {
    fn search_within(
        &self,
        query: &str,
        candidates: &[&str],
        k: usize,
    ) -> Result<Vec<medulla_text::TextHit>, String> {
        Ok(medulla_text::TextIndex::search_within(
            self, query, candidates, k,
        ))
    }
}

/// The refusal of a stage whose index does not cover the graph it reads
/// (MEDULLA-FEDERATED-QUERY-R769.1). `what` names the index, `why` its state; neither names a row.
pub fn index_not_ready(what: &str, why: &str) -> String {
    format!(
        "{}: the {what} of this graph is {why}, so an answer could leave matches out. Ask again.",
        medulla_types_contract::contract::ServerErrorCode::IndexNotReady.as_str()
    )
}

/// The search of a layer by a box that [`PlanCtx::spatial`] binds: an adapter over the kept
/// spatial index of the graph. A plan without one builds an index over its rows, which only a
/// caller without a served graph does.
#[cfg(feature = "geo")]
pub trait SpatialSource: Send + Sync {
    /// Every node id in `layer` (the conventional `type` property, matching
    /// [`scan_label`]'s convention) whose maintained bounding box intersects `bbox`.
    /// Empty when no row of `layer` lies there; an index that does not cover the graph is an
    /// error ([`index_not_ready`], MEDULLA-FEDERATED-QUERY-R769.2).
    fn query_bbox(&self, layer: &str, bbox: [f64; 4]) -> Result<Vec<String>, String>;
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
pub fn pin_admits(
    pin: Option<AsOfPin>,
    properties: &serde_json::Map<String, serde_json::Value>,
) -> bool {
    pin.is_none_or(|p| p.admits(properties))
}

/// Decode a node's object properties from one graph snapshot, returning an empty
/// object for an absent or undecodable node.
pub fn node_props(view: &GraphView, id: &str) -> Map<String, Value> {
    view.node_properties
        .get(id)
        .and_then(|blob| medulla_types::msgpack::decode_property_value(blob).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

/// The node property listing the clearance labels a reader must hold.
const CLEARANCE_PROPERTY: &str = "clearance";
/// The clearance labels a node requires: a string, an array of strings, or none.
pub fn node_clearance(props: &serde_json::Map<String, serde_json::Value>) -> Vec<String> {
    match props.get(CLEARANCE_PROPERTY) {
        Some(serde_json::Value::String(label)) => vec![label.clone()],
        Some(serde_json::Value::Array(labels)) => labels
            .iter()
            .filter_map(|label| label.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}
