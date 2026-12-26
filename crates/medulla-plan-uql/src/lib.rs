//! Layer: engine.
//! medulla-plan-uql: the UQL serving, temporal-rule and proof-suite partition of
//! `medulla-plan` moved out as a sibling crate (hard cutover, no re-exports).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// A DuckDB file as a read-only foreign source (MEDULLA-UNIFIED-DATA-PLANE-R020.2.2).
#[cfg(feature = "source-duckdb")]
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod duckdb_foreign;

// MEDULLA-FEDERATED-QUERY-R081.9.3 / R081.9.7.3: graph-backed hierarchy sources of a round.
#[cfg(feature = "query")]
#[allow(missing_docs)]
pub mod hierarchy_source;

// MEDULLA-FEDERATED-QUERY-R081.10: the clock basis of evidence and the bounded second pass.
#[cfg(feature = "query")]
#[allow(missing_docs)]
pub mod retrieval_clock;

/// The UQL text front-end (CONCEPT:AU-KG.query.top-nodes-by-degree) — `uql::parse(text) -> wire::Plan`. It
/// is a pure parser (lexer + recursive descent, NO DataFusion), so it ships in a
/// default/Pi build alongside the algebra/cost/IR; only EXECUTION of the resulting
/// Plan is `query`-gated.
#[allow(missing_docs)]
pub mod uql;

/// Temporal rule derivation with a persisted origin chain (MEDULLA-FEDERATED-QUERY-R006.1).
#[allow(missing_docs)]
pub mod rules;

/// Watermark change capture for an attached SQLite file
/// (MEDULLA-UNIFIED-DATA-PLANE-R015.2.2.2). Pure `std` over the SQLite format reader.
#[allow(missing_docs)]
#[cfg(feature = "federation")]
pub mod sqlite_capture;

// The server-side embedder seam proofs (CONCEPT:MEDULLA-KG.compute.no-embedder-bound-op/412): `RANK BY ~ "text"`
// (`Op::RankEmbed`) resolves the text to a query vector via the embedder bound on the
// `PlanCtx` and ranks identically to the literal-vector oracle; an unbound embedder is a
// clean typed error; the `HashEmbedder` fallback is deterministic. Gated on `query`.
#[cfg(all(test, feature = "query"))]
mod embedder_tests;

// EH-564/EH-565: a candidate-restricted vector `Rank` is exact and complete.
#[cfg(all(test, feature = "query"))]
mod vector_rank_tests;

// The lexical BM25 `RankText` + RRF `FuseRrf` hybrid proofs (CONCEPT:AU-KG.query.text-spatial-time).
#[cfg(all(test, feature = "text"))]
mod text_tests;

// The spatial `SpatialScan` + `Spatial{Within,DWithin}` executor proofs
// (CONCEPT:MEDULLA-KG.ontology.singles-concept): a bbox R-tree scan + geometry filters compose with the graph/
// vector legs in ONE plan.
#[cfg(all(test, feature = "geo"))]
mod geo_tests;

// The document/JSON `Pred::JsonPath` executor proofs (CONCEPT:MEDULLA-KG.compute.json-deep-indexing): deep JSONPath
// existence / `->>`-equality / `@>`-containment filters apply per-row against the stored
// JSON and compose with the graph/vector legs in ONE plan.
#[cfg(all(test, feature = "query"))]
mod docjson_tests;

// The event-stream / CEP `Op::Cep` executor proofs (CONCEPT:MEDULLA-KG.query.pipelined-execution): a layer scan
// seeds a time-ordered event stream, then the bounded NFA (sequence/within/absence over
// sliding/tumbling windows) narrows it — cross-modal graph→stream in ONE plan.
#[cfg(all(test, feature = "stream"))]
mod stream_tests;

// The multimodal sensor-fusion `Op::SensorFuse` executor proofs (CONCEPT:MEDULLA-KG.query.multi-rate-sensor-stream): three
// heterogeneous sensor layers (scalar + tensor-frame blob) at different rates are
// resolved off the snapshot, time-aligned to a common clock via medulla-tsdb's ASOF-backed
// `sensor_fuse`, and emitted as fused rows that compose with the graph/vector legs.
#[cfg(all(test, feature = "timeseries"))]
mod sensor_fuse_tests;

// Cross-modal SEAM regression proofs (CONCEPT:MEDULLA-KG.ingest.timeseries-source-mid-pipeline): mid-pipeline composition of a
// semantic (`Reason`), sensor (`SensorFuse`) or tensor (`TensorScan`) SOURCE op feeding
// a downstream `Traverse`/`Rank`/reorder in ONE plan == the hand-wired oracle. Gated at
// the module level on `query`; each proof is additionally `cfg`-gated on its modality
// feature (`owl`/`timeseries`/`tensor`), so the module compiles under any `query` subset.
#[cfg(all(test, feature = "query"))]
mod cross_modal_seam_tests;

// Vector ⇄ reasoning cross-txn write→read consistency (CONCEPT:MEDULLA-KG.compute.concept-6): a freshly
// written node (embedding + reasoner-subsumed type) is BOTH ANN-ranked AND
// reasoner-included by the next `[Reason |> Rank]` plan; an embedding update is reflected
// by the next ANN pass. Needs the OWL reasoner + the vector ranker, so it is gated on `owl`.
#[cfg(all(test, feature = "owl"))]
mod vector_reasoning_tests;

// The probabilistic `Op::Probabilistic` executor proofs (CONCEPT:MEDULLA-KG.compute.uncertainty-values): a layer scan
// seeds distribution-bearing nodes, then a closed-form probabilistic query (expectation /
// marginal / conditional posterior / seeded sample) scores + ranks each row's stored
// `Distribution`, composing uncertainty with the graph/vector legs in ONE plan.
#[cfg(all(test, feature = "probabilistic"))]
mod probabilistic_tests;

// The epistemic belief/evidence executor proofs (CONCEPT:MEDULLA-KG.epistemic.epistemic-substrate,
// E2): `EvidenceFor`/`Contradicts`/`SupportedBy` seed-or-filter by classified edge kind,
// `ConfidenceOp`/`SourceReliability` re-score by propagated belief, `BeliefAsOf` composes the
// bitemporal filter with propagation (diverging from the pure-alias `VALID AS OF` on a
// bitemporal fixture), and `ExplainBelief` flattens the justification tree — composing with
// the graph/vector legs in ONE plan (`[Scan, EvidenceFor, Rank]`).
#[cfg(all(test, feature = "epistemic"))]
mod epistemic_tests;

// Lane C proofs (CONCEPT:MEDULLA-KG.query.native-time-series): mid-pipeline OWL `Op::Reason` (a confidence-preserving
// FILTER, not only a leaf source — `Rank → Reason → Traverse`) + the native medulla-tsdb
// `Op::TsScan` SOURCE (tsdb-in-plan fusion), over a hand-built `PlanCtx`. Compiles when
// EITHER feature is on; each test is additionally gated on the one it needs.
#[cfg(all(test, any(feature = "owl", feature = "timeseries")))]
mod tsdb_scan_tests;

// EH-522 — UQL `DERIVE` end to end (parser → serve → executor) against the kernels.
#[cfg(all(test, feature = "timeseries"))]
mod derive_tests;

// The ADVANCED cross-modal seam proofs (CONCEPT:MEDULLA-KG.compute.asof-valid-t-sources..MEDULLA-389): the richest 3+-modality
// fused plans over a hand-built `PlanCtx` — bitemporal reason→vector→traverse (owl),
// federation fusion + fail-closed named source (federation), geo×vector×temporal (geo),
// tensor×graph×vector + CAS dedup (tensor), CEP×graph×tsdb window (stream+timeseries), and
// probabilistic×owl×vector + MMR (owl+probabilistic). Module-gated on `query`; each proof
// is additionally `cfg`-gated on the modality feature(s) it needs.
#[cfg(all(test, feature = "query"))]
mod advanced_crossmodal_tests;
