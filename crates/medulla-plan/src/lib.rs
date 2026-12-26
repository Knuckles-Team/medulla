//! Layer: engine.
//! # medulla-plan — the unified cross-modal query planner (CONCEPT:AU-KG.compute.vector/209)
//!
//! ONE query plan that *filters (relational) → traverses (graph) → ranks (vector)*
//! over the SAME off-lock snapshot in a single execution — instead of three siloed
//! surfaces (DataFusion SQL, petgraph BFS, vector kNN) stitched together by the
//! caller across three round-trips. This is the production increment of the Wave-7
//! feasibility spike (`repo://reports/spike-unified-findings.md`).
//!
//! ## The closed algebra
//!
//! The intermediate that flows between operators is a [`RowSet`] — an ordered id set
//! carrying optional scores. Graph, table and vector results are all reducible to
//! "ids + score", so that is the shared currency, and every operator is
//! `(RowSet) -> RowSet`. A plan is just an ordered `Vec<Op>`
//! ([`algebra::Op`]: `Scan | Filter | Traverse | Rank | Limit`), so any op's output
//! is a legal input to any op — a CLOSED algebra. That is what a SQL+graph+vector
//! unification needs and what a federation-of-three-engines cannot give you (it has
//! to round-trip through three result encodings).
//!
//! ## Reusing the existing legs (NOT a new engine)
//!
//! This is a thin BESPOKE planner SEQUENCING the legs the engine already has — it
//! does NOT reimplement SQL or the graph/vector engines:
//!  * `Filter`   runs **real DataFusion** (`medulla_sql::sql::exec_sql` over the
//!    schema-on-read `nodes` provider) — DataFusion stays the relational sub-engine.
//!  * `Traverse` is petgraph BFS over the `GraphView` topology (the relationship is
//!    read from the edge property blob, matching medulla-query/cypher).
//!  * `Rank`     is the `SemanticStore` vector kNN.
//!
//! ## Cost-based reorder (CONCEPT:MEDULLA-KG.query.concept-14)
//!
//! [`cost::CostModel`] orders an adjacent `(Filter, Rank)` pair filter-first vs
//! vector-first by selectivity — the cross-modal reorder a unified planner exists to
//! make. Both orders return the same set; only the work differs.
//!
//! ## Feature gating
//!
//! The DataFusion `Filter` leg — and [`Plan::execute`], which needs it — live behind
//! the `query` cargo feature. A default build links NO DataFusion: the algebra, the
//! cost model, the IR and the dep-free graph/vector legs all compile (the Pi
//! contract). The facade gates this crate's `query` exactly as it gates `medulla-query`.
//!
//! ## Explicitly deferred to later increments
//!
//! Per the spike's incremental binding order, these are NOT in this increment:
//!  * **Reason-in-plan** — a datalog fixpoint `Op::Reason` (transitive closure with
//!    iteration bounds / semi-naïve evaluation).
//!  * **Projected columns** — carrying full property rows across the boundary
//!    (projection pushdown) instead of re-materializing from the snapshot.
//!  * **Blob / object source ops** — another leaf source joined by id.
//!  * **Cross-modal write ACID** — running the plan inside one `GraphTxn` and writing
//!    back inferred edges/embeddings atomically.
//!  * **Cross-shard** — per-shard sub-plans + a coordinator merge + traversal
//!    frontier forwarding (the multi-quarter piece).

// MEDULLA-UNIFIED-DATA-PLANE-R020.2.1 — warehouse federation pushdown-transport
// dispatch: Arrow Flight SQL vs. native per WarehouseSourceKind, with a
// refusal for an invalid config or an unmet Flight SQL preference. Pure
// `std` + `medulla-types`, no I/O; issuing the pushed-down query is a later
// child.
pub mod modality;
pub mod warehouse_pushdown;
/// The engine-backed reader of warehouse and lake foreign sources
/// (MEDULLA-UNIFIED-DATA-PLANE-R020.2.2).
#[cfg(feature = "federation")]
pub mod warehouse_reader;
// MEDULLA-UNIFIED-DATA-PLANE-R005 — mapping approval-state machine for named R2RML
// virtual graphs; an unapproved or model-only mapping refuses to be queried.
pub mod virtual_graph_mapping;
// MEDULLA-UNIFIED-DATA-PLANE-R011 — typed freshness route and a bounded
// read-your-writes wait, refusing an unbounded (zero-timeout) wait.
pub mod freshness_router;
// MEDULLA-FEDERATED-QUERY-R654.2/.7: code context (anchor resolution, bounded
// expansion, hub ranking) and symptom diagnosis kernels.
#[cfg(feature = "query")]
pub mod code_context;
// MEDULLA-FEDERATED-QUERY-R081.101: reusable compressed document state and decoding-free rerank.
#[cfg(feature = "query")]
pub mod doc_state;
// MEDULLA-FEDERATED-QUERY-R081.11 / R081.3: one served retrieval round.
#[cfg(feature = "query")]
pub mod retrieval_round;
// MEDULLA-FEDERATED-QUERY-R081.102: the distilled rerank head scorer and its champion gate.
#[cfg(feature = "query")]
pub mod retrieval_head;
// MEDULLA-FEDERATED-QUERY-R736.2: candidate expansion of the evidence forest.
#[cfg(feature = "query")]
pub mod evidence_forest;
// MEDULLA-FEDERATED-QUERY-R082.2: the retrieval stop rule.
#[cfg(feature = "query")]
pub mod retrieval_stop;
// MEDULLA-FEDERATED-QUERY-R081.8.2: bounded retrieval feedback and critique.
#[cfg(feature = "query")]
pub mod retrieval_feedback;
// MEDULLA-FEDERATED-QUERY-R083.2: support-first arbitration of prior and retrieved answers.
#[cfg(feature = "query")]
pub mod retrieval_arbitration;
// MEDULLA-FEDERATED-QUERY-R650.1: context bundle model and certified compile.
#[cfg(feature = "query")]
pub mod context_bundle;
// MEDULLA-FEDERATED-QUERY-R653.1: serde-stable `CorpusRetrieve` request and row types.
pub mod corpus_retrieval;
// MEDULLA-FEDERATED-QUERY-R653.11: the caller's projected core seen through `CorpusView`.
pub mod corpus_core_view;
// MEDULLA-FEDERATED-QUERY-R702.2: search-task synthesis — the multi-hop clue
// chain, the four linear shortcut detectors and the bounded refinement loop,
// over the MEDULLA-FEDERATED-QUERY-R702.1 record types of medulla-work-types.
pub mod search_task;

// MEDULLA-FEDERATED-QUERY-R651.1 — query understanding model (filters, intent, expansion port types).
pub mod query_understanding;
// MEDULLA-FEDERATED-QUERY-R039.1.3 — the engine-local modality encoder registry.
#[cfg(feature = "query")]
pub mod embed_registry;
// MEDULLA-FEDERATED-QUERY-R652.1 — rerank scorer port, calibration curve and receipt types.
#[cfg(feature = "query")]
pub mod rerank;

// The natural-language → query planning seam (CONCEPT:MEDULLA-KG.query.core-query-input) + the concrete standalone
// `UreqNlPlanner` (CONCEPT:MEDULLA-KG.query.fence-stripper). The `NlPlanner` trait + the `plan_and_execute*`
// helpers are pure (only touch the existing `uql::parse` + `execute`), so they ride the
// `nl-query` feature which IMPLIES `query`; the concrete `UreqNlPlanner` inside is
// additionally gated on `nl-query` (it pulls the shared `ureq` rustls client). Kept OUT
// of pi.
/// ClickHouse attached-source driver config + connect/refusal path
/// (MEDULLA-UNIFIED-DATA-PLANE-R017.2.1). Pure `std`, always compiled: no heavy HTTP/native
/// client dependency is needed until the live slice (`R017.2.2`) issues real requests.
pub mod clickhouse_connection;
/// Pushdown to a peer engine, end to end (they run `uql::serve::run_statement`, so they sit above federation).
#[cfg(all(test, feature = "federation"))]
mod engine_peer_tests;
/// Live MySQL and MariaDB catalog read and type map (MEDULLA-UNIFIED-DATA-PLANE-R014.2.2).
#[cfg(feature = "federation-sql")]
pub mod mysql_catalog;
#[cfg(feature = "federation-sql")]
pub mod postgres_catalog;
/// Oracle/Db2 attached-source driver config + connect/refusal path
/// (MEDULLA-UNIFIED-DATA-PLANE-R018.2.1). Pure `std`, always compiled: no driver/ODBC
/// client dependency is needed until the live slice (`R018.2.2`) issues real reads.
pub mod relational_connection;

// The hierarchical-retrieval surface (CONCEPT:MEDULLA-KG.retrieval.bounded-drill): the retriever + its accessor
// traits + the structured result + the flat-top-k baseline, so a caller names them
// through medulla-plan.
/// The Lane-0 shared cost traits A's optimizer + B's runtime both read
/// (CONCEPT:MEDULLA-KG.query.cost-cardinality-traits): the per-op [`cost::Cardinality`] estimator
/// and the [`cost::CostEstimate`] triple. Gated on `query` (the estimator borrows `PlanCtx`);
/// this tier only defines the shape — no estimator is wired, so behavior is unchanged.
/// The `PROPAGATE` cone as plain ids (EH-526): what a standing impact watch recomputes.
/// The in-txn tsdb read-your-own-writes staged-series overlay (CONCEPT:MEDULLA-KG.query.txn-tsdb-read-your).
/// The typed DAG plan surface (CONCEPT:MEDULLA-KG.query.plan-dag, E5): the node/edge shape plus
/// its physical executor, so a caller building a genuine multi-branch plan names them
/// through `medulla_plan` directly (mirroring how `Op`/`Plan` are re-exported from `algebra`).
/// The incremental-matview surface (MEDULLA-INCREMENTAL-VIEWS-R001): the Z-set
/// delta model + the circuit a caller compiles a `Plan` into and folds CDC deltas through.
/// The RowSet v2 surface (CONCEPT:MEDULLA-KG.query.knowledge-set): the enriched, ready-to-consume
/// row/set shape a caller builds from a finished `RowSet` + the `GraphView` it ran over.
/// The Arrow-columnar `KnowledgeBatch` surface (CONCEPT:MEDULLA-P1-2): the RecordBatch-
/// backed columnar projection of a `KnowledgeSet` and its row type.
/// The Lane-0 foundation seams the follow-on lanes hang off (append-only): the logical-plan
/// optimization hook `plan_optimize` (CONCEPT:MEDULLA-KG.query.plan-optimize-seam — Lane A's cost
/// optimizer fills its body) and the physical `Driver` execution trait + its `SerialDriver`
/// impl (CONCEPT:MEDULLA-KG.query.exec-driver-seam — Lane B swaps in a parallel driver). Both are
/// identity/serial in this tier, so `execute` is behavior-identical.
/// The Lane B physical runtime surface (CONCEPT:MEDULLA-KG.query.parallel-runtime): the
/// `execute_ops` driver-dispatch `execute` routes through (always, on `query`), plus — only
/// on the opt-in `par-runtime` feature — the rayon-morsel `ParallelDriver` and its
/// `RuntimeConfig` (pool width / spill budget, from `MEDULLA_EXEC_THREADS` /
/// `_SPILL_MB`). A default build has neither; `execute_ops` dispatches to `SerialDriver`,
/// byte-for-byte the prior fold.
/// Lane A's cross-modal optimizer surface (CONCEPT:MEDULLA-KG.query.xmodal-cost-optimizer): the
/// `optimize(plan, ctx) -> Plan` rule-engine entry point `plan_optimize` drives, its
/// `enabled()` runtime kill-switch, and the plan-time cardinality/cost estimators the rules
/// read (`ModalityCardinality` + the snapshot-memoized `PlanStats` catalog).
/// The DAG-aware optimizer (CONCEPT:MEDULLA-KG.query.dag-optimizer, E5 phase 3) — [`optimizer::optimize_dag`]
/// reorders ops within each maximal linear chain segment of a [`dag::PlanDag`] through the
/// SAME rule engine `optimize` drives, never crossing a branch/fan-out boundary (the DAG
/// generalization of the MEDULLA-405 adjacency guard).
/// The adaptive re-optimization hook (CONCEPT:MEDULLA-KG.query.adaptive-reoptimization): re-cost and,
/// if warranted, re-order the not-yet-executed tail of a plan once an earlier op's ACTUAL
/// output cardinality diverges from what plan-time estimation predicted — the runtime feedback
/// loop beyond the static, once-per-`optimize()` cost decision. Auto-wired into
/// [`exec::run_with_adaptive_reopt`] (both [`exec::SerialDriver`] and the opt-in
/// `par-runtime` `runtime::ParallelDriver` share that one loop), so every ordinary
/// `Plan::execute` already calls this after each op; see [`optimizer::reoptimize_remaining`]
/// for the divergence threshold.
/// The learned-cost queryable-artifact surface (CONCEPT:MEDULLA-KG.query.adaptive-reoptimization,
/// W4.12 phase 2): the process-wide [`learned_cost::LearnedCostStore`], its serializable
/// [`learned_cost::CostCorrectionArtifact`] snapshot, and the runtime opt-in flag —
/// re-exported at the crate root mirroring [`optimizer::enabled`]'s `cost_opt_enabled`
/// re-export above.
/// The server-side text→vector embedder seam (CONCEPT:MEDULLA-KG.compute.no-embedder-bound-op): the `TextEmbedder` trait
/// backing the UQL `RANK BY ~ "text"` (`Op::RankEmbed`) NL→vector resolver, plus the
/// deterministic `HashEmbedder` fallback for tests/offline use. A facade binds a concrete
/// model onto a `PlanCtx` via `with_embedder`.
/// The full, un-flattened E1 justification tree behind `EXPLAIN BELIEF` (E5 phase 4,
/// CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate) — mirrors `Op::ExplainBelief`'s RowSet
/// projection but returns the verbatim `medulla_epistemic::JustificationGraph` a standalone
/// `Method::ExplainBelief` wire-projects (mirroring `Method::OwlExplain`'s `ProofNodeWire`).
// The NL→query seam surface (CONCEPT:MEDULLA-KG.query.core-query-input/MEDULLA-080): the trait + the LLM-optional
// `Option<&dyn NlPlanner>` entry point, and the concrete `UreqNlPlanner`.
// Re-export the federation surface so a caller naming a foreign source goes through
// medulla-plan: the trait + the spec-dispatcher.
// The federation NAME-RESOLUTION seam (CONCEPT:MEDULLA-KG.query.closure-backed-source): the by-name registry + the
// registerable owned source kinds (spec-backed / table / closure) + the shared handle.
// These complete `Op::Foreign` / a `Named` `Op::ForeignScan` — a name → live source →
// rows resolution the executor consults via `PlanCtx::with_foreign`.
// The lexical surface (CONCEPT:AU-KG.query.text-spatial-time) — the BM25 index, the hit row and
// the RRF helper — is named through `medulla_text` by a caller wiring a text plan.
// The `PlanCtx::with_text` search-surface trait (CONCEPT:MEDULLA-KG.query.served-text-index-binding) — a facade
// implements this over its OWN maintained persistent index (rather than a plain
// `medulla_text::TextIndex`) to push a served `RankText`/`FuseRrf` leg down into it.
// The `PlanCtx::with_spatial` search-surface trait (CONCEPT:MEDULLA-KG.storage.incremental-spatial, L37) — mirrors
// `TextSource`: a facade implements this over its OWN maintained persistent spatial
// index to push a served `Op::SpatialScan` down into it.
#[cfg(all(test, feature = "query"))]
mod tests;

// The OWL `Reason` + SPARQL `SparqlBgp` source-op compose-oracle proofs
// (CONCEPT:MEDULLA-KG.ontology.concept-12).
#[cfg(all(test, feature = "owl"))]
mod owl_tests;

// The array/tensor `TensorScan` + `TensorOp` executor proofs (CONCEPT:MEDULLA-KG.storage.content-addressed-dedup): a
// layer scan seeds tensor-bearing nodes, then slice/reduce/elementwise ops apply
// per-row and compose with the graph/vector legs in ONE plan.
#[cfg(all(test, feature = "tensor"))]
mod tensor_tests;

pub mod document_connection;
