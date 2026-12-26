macro_rules! __eg_method_chunk_5 {
    (@acc [$($variants:tt)*]) => {
        __eg_method_step! {
        next = __eg_method_chunk_6, mirror = MethodSchemaChunk5, acc = [$($variants)*], own = [


    /// Native visualization render surface (D-VZ-1 lanes V4 "engine integration" /
    /// V6 "graph-native marks"): resolve a caller-provided `medulla_viz_core::ViewSpec`
    /// against a dataset (caller-supplied inline columns, or deterministic
    /// engine-side synthetic data) and render it to static PNG/SVG/PDF bytes, or
    /// fetch the mark x surface capability matrix. ONE variant wrapping an
    /// internal op enum — mirrors `AnalyticsJob { op }`/`Statechart { op }` above
    /// — so the whole render surface costs exactly one `Method` arm. Gated `viz`;
    /// the handler (`src/server/handlers/viz.rs`, facade feature
    /// `viz-static-export`) self-routes in `dispatch.rs` before the per-graph
    /// chain — a render is NOT graph-scoped (it resolves a FRESH per-request
    /// `ColumnStore`, never a live graph read), exactly like `AnalyticsJob`/
    /// `Statechart` above. V4-LITE, not full V4: no tile cache, no provenance
    /// inherited from a durable job, no view over a resident `GraphCore` — see
    /// `crate::viz`'s module doc.
    #[cfg(feature = "viz")]
    Viz {
        op: medulla_query_types::viz::VizOp,
    },


    // ── Query (SQL + Cypher) ──────────────────────────────────────────
    // Read-only relational query surface (CONCEPT:MEDULLA-KG.query.read-only-sql-query). `SELECT … FROM
    // nodes …` over ONE graph via DataFusion, gated behind the facade `query`
    // feature; in a slim build the variant falls to the not-built catch-all.
    // `params_msgpack` is reserved for future bound parameters.
    Sql {
        query: String,
        #[cfg_attr(feature = "contract-schema", schemars(with = "Vec<u8>"))]
        #[serde(default, with = "serde_bytes")]
        params_msgpack: Vec<u8>,
    },

    // Read-only Cypher query surface (CONCEPT:MEDULLA-KG.query.dep-free-behind). A `MATCH … WHERE … RETURN
    // … LIMIT …` over ONE graph, compiled to the engine's own primitives (the
    // medulla-core label index, `vf2_subgraph_match`, and petgraph BFS) — NO DataFusion,
    // so it ships in the lean Pi build behind the facade `cypher` feature. Reuses
    // the same `QueryResult` carrier as `Sql` (returned via `ResultPayload::raw`):
    // a Cypher RETURN is the same columns+row-blobs shape, so no new payload
    // variant. In a build without `cypher` the variant falls to the not-built
    // catch-all.
    CypherQuery {
        query: String,
        /// Exact requested execution authority; no implicit or inferred mode.
        mode: CypherMode,
        /// Name of a registered graph view (`RegisterGraphView`): the read compiles over
        /// the view's approved mappings and reads the sources live, with no copy
        /// (MEDULLA-UNIFIED-DATA-PLANE-R038.6.3). Absent keeps the native graph path.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        view: Option<String>,
    },

    // Read-only GraphQL query surface (CONCEPT:MEDULLA-KG.query.sparql-completeness). A GraphQL `query`
    // operation whose root fields are node TYPES (label-scan + `first`/`limit` +
    // property-equality args) with nested EDGE selections (relationship traversal),
    // compiled to scans + BFS over the SAME GraphView the Cypher executor reads
    // (medulla-graphql — pure-Rust, NO async-graphql/DataFusion). Returns the GraphQL
    // `{"data": …}` JSON via `ResultPayload::raw`. Gated behind the facade `graphql`
    // feature (kept OUT of pi/default — async-graphql-free but still node/cluster/
    // full only); in a build without it the variant falls to the not-built catch-all.
    #[cfg(feature = "graphql")]
    GraphQl {
        query: String,
        /// Optional GraphQL `$variables` — a JSON object bound at execution
        /// (CONCEPT:MEDULLA-KG.query.fragments-variables-directives variables, wired through the wire path as an MEDULLA-064
        /// follow-up). The handler binds these via `execute_with_variables`
        /// (`@skip`/`@include` + `$var` args). `None` is encoded explicitly and means
        /// an empty binding.
        #[serde(deserialize_with = "deserialize_required_option")]
        variables: Option<serde_json::Value>,
    },


    /// Pull one bounded Arrow `KnowledgeBatch` from any served query family.
    /// `cursor=None` opens a snapshot; passing the returned cursor resumes only
    /// when authority, graph snapshot, query, schema and batch size still match.
    /// This is the sole native result contract and returns bounded Arrow IPC.
    #[cfg(feature = "knowledge-batch")]
    KnowledgeStream {
        request: medulla_ingestion_types::knowledge_stream::KnowledgeStreamRequest,
    },


    // ── Unified cross-modal query (CONCEPT:AU-KG.compute.vector/209) ──────────────────
    // ONE plan that filters (relational/DataFusion) → traverses (graph/BFS) →
    // ranks (vector/kNN) over the SAME off-lock snapshot, instead of three siloed
    // round-trips. The `plan` is the serializable [`crate::wire::Plan`] AST (an
    // ordered list of `Scan|Filter|Traverse|Rank|Limit` ops over a shared RowSet);
    // the bespoke planner (medulla-plan) sequences the existing legs and applies a
    // cost-based filter-vs-vector reorder (CONCEPT:MEDULLA-KG.query.concept-14). Read-only this
    // increment. Gated behind the facade `query` feature (the FILTER leg needs
    // DataFusion); in a slim build the variant falls to the not-built catch-all.
    // Result via `ResultPayload::raw` — a list of `[id, score|nil]` rows.
    #[cfg(feature = "query")]
    UnifiedQuery {
        plan: medulla_query_types::wire::Plan,
        /// Optional host-driven foreign-read execution bound to this exact plan.
        #[serde(default)]
        foreign_execution: Option<medulla_catalog_types::foreign_read::ForeignReadExecutionRef>,
        /// Alternative bounded set of completed sources for a multi-source plan.
        /// The single and multi-source forms are mutually exclusive.
        #[serde(default, skip_serializing_if = "medulla_method_contract::contract::BoundedVec::is_empty")]
        foreign_executions: medulla_method_contract::contract::BoundedVec<medulla_catalog_types::foreign_read::ForeignReadExecutionRef, 16>,
        /// MEDULLA-REPO-INGEST-R006.3: serve a revision-bound code map of an
        /// indexed repository instead of running `plan` (which must then be
        /// empty). The answer is a `CodeMapResult`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code_map: Option<Box<medulla_types::code_map::CodeMapQuery>>,
        /// MEDULLA-SDLC-R014.13: serve the spec intelligence report (overlap clusters and
        /// shape violations of the spec rows) instead of running `plan` (which must then be
        /// empty). The answer is a `SpecIntelligenceReport`; the read writes nothing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spec_report: Option<Box<medulla_types::spec_report::SpecReportQuery>>,
        /// MEDULLA-FEDERATED-QUERY-R731: `interactive` (the default) runs within the
        /// node budget; `analytical` submits a durable job and answers its record.
        #[serde(default, skip_serializing_if = "medulla_query_types::wire::LatencyClass::is_interactive")]
        latency_class: medulla_query_types::wire::LatencyClass,
        /// MEDULLA-FEDERATED-QUERY-R040.1.7: the one carrier of hard retrieval
        /// constraints, topic fusion and the modality pair. Validated before any
        /// snapshot is taken and bound onto the plan context.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        retrieval: Option<Box<medulla_index_types::retrieval_request::RetrievalRequest>>,
    },


    // ── Retrieval feedback (MEDULLA-FEDERATED-QUERY-R705.3) ──────────────────────
    /// Record one explicit feedback event on a document. A caller sends only `upvote` or
    /// `downvote`; the engine replaces `stamp` with the verified tenant and principal.
    RetrievalFeedbackRecord {
        document_ref: String,
        kind: medulla_result_types::feedback_event::FeedbackKind,
        weight: f64,
        #[serde(default)]
        stamp: Option<medulla_result_types::feedback_event::FeedbackStamp>,
    },

    // ── UQL — the one query-TEXT surface (UQL-07/08/09, EH-434) ─────────────────
    // The human/agent-writable counterpart of `UnifiedQuery`: a UQL statement whose
    // pipelines parse (`medulla_uql::parse_statement`) into the SAME `wire::Plan` ops
    // `UnifiedQuery` carries. Typed `$name` `params` bind as VALUES (never spliced into
    // the text); `EXPLAIN` (plan, per-stage estimated rows, incremental-maintainability —
    // no execution) and `PROFILE` (execute, per-stage rows + time); `LET … FROM/JOIN`
    // programs (a PlanDag); `RETURN` score channels; `WITH PROOF` / `WITH KNOWLEDGE`
    // row annotations. Runs over the same RLS-filtered off-lock snapshot and served
    // index bindings as `UnifiedQuery`. Read-only. Result: [`crate::wire::UqlResult`]
    // via `ResultPayload::raw`. (Replaced the rows-only `UnifiedQueryText`, EH-434; inside a
    // transaction the same statement is `TxnUql`.)
    #[cfg(feature = "query")]
    Uql {
        text: String,
        #[serde(default)]
        params: std::collections::BTreeMap<String, medulla_query_types::wire::UqlParam>,
        /// Plan the exact executable text and return server-owned foreign-read
        /// pins without executing it. The later ordinary UQL request must use
        /// the same text and typed parameters when presenting the execution ref.
        #[serde(default, skip_serializing_if = "is_false")]
        prepare: bool,
        /// Host-driven foreign-read executions bound to this exact text and
        /// parameter map: one per approved source the statement reads, so one
        /// statement can join several sources (DECISIONS FQ-UQL-MULTI).
        #[serde(default, skip_serializing_if = "medulla_method_contract::contract::BoundedVec::is_empty")]
        foreign_executions: medulla_method_contract::contract::BoundedVec<medulla_catalog_types::foreign_read::ForeignReadExecutionRef, 16>,
        /// MEDULLA-DECISION-ENGINE-R144.8: the caller's result budget. The engine clamps it
        /// field-wise to the tenant ceiling (`indexless.*` knobs) and answers the applied budget
        /// and the spent cost in `UqlResult::Rows.cost`. Absent means the statement is
        /// unmetered, exactly as before; a present budget is never widened.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        budget: Option<medulla_query_types::indexless_cost::IndexlessBudget>,
    },


    // ── EXPLAIN surfaces (CONCEPT:MEDULLA-KG.query.plan-dag, E5 phase 4) ──────────────────
    // Diagnostics over the SAME `wire::Plan` `UnifiedQuery` carries — no new execution
    // path, just introspection into what the planner did / would do. Read-only.
    /// `EXPLAIN PLAN` — serialize `plan` as a [`crate::wire::Plan`]::PlanDag conversion
    /// (a linear plan is a degenerate chain, CONCEPT:MEDULLA-KG.query.plan-dag) both BEFORE and
    /// AFTER the DAG-aware cost optimizer (`medulla_plan::optimizer::optimize_dag`), plus the
    /// active rule set (`medulla_plan::cost_opt_rule_names()`) — the optimizer rewrite trace.
    /// Returns an `ExplainPlanResult` via `ResultPayload::raw`. Gated `query` (same as
    /// `UnifiedQuery`).
    #[cfg(feature = "query")]
    ExplainPlan {
        plan: medulla_query_types::wire::Plan,
    },

    /// `EXPLAIN PROVENANCE` — run `plan` and, for each result row, resolve its
    /// EVIDENCE-FOR provenance (the SAME belief-substrate `EvidenceFor` resolution E2's
    /// `Op::EvidenceFor` op runs) over the `KnowledgeSet` (E3) row shape. With the
    /// `epistemic` feature OFF (or absent at runtime) every row's provenance is empty and
    /// `resolved` is `false` — the documented "no epistemic resolution ran" behavior E3's
    /// `KnowledgeSet` already carries (CONCEPT:MEDULLA-KG.query.knowledge-set). Returns an
    /// schema-generated `EvidenceBundle` via `ResultPayload::raw`. Gated `query`.
    #[cfg(feature = "query")]
    ExplainProvenance {
        plan: medulla_query_types::wire::Plan,
    },

    /// `EXPLAIN PROVENANCE BY IDS` (CONCEPT:MEDULLA-KB-CURRENCY) — the ID-seeded sibling of
    /// `ExplainProvenance`: skip the `Plan`/`Op` algebra entirely and resolve the SAME
    /// protocol evidence claims directly for `ids` — the
    /// shape a caller that already has a set of node ids from ANY other read path
    /// (a Cypher `MATCH`, a SQL `SELECT`, a prior `UnifiedQuery`) needs to "currency-
    /// upgrade" a plain id list into calibrated, cited, time-versioned rows without
    /// hand-building an `Op` plan first. `ids` is deduplicated, first-occurrence order
    /// preserved (mirrors `RowSet::from_ids`); an id absent from the graph is silently
    /// skipped (never fabricated). Returns an `EvidenceBundle` via
    /// `ResultPayload::raw`, byte-identical in shape to `ExplainProvenance`'s. Gated
    /// `query` (same as `ExplainProvenance`).
    #[cfg(feature = "query")]
    ExplainProvenanceByIds {
        ids: Vec<String>,
    },

    /// `EXPLAIN POLICY` — run `plan` against BOTH the caller's RLS-filtered snapshot and
    /// the UNFILTERED snapshot (reusing the SAME `medulla_isolation::isolation::IsolationLayer`
    /// `filter_view` every read path already applies), reporting which result rows the
    /// policy DENIED. With the `security` feature off (or no caller/RLS configured), no
    /// filtering applies and `policy_denied_ids` is always empty. Returns an
    /// `ExplainPolicyResult` via `ResultPayload::raw`. Gated `query`.
    #[cfg(feature = "query")]
    ExplainPolicy {
        plan: medulla_query_types::wire::Plan,
    },

    /// `EXPLAIN BELIEF <node_id>` — the FULL, un-flattened E1 justification tree
    /// (`medulla_epistemic::JustificationGraph`, via `medulla_plan::explain_belief_tree`) rooted at
    /// `node_id` — the standalone verbatim-tree surface E2's plan-`Op::ExplainBelief`
    /// (a flat `RowSet` projection) documents as a follow-up, mirroring
    /// `Method::OwlExplain`'s `ProofNodeWire`. Returns an `ExplainBeliefResult` via
    /// `ResultPayload::raw`. Gated `epistemic` (which implies `query`).
    ///
    /// `disclosure_level` (EPI-P3-4, L51) is `None` by default — the DEFAULT PATH IS
    /// UNCHANGED: the handler runs the classic un-redacted `explain_belief` and returns
    /// `ExplainBeliefResult` exactly as before this field existed. When `Some(_)`, the
    /// caller opts INTO the policy-aware, RLS-redacted proof
    /// (`medulla_epistemic::redact::explain_belief_redacted`, feature `epistemic-redaction`
    /// on the facade, which pulls `medulla-core/security`) — the handler then returns an
    /// `ExplainBeliefRedactedResult` INSTEAD of `ExplainBeliefResult` in the SAME
    /// `ResultPayload::raw` slot (the caller who set this field knows to decode the
    /// other type). The requested level is a CAP, never a grant: a caller may ask for a
    /// STRICTER view than their own RLS access earns (e.g. always request
    /// `ExistenceOnly` for a privacy-conscious display) but can never loosen what
    /// `explain_belief_redacted` computes from their actual access — see
    /// `medulla_epistemic::redact` module docs. If `epistemic-redaction` is OFF at build
    /// time, a request naming `Some(_)` gets an explicit error response (never a silent
    /// fall-back to the un-redacted tree — that would leak exactly what redaction
    /// exists to hide).
    #[cfg(feature = "epistemic")]
    ExplainBelief {
        node_id: String,
        // `skip_serializing_if` matches the client: it omits the key entirely
        // when the caller doesn't pass `disclosure_level` -- without this, the
        // server's own re-serialization (`Method::canonical_body_bytes`, used
        // to recompute the `eg2.` MAC) would emit an explicit `null` the
        // client never hashed, failing every un-redacted `explain_belief`
        // call with "Authentication failed" before it reaches this handler.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        disclosure_level: Option<DisclosureLevelWire>,
    },

    /// The Phase-3 acceptance capstone (EPI-P3-5, L53): "what do we believe, why, on
    /// exactly which evidence, under whose authority, at what time, with what
    /// uncertainty, and what would invalidate it" — for `node_id`, in ONE typed call
    /// (`medulla_epistemic::epistemic_status`, feature `epistemic-tms`). Composes belief
    /// (`is_believed`/confidence), the proof tree (`why`), the diagnostic (`why_not`,
    /// populated iff not believed), the counterfactual (`what_evidence_would_change_this`),
    /// and this claim's own bitemporal window — every sibling facet
    /// `medulla_epistemic::query` exposes for ONE claim, so those are not separately wired
    /// as their own `Method`s (a caller wanting just one gets it off this result).
    /// Returns an `EpistemicStatusResult` via `ResultPayload::raw`. Gated `epistemic`
    /// at the wire level; the HANDLER additionally requires `epistemic-tms` — a build
    /// with `epistemic` but not `epistemic-tms` falls to the graph_ops "not available
    /// in this build" catch-all (same convention as every other feature-gated arm).
    #[cfg(feature = "epistemic")]
    EpistemicStatus {
        node_id: String,
    },

    /// **what_changed**(tx_from, tx_to) (EPI-P3-5, L53): between two transaction times,
    /// which beliefs changed and why (`medulla_epistemic::what_changed`, feature
    /// `epistemic-tms`) — the one acceptance-query facet that is NOT a sub-field of
    /// `EpistemicStatus` (it is a whole-graph temporal DIFF, not a single claim's
    /// status), so it gets its own `Method`. Returns a `WhatChangedResult` via
    /// `ResultPayload::raw`. Same build-tier fallback convention as `EpistemicStatus`.
    #[cfg(feature = "epistemic")]
    WhatChanged {
        tx_from: u64,
        tx_to: u64,
    },

    /// Fenced recompute/writeback for one stale materialization. The expected source
    /// graph version must exactly match the durable reasoning projection watermark.
    /// Replicated serving commits an opaque recompute intent with the authoritative
    /// graph version fence, then the durable outbox worker resolves provenance from
    /// the graph post-image and fsyncs the side projection before acknowledging it.
    /// A late recompute fails with `STALE_RECOMPUTE_FENCE` rather than overwriting a
    /// newer invalidation.
    #[cfg(feature = "epistemic")]
    RecomputeMaterialization {
        derived_id: String,
        expected_source_graph_version: u64,
    },

    /// Seam 3 — query the CURRENT status (`"Fresh"`/`"Stale"`/`"Retracted"`, or
    /// absent if never registered) of a materialization tracked on the SAME
    /// per-graph durable incremental reasoning projection. Read-only — does not
    /// itself recompute anything. Returns a
    /// `MaterializationStatusResult` via `ResultPayload::raw`. Same build-tier
    /// fallback convention as `RecomputeMaterialization`.
    #[cfg(feature = "epistemic")]
    MaterializationStatus {
        id: String,
    },

    /// Seam 3 follow-up (SURPASS gap-closure: "give staleness a consumer") — the bulk
    /// counterpart of [`Method::MaterializationStatus`]: every opaque materialization
    /// reference CURRENTLY `Stale` in this graph's durable projection.
    /// Same build-tier fallback convention as `MaterializationStatus`.
    #[cfg(feature = "epistemic")]
    StaleMaterializations,

    /// EPI-P3-7 (gap-fill) — standalone paraconsistent conflict resolution: run Dung
    /// abstract-argumentation semantics (`medulla_epistemic::tms`, feature `epistemic-tms`)
    /// over a `BeliefGraph` built from the caller's `GraphView`, and report — for each
    /// of `node_ids` — whether it SURVIVES, is DEFEATED, or stays UNDECIDED under
    /// `semantics` (`"grounded"` (default) | `"preferred"` | `"stable"`). This is the
    /// SAME grounded/preferred/stable extension machinery `Method::EpistemicStatus`
    /// already composes internally (via `is_skeptically_accepted`) for a single claim's
    /// acceptance — reachable here as a standalone, multi-claim, semantics-selectable
    /// op instead of only inside that capstone. Returns a `ResolveConflictResult`
    /// (surviving/defeated/undecided id lists + the raw extension set(s) the verdict
    /// was computed from) via `ResultPayload::raw`. Gated `epistemic` at the wire
    /// level; the HANDLER additionally requires `epistemic-tms` — a build with
    /// `epistemic` but not `epistemic-tms` falls to the graph_ops "not available in
    /// this build" catch-all (same convention as `EpistemicStatus`/`WhatChanged`).
    #[cfg(feature = "epistemic")]
    ResolveConflict {
        node_ids: Vec<String>,
        #[serde(default = "default_argumentation_semantics")]
        semantics: String,
    },

    /// X-1 (CONCEPT:MEDULLA-X1) — resolve `node_id`'s cited multimodal evidence: build a
    /// `BeliefGraph` off the caller's `GraphView` and walk the SAME support/
    /// contradiction/attack topology `ExplainBelief` walks, returning every
    /// transitively-reachable node that carries one complete governed `EvidenceLocus`
    /// (page region, audio/video interval, row version, code range, trace span, …).
    /// The locus itself carries the opaque subject, policy, and derivation references
    /// (`medulla_epistemic::evidence_citations`, feature `evidence-graph`) — "here is
    /// exactly where in the source this claim's evidence came from." Returns an
    /// `ExplainEvidenceResult` via `ResultPayload::raw`. Gated `epistemic` at the wire
    /// level (implies `query`); the HANDLER additionally requires `evidence-graph` —
    /// a build with `epistemic` but not `evidence-graph` falls to the graph_ops "not
    /// available in this build" catch-all (same convention as `EpistemicStatus`/
    /// `epistemic-tms`).
    #[cfg(feature = "epistemic")]
    ExplainEvidence {
        node_id: String,
    },

    /// EPI-P3-3 — a request-carried linear-Gaussian structural causal model query:
    /// `variables` defines the DAG's `StructuralEquation`s in topological
    /// (parents-before-children) order — the SAME invariant
    /// `medulla_epistemic::CausalGraph::add_variable` enforces at construction. `mode`
    /// (EPI-P3-6) selects which of `medulla_epistemic::CausalGraph`'s two
    /// non-counterfactual queries `do_values` feeds:
    ///
    /// * `CausalQueryModeWire::Intervene` — a **do-calculus intervention**
    ///   `P(· | do(X₁=x₁, X₂=x₂, …))`:
    ///   `do_values` fixes the named variables via graph surgery
    ///   (`CausalGraph::intervene`) — incoming edges are CUT, not conditioned on.
    /// * `CausalQueryModeWire::Observe` — the **observational** query
    ///   `P(· | X₁=x₁, X₂=x₂, …)`: ordinary multivariate-Gaussian conditioning on
    ///   the UNMUTILATED joint (`CausalGraph::observe`). Unlike `Intervene`,
    ///   evidence propagates BACKWARD to ancestors too (e.g. a confounder) — the
    ///   mechanism a naive "condition on the evidence" read of a causal question
    ///   gets wrong, and exactly what distinguishes "seeing X=x" from "doing X=x".
    ///
    /// Either way, returns a calibrated `CausalEstimateResult` (mean/variance/
    /// credible-interval per variable, in `variables` order) via
    /// `ResultPayload::raw`. Each candidate's source reliability is resolved by the
    /// engine (graph prior, caller's visible decision log estimate); a caller scalar is refused. Gated `epistemic` at the wire level; the HANDLER
    /// additionally requires `epistemic-causal` — same build-tier fallback
    /// convention as `ExplainEvidence`.
    ///
    /// The crate's Pearl point-counterfactual (`CausalGraph::counterfactual`) is a
    /// distinct, DETERMINISTIC (not distributional) query with its own request
    /// shape — see `CausalCounterfactual` below, not this variant.
    #[cfg(feature = "epistemic")]
    CausalEstimate {
        variables: Vec<StructuralEquationWire>,
        do_values: std::collections::BTreeMap<String, f64>,
        mode: CausalQueryModeWire,
    },

    /// EPI-P3-6 — Pearl's point-**counterfactual** recipe
    /// (`medulla_epistemic::CausalGraph::counterfactual`, feature `epistemic-causal`):
    /// "given that unit `actual` (a FULLY-observed assignment of every variable in
    /// `variables`) really happened, what would its variables have been had
    /// `do_values` held instead?" — the three-step abduction/action/prediction
    /// recipe (Pearl, *Causality*, ch. 7), replaying the SAME inferred exogenous
    /// noise forward through the (surgered) structural equations.
    ///
    /// DETERMINISTIC given `actual` — not a calibrated distribution like
    /// `CausalEstimate` — so it returns a `CausalCounterfactualResult` (one POINT
    /// value per variable, in `variables` order) via `ResultPayload::raw` instead
    /// of a `CausalEstimateResult`. A pure function over request-carried inputs —
    /// no graph snapshot is read. Gated `epistemic` at the wire level; the HANDLER
    /// additionally requires `epistemic-causal` — same build-tier fallback
    /// convention as `CausalEstimate`.
    #[cfg(feature = "epistemic")]
    CausalCounterfactual {
        variables: Vec<StructuralEquationWire>,
        actual: std::collections::BTreeMap<String, f64>,
        do_values: std::collections::BTreeMap<String, f64>,
    },

    /// MEDULLA-FEDERATED-QUERY-R608.3 — verify a request-carried linear structural
    /// causal model against observed rows (`medulla_epistemic::verify_fit`, feature
    /// `epistemic-causal`): each variable is predicted from its parents in every
    /// row and its normalized RMSE is compared with the `reasoning.causal_nrmse_max`
    /// knob. Returns a `CausalVerdict` via `ResultPayload::raw`. At least 8
    /// observations are required (`CAUSAL_OBSERVATIONS_INSUFFICIENT`); a cyclic
    /// model, a missing parent or an observation row lacking a model variable is
    /// refused `CAUSAL_MODEL_INVALID`. A pure read over request-carried inputs: no
    /// graph snapshot is read and nothing is written. Same build-tier fallback
    /// convention as `CausalEstimate`.
    #[cfg(feature = "epistemic")]
    CausalVerify {
        variables: Vec<StructuralEquationWire>,
        observations: Vec<std::collections::BTreeMap<String, f64>>,
    },

    /// MEDULLA-LEAN-JUSTIFICATION-R002/R003 — machine-check one claim
    /// through the engine's ONE justification source (the prover-backend
    /// port, `medulla_prover`): `content` is the claim's formalized content
    /// as the epistemic layer holds it. A reviewed theorem is dispatched to
    /// the Lean 4 adapter, checked, and answered with the checked proof bound
    /// as the R006 proof contract (`{claim_id, proof}` via
    /// `ResultPayload::raw`); every other content shape (testimony, empirical
    /// measurement, unformalized natural language) refuses
    /// `CLAIM_NOT_DECIDABLE` WITHOUT a backend invocation, and the claim's
    /// evidence class is left unchanged. A refusal is the typed
    /// `Response::err` code (`CLAIM_NOT_DECIDABLE`, `PROVER_BUDGET_EXCEEDED`,
    /// `PROVER_UNAVAILABLE`, `PROOF_DIGEST_MISMATCH`, `PROOF_GENERATION_STALE`)
    /// — never a result and never a silent downgrade. `generation` is the
    /// caller's asserted serving generation: when it differs from the
    /// engine's current serving generation the request refuses
    /// `PROOF_GENERATION_STALE` (the R006 refusal) before any backend work.
    /// A pure read: nothing is written and no graph snapshot is read — the
    /// serving generation is the engine's OCC write-version scalar. Gated
    /// `epistemic` at the wire level; the HANDLER is gated behind the same
    /// feature — same build-tier fallback convention as `CausalVerify`.
    #[cfg(feature = "epistemic")]
    JustifyClaim {
        claim_id: String,
        content: medulla_query_types::justify_wire::JustifyClaimContent,
        /// The serving generation the caller asserts the claim was justified
        /// under; absent checks fresh and binds the proof under the current
        /// serving generation.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        generation: Option<String>,
    },

    /// EPI-P3-3 — provenance-aware retrieval ranking: order request-carried
    /// `candidates` by a weighted blend of similarity AND evidence quality/
    /// provenance (source reliability, corroboration, calibration precision,
    /// freshness) rather than similarity alone (`medulla_epistemic::rank`, feature
    /// `epistemic-causal`). Each candidate's source reliability is resolved by the
    /// engine (graph prior, caller's visible decision log estimate); a caller scalar is refused. Returns a `RankByProvenanceResult` via `ResultPayload::raw`.
    /// Same build-tier fallback convention as `ExplainEvidence`/`CausalEstimate`.
    #[cfg(feature = "epistemic")]
    RankByProvenance {
        candidates: Vec<RetrievalCandidateWire>,
        #[serde(default)]
        weights: RankWeightsWire,
    },


    // ── Natural-language query (CONCEPT:MEDULLA-KG.query.core-query-input/MEDULLA-080) ─────────────────────
    /// Natural-language → executable query → rows. `text` is the NL request, `graph`
    /// the target graph (the `/nl` HTTP facade path has no request envelope, so the
    /// graph rides the method; over the wire an empty `graph` falls back to the request
    /// envelope's graph). The handler resolves a configured/injected `NlPlanner`, turns
    /// the NL into a UQL query string, and runs it through the IDENTICAL deterministic
    /// UQL pipeline (`medulla_uql::parse` → the fused executor) — NO new
    /// execution path, and no LLM in the engine core. Result via `ResultPayload::raw` —
    /// the SAME `[id, score|nil]` rows as `UnifiedQuery`.
    ///
    /// UNCONDITIONAL in the enum (like `RbacAdmin`); the HANDLER is gated behind the
    /// facade `nl-query` feature. A build WITHOUT `nl-query` falls to the dispatch "not
    /// available in this build" catch-all — so the wire stays compatible while the NL
    /// surface is a build-tier choice.
    NlQuery {
        text: String,
        #[serde(default)]
        graph: String,
        /// Earlier turns, oldest first (MEDULLA-FEDERATED-QUERY-R058.8). A nonempty
        /// history rewrites a follow-up `text` to a standalone question before planning.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        history: Vec<medulla_query_types::nl_query::NlTurn>,
        /// The query language to plan (MEDULLA-FEDERATED-QUERY-R058.4.1); `auto` by default.
        #[serde(default, skip_serializing_if = "medulla_query_types::nl_query::NlDialect::is_auto")]
        dialect: medulla_query_types::nl_query::NlDialect,
        /// Planner steps, 1 to 4 (MEDULLA-FEDERATED-QUERY-R058.4.1); absent means 3.
        /// Out of range is refused `NL_STEPS_INVALID`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_steps: Option<u32>,
    },
    /// `NlQuery` that also discloses the generated query (MEDULLA-FEDERATED-QUERY-R058.2.2.1):
    /// the SAME request, planner, budget, parse, authority and rows as `NlQuery`, answered
    /// as `{uql, rows}` so a caller can show the exact UQL the engine executed. Like
    /// `NlQuery`, the handler is gated behind the facade `nl-query` feature.
    NlQueryExplain {
        text: String,
        #[serde(default)]
        graph: String,
        /// Earlier turns, oldest first (MEDULLA-FEDERATED-QUERY-R058.8). A nonempty
        /// history rewrites a follow-up `text` to a standalone question before planning.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        history: Vec<medulla_query_types::nl_query::NlTurn>,
    },
    /// Record a certified correction of a natural-language question
    /// (MEDULLA-FEDERATED-QUERY-R058.7): the question, the rejected UQL and the
    /// approved UQL, committed as one `NlCorrection` node under the caller's
    /// authority. The caller needs the `query:nl:certify` scope
    /// (`NL_CORRECTION_UNAUTHORIZED` without it). Later planning for the same
    /// question carries the approved pair.
    NlQueryCorrect {
        text: String,
        #[serde(default)]
        graph: String,
        rejected_uql: String,
        approved_uql: String,
    },
    /// Plan a natural-language request without executing it
    /// (MEDULLA-FEDERATED-QUERY-R058.2.2.2). The result contains the exact
    /// exact UQL and plan/query pins that a caller must carry into a later
    /// `Uql` request. Plan-only does not read graph data or establish source
    /// authority; those checks belong to the later exact-UQL admission path.
    NlQueryPlan {
        text: String,
        #[serde(default)]
        graph: String,
        /// Earlier turns, oldest first (MEDULLA-FEDERATED-QUERY-R058.8). A nonempty
        /// history rewrites a follow-up `text` to a standalone question before planning.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        history: Vec<medulla_query_types::nl_query::NlTurn>,
    },


    // ── Query federation / foreign sources (CONCEPT:MEDULLA-KG.query.query-federation, Lane P) ───────
    // Register a named EXTERNAL source so a UnifiedQuery `Op::ForeignScan` can read it
    // as a RowSet and compose it with the local graph/vector/SQL ops in ONE plan. The
    // actual cross-engine/HTTP transport lives in medulla-plan behind the `federation` gate;
    // this is the registration surface. Gated behind the facade `federation` feature;
    // in a slim/Pi build the variant falls to the not-built catch-all.
    /// Register (or replace) a foreign RowSet source under `name`. `source` is the
    /// [`crate::wire::ForeignSourceSpec`] (a remote engine or an HTTP/JSON API). A
    /// later `ForeignScan` can name this registered source by id (the registry-backed
    /// form) instead of inlining the whole spec. Returns the name on success.
    #[cfg(feature = "federation")]
    RegisterForeignSource {
        name: String,
        source: medulla_query_types::wire::ForeignSourceSpec,
        /// The per-query bounds the source may spend (MEDULLA-UNIFIED-DATA-PLANE-R031.2).
        /// Absent takes the `foreign.default_quota.*` knobs; a value outside the bounds
        /// refuses `SOURCE_QUOTA_INVALID`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quota: Option<medulla_catalog_source_types::consolidation_isolation::SourceQuota>,
        /// The acceleration policy of the source (MEDULLA-UNIFIED-DATA-PLANE-R038.2.2): the
        /// hot-subset predicate and freshness watermark that bound the copy route. A predicate
        /// on a source without copy refuses `COPY_CAPABILITY_MISSING`. Absent runs every
        /// fragment live.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        acceleration: Option<medulla_catalog_source_types::metadata_acceleration::AccelerationPolicy>,
    },

    /// Register (or replace) a named read-only graph view over approved R2RML
    /// mappings of live relational sources, owner-scoped like a foreign source. A
    /// `CypherQuery` carrying `view: name` reads through it
    /// (MEDULLA-UNIFIED-DATA-PLANE-R038.6.3). `mapping_digest` of the view is the
    /// SHA-256 of `mapping`, lowercase hex; a mismatch refuses
    /// `GRAPH_VIEW_DIGEST_MISMATCH`. Returns the name.
    #[cfg(feature = "federation")]
    RegisterGraphView {
        name: String,
        view: medulla_catalog_source_types::virtual_graph_view::GraphView,
        /// The R2RML Turtle document (or compact mapping) the view's labels map through.
        mapping: String,
        /// Engine user tables the mapping reads.
        #[serde(default)]
        tables: Vec<String>,
        /// Live relational sources the mapping reads.
        #[serde(default)]
        sources: Vec<medulla_catalog_source_types::virtual_graph_view::ViewSource>,
    },

    /// MEDULLA-UNIFIED-DATA-PLANE-R765: the foreign sources the caller may see, its own and
    /// those shared with it. A read; the views carry no credential value.
    #[cfg(feature = "federation")]
    ListForeignSources {},

    /// MEDULLA-UNIFIED-DATA-PLANE-R765: one visible foreign source. A source that is not
    /// registered and one that is not shared with the caller refuse `SOURCE_NOT_FOUND` alike.
    #[cfg(feature = "federation")]
    GetForeignSource { name: String },

    /// MEDULLA-UNIFIED-DATA-PLANE-R765: the catalog probe state of one visible source,
    /// re-checking visibility on each call. Refuses `SOURCE_NOT_FOUND`.
    #[cfg(feature = "federation")]
    ProbeForeignSource { name: String },

    /// MEDULLA-UNIFIED-DATA-PLANE-R765: share one owned source with the named principals.
    /// Only the owner may; a non-owner refuses `SOURCE_OWNER_REQUIRED`.
    #[cfg(feature = "federation")]
    ShareForeignSource {
        name: String,
        grantees: Vec<String>,
    },

    /// MEDULLA-UNIFIED-DATA-PLANE-R765: withdraw a share. Only the owner may; the next read
    /// by a withdrawn grantee refuses `SOURCE_NOT_FOUND`.
    #[cfg(feature = "federation")]
    UnshareForeignSource {
        name: String,
        grantees: Vec<String>,
    },

    /// MEDULLA-UNIFIED-DATA-PLANE-R769: remove the caller's own registration of `name` and leave
    /// every other source untouched. Idempotent: a source the caller does not own, one that is
    /// shared to it and one nobody registered all answer alike (the name), so the call tells
    /// nothing about another owner's catalog.
    #[cfg(feature = "federation")]
    ForeignSourceDetach { name: String },

    /// MEDULLA-UNIFIED-DATA-PLANE-R770: row counts per table and one digest of up to `sample`
    /// sampled keys, for a registered source. The keys are chosen by sorted `(table, key)`
    /// order, so a source and its prior connector are compared over the same keys. A source
    /// that is not visible refuses `SOURCE_NOT_FOUND`.
    #[cfg(feature = "federation")]
    ForeignSourceParity {
        name: String,
        tables: Vec<String>,
        sample: u32,
    },

    /// Read mapped columns from this caller's registered SQL or HTTP source. The source
    /// may push a safe subset of predicates; the engine evaluates every predicate
    /// locally before returning the requested projection.
    #[cfg(feature = "federation")]
    QueryForeignColumns {
        name: String,
        #[serde(default)]
        columns: Vec<String>,
        #[serde(default)]
        predicates: Vec<medulla_query_types::wire::ForeignColumnPredicate>,
    },

    /// Issue one immutable source-query approval through the dedicated native issuer
    /// (MEDULLA-FEDERATED-QUERY-R085.2). `source_approval` is the caller's connector-pack
    /// source-approval receipt, a candidate reference that admission re-verifies; apply
    /// ignores it. The lease grant holds digests only, never SQL text or parameters.
    ApproveSourceQuery {
        request: Box<medulla_work_types_orchestration::source_query_approval::ApproveSourceQueryRequest>,
        source_approval: Box<medulla_catalog_types::connector_pack::ConnectorPackSourceApprovalResult>,
    },

    /// Verify one source-query approval against the durable control lease, the caller
    /// authority and the observed source identities (MEDULLA-FEDERATED-QUERY-R085.3). The
    /// receipt is a candidate reference; the durable Agent Library record is the authority.
    /// A read: it writes nothing and mints no credential.
    VerifySourceQueryApproval {
        request: Box<medulla_result_types::source_query::SourceQueryApprovalCheck>,
        source_approval: Box<medulla_catalog_types::connector_pack::ConnectorPackSourceApprovalResult>,
    },

    /// Open one approved, host-driven bounded foreign read. The source driver
    /// stays in the authenticated host; the server rechecks this receipt.
    #[cfg(feature = "federation")]
    ForeignReadOpen {
        request: Box<medulla_catalog_types::foreign_read::ForeignReadOpenRequest>,
    },

    /// Append one bounded page to a previously opened foreign read.
    #[cfg(feature = "federation")]
    ForeignReadChunk {
        request: medulla_catalog_types::foreign_read::ForeignReadChunkRequest,
    },

    /// Close a foreign read successfully before its correlated query runs.
    #[cfg(feature = "federation")]
    ForeignReadComplete {
        request: medulla_catalog_types::foreign_read::ForeignReadCompleteRequest,
    },

    /// Close a foreign read without making its rows queryable.
    #[cfg(feature = "federation")]
    ForeignReadAbort {
        request: medulla_catalog_types::foreign_read::ForeignReadAbortRequest,
    },


    // ── WASM-sandboxed UDF / extension model (CONCEPT:MEDULLA-KG.query.rowset-execution) ─────────────
    // An agent pushes a custom compute function as a WebAssembly module the engine
    // runs SANDBOXED (wasmtime, fuel + memory limits, NO host capabilities). Gated
    // behind the facade `wasm-udf` feature (wasmtime is heavy); in a slim/Pi build the
    // variants fall to the not-built catch-all.
    /// Register (compile + cache) a WASM UDF under `id`. `wasm` is the module bytes
    /// (the `.wasm` binary). The module must export `memory`/`alloc`/`udf` and import
    /// NOTHING (the empty linker rejects any host import). Replaces a prior UDF of the
    /// same id. Returns the id on success.
    #[cfg(feature = "wasm-udf")]
    RegisterUdf {
        id: String,
        #[cfg_attr(feature = "contract-schema", schemars(with = "Vec<u8>"))]
        #[serde(with = "serde_bytes")]
        wasm: Vec<u8>,
    },

    /// Run a registered WASM UDF `id` over an opaque `input` payload, returning the
    /// UDF's output bytes (`ResultPayload::Raw`). Sandboxed + fuel-limited: an
    /// infinite-loop UDF is KILLED (a trap error), never a hang. The bytes are opaque
    /// to the engine — the caller serializes/deserializes its own row payload.
    #[cfg(feature = "wasm-udf")]
    RunUdf {
        id: String,
        #[cfg_attr(feature = "contract-schema", schemars(with = "Vec<u8>"))]
        #[serde(with = "serde_bytes")]
        input: Vec<u8>,
    },


    // ── Distributed graph compute (CONCEPT:MEDULLA-KG.storage.feature) ───────────────────────
    // A Pregel/GAS vertex-centric superstep engine that runs an algorithm ACROSS a
    // SET of graphs spanning multiple Raft groups/shards. Gated behind `compute-dist`
    // (which needs `raft`); in a non-cluster build the variants fall to the not-built
    // catch-all. The single-shard fast path stays the always-on `PageRank` etc.
    /// Run a distributed graph algorithm across `graphs` (each a shard/partition),
    /// with `algo` selecting PageRank / ConnectedComponents / Bfs. Result is
    /// `ResultPayload::Raw` — `[id, score]` rows for PageRank, `[id, label]` for CC/BFS.
    #[cfg(feature = "compute-dist")]
    DistributedCompute {
        graphs: Vec<String>,
        algo: DistAlgo,
    },

    /// Create (or replace) a named, incrementally-maintained MATERIALIZED VIEW of a
    /// distributed-compute result over `graphs`. The view is computed once, persisted,
    /// and refreshed incrementally on a delta (CONCEPT:MEDULLA-KG.storage.feature). Returns the row count.
    #[cfg(feature = "compute-dist")]
    CreateMatView {
        name: String,
        graphs: Vec<String>,
        algo: DistAlgo,
    },

    /// Read a materialized view's current rows by name (`ResultPayload::Raw`).
    #[cfg(feature = "compute-dist")]
    GetMatView {
        name: String,
    },

    /// Incrementally refresh a materialized view after the underlying graphs changed —
    /// recomputes only the affected vertices on the delta. Returns the row count.
    #[cfg(feature = "compute-dist")]
    RefreshMatView {
        name: String,
    },


    // ── Stored, versioned queries (MEDULLA-FEDERATED-QUERY-R708.3) ────────────────────────────
    /// Publish one immutable version of a stored query. Durable write; the record is a node of
    /// label `StoredQuery`. The author is the verified principal, never a request field.
    StoredQueryPut {
        query: medulla_source_types::stored_query::StoredQuery,
    },
    /// Call a stored query: bind `args` as typed values, run the given version (the highest
    /// published one when `version` is absent) and return the rows with their freshness.
    StoredQueryCall {
        name: String,
        version: Option<u32>,
        args: std::collections::BTreeMap<String, serde_json::Value>,
    },
    /// Read one published version of a stored query as written (the highest published one when
    /// `version` is absent), under the verified caller's share scope. A name that is missing,
    /// retired or outside the caller's share scope refuses the same `STORED_QUERY_NOT_FOUND`
    /// (MEDULLA-FEDERATED-QUERY-R708.12).
    StoredQueryGet {
        name: String,
        #[serde(default)]
        version: Option<u32>,
    },
    /// One cursor-paged, name-ordered page of the stored queries the verified caller may call,
    /// optionally of one `author`. `limit` is 1..=256 (the maximum when absent). The cursor is
    /// opaque and bound to the tenant it was minted for. Retired names are left out unless
    /// `include_retired` (MEDULLA-FEDERATED-QUERY-R708.12).
    StoredQueryList {
        #[serde(default)]
        limit: Option<u32>,
        #[serde(default)]
        cursor: Option<String>,
        #[serde(default)]
        author: Option<String>,
        #[serde(default)]
        include_retired: bool,
    },
    /// Retire a stored query name with a typed reason: a durable tombstone, never a delete.
    /// Only the author may retire; a missing name and another principal's name refuse the same
    /// `STORED_QUERY_NOT_FOUND`. Retiring an already retired name returns its existing
    /// tombstone (MEDULLA-FEDERATED-QUERY-R708.12).
    StoredQueryRetire {
        name: String,
        reason: medulla_source_types::stored_query::StoredQueryRetireReason,
    },

    // ── Entity-link approval (MEDULLA-UNIFIED-DATA-PLANE-R030.3) ──────────────────────────────
    /// Approve the proposed link between two attached records. The server rebuilds the
    /// proposal from the two nodes (never from the caller), refuses a pair that is not a
    /// `Match`, records the verified caller as approver and writes one `owl:sameAs` edge.
    ApproveEntityLink {
        left: medulla_catalog_source_types::entity_link_proposal::EntityRef,
        right: medulla_catalog_source_types::entity_link_proposal::EntityRef,
    },

    // ── Plan-backed materialized views (CONCEPT:MEDULLA-KG.storage.plan-backed-matview) ───────
    // GENERALIZES the algo-only matview above: a matview is a NAMED, DURABLE `wire::Plan`
    // (the same cross-modal AST `UnifiedQuery` carries) over ONE `graph`. Defining it
    // executes the plan once via the runtime and caches the RESULT in the version-keyed,
    // RLS-aware result cache; a committed write bumps the graph version (and the CDC hub
    // marks the view stale), so the next `Get` recomputes — never serves a stale result.
    // Gated behind the facade `matview` feature (which needs `query` for the `Plan` AST
    // and routes through the `compute-dist` dispatch line); in a build without it these
    // variants fall to the dispatch "not available in this build" catch-all.
    /// Define (or replace) a plan-backed materialized view `name` over `graph`, whose
    /// definition is the cross-modal `plan`. Executes the plan once, caches the result,
    /// and persists the definition durably. Returns the row count of the first
    /// materialization.
    #[cfg(feature = "matview")]
    PlanMatViewDefine {
        name: String,
        graph: String,
        plan: medulla_query_types::wire::Plan,
    },

    /// MEDULLA-FEDERATED-QUERY-R650.3: compile one context bundle for a query
    /// under a token budget, with a certified resolution choice per item. A
    /// read; nothing is committed.
    ContextCompile {
        request: Box<medulla_decision_run_types::decision::context_bundle::ContextBundleRequest>,
    },

    /// MEDULLA-FEDERATED-QUERY-R081.11: run one retrieval round. Executes the
    /// request's plan over the caller's row-projected snapshot, then the decision
    /// parts the request carries; a read, nothing is committed.
    #[cfg(feature = "query")]
    RetrievalRound {
        request: Box<medulla_result_types::retrieval_round::RoundRequest>,
    },

    /// MEDULLA-FEDERATED-QUERY-R081.103.1: bin one indexed source for a viewport. The
    /// answer is a bounded bin set whatever the source size. A read; nothing is committed.
    ViewportQuery {
        request: Box<medulla_types::viewport::ViewportRequest>,
    },

    /// MEDULLA-FEDERATED-QUERY-R081.103.3: resolve one selection token of a viewport result
    /// to raw points, inside the revisions it pins. A read; nothing is committed.
    ResolveViewportSelection {
        request: Box<medulla_types::viewport::ViewportRequest>,
        token: medulla_types::viewport::SelectionToken,
    },

    /// MEDULLA-FEDERATED-QUERY-R653.3: grep, entity, session or lineage rows over
    /// the caller's projected core. A read; nothing is committed.
    CorpusRetrieve {
        request: Box<medulla_method_contract::corpus_retrieval::CorpusRequest>,
    },

    /// MEDULLA-FEDERATED-QUERY-R654.3: how, usage or impact context of one code
    /// symbol over the caller's projected core. A read; nothing is committed.
    CodeContext {
        request: Box<medulla_method_contract::code_context::CodeContextRequest>,
    },

    /// MEDULLA-FEDERATED-QUERY-R654.8: where a code symbol is defined, or the symbols that
    /// call it, each with its path, line and kind, over the same code index `CodeContext`
    /// reads. A read; nothing is committed.
    CodeNavigation {
        request: Box<medulla_method_contract::code_context::CodeNavigationRequest>,
    },

    /// MEDULLA-REPO-INGEST-R700.3: the symbols the caller's declared entry points do
    /// not reach, over the same code index `CodeContext` reads. A read; nothing is
    /// committed.
    CodeHealthSweep {
        request: Box<medulla_ingestion_types::code_health::CodeHealthSweepRequest>,
    },

    /// MEDULLA-FEDERATED-QUERY-R654.3: the ordered causal chain behind one
    /// operations symptom. A read; nothing is committed.
    Diagnose {
        request: Box<medulla_method_contract::code_context::DiagnoseRequest>,
    },

    /// MEDULLA-FEDERATED-QUERY-R039.2.5: encode one document through the pinned chunk
    /// recipe and publish its single vector, with the encoding receipt, as the next
    /// vector generation. Durable write; a refused encoding writes nothing and the
    /// prior generation keeps answering. The policy is optional: absent, the server
    /// builds it from the registered window knobs and the default registered encoder.
    /// The policy's `model_revision` names the registry encoder that embeds each chunk.
    /// The document is either `token_ids` or `text` (space-separated tokens), never both
    /// and never neither.
    EncodeDocument {
        document_id: String,
        #[serde(default)]
        token_ids: Vec<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        policy: Option<medulla_index_types::embedding::DocumentEncodingPolicy>,
    },

    /// MEDULLA-FEDERATED-QUERY-R039.2.5: rank the caller's encoded documents against
    /// one query vector under one policy digest. A read; refuses `ENCODE_POLICY_STALE`
    /// before ranking when no vector generation exists under that digest.
    EncodedDocumentSearch {
        request: Box<medulla_types::retrieval::EncodedSearchRequest>,
    },

    /// MEDULLA-UNIFIED-DATA-PLANE-R026.4.1: read one table of a graph-backed relational
    /// projection through an approved, versioned mapping. The answer binds the mapping
    /// revision, the graph revision, the column types and a result digest. A read; writes
    /// nothing. Refusals `PROJECTION_MAPPING_UNAPPROVED`, `PROJECTION_MAPPING_STALE`,
    /// `PROJECTION_ACCESS_DENIED`.
    ProjectionRead {
        request: Box<medulla_types::projection_read::ProjectionReadRequest>,
    },
        ] }
    };
}

pub(crate) use __eg_method_chunk_5;
