use super::*;

/// Compute a SOUND dependency set for a UQL/`UnifiedQuery` plan
/// (CONCEPT:MEDULLA-KG.coordination.dependency-scoped-cache-invalidation, W1.6/P7 + EH-393), or `None`
/// when the plan's shape cannot be reduced to one — the caller then uses the coarse
/// version-keyed result-cache path (unchanged). What each supported op reads:
///   * `Scan { label }` — a SOURCE: that label (or, unlabeled, the whole node set). Its rows are
///     label-scoped, so a following `Filter` reads only properties the label dimension covers.
///   * `ScanAll` (UQL `MATCH ()`) — a SOURCE over every node: `AllNodes`.
///   * `Project` (UQL `RETURN`) — names score channels; rows pass through unchanged.
///   * `Filter` / `Limit` — narrow the current rows. A `Filter` over rows that are NOT
///     label-scoped (reached by a traversal) reads arbitrary nodes' properties: `AllNodes`.
///   * `Traverse { rel }` — edges of type `rel` ([`Dim::EdgeType`]) through nodes of any label,
///     which the reader's row-security view may hide ([`Dim::RowVisibility`]); a reached node
///     cannot appear or vanish without a `rel` edge being written or cascaded.
///   * `RankNodeDistance` / `RankMentions` — the untyped topology (`AllEdges`) plus visibility.
///   * `Rank` / `RankEmbed` / `RankMmr` — the embedding store: [`Dim::EmbeddingGeneration`] at
///     the live stamp `embedding_generation` (no stamp known ⇒ no dependency set).
///   * `FuseRrf` — every branch's reads, each branch starting from the fused input.
///
/// ANY other op — lexical `RankText` (BM25 over the whole corpus), a temporal `AsOf`, a
/// reasoner/SPARQL/federation/tensor/spatial/tsdb/epistemic leg — reads state the clock does not
/// model, so the WHOLE plan falls back. A dependency set is only ever returned when it PROVABLY
/// captures everything the query reads: a stale hit is a correctness bug.
#[cfg(feature = "result-cache")]
pub fn plan_dependency_set(
    plan: &medulla_query_types::wire::Plan,
    embedding_generation: Option<u64>,
) -> Option<medulla_query_cache::dep_scope::DepSet> {
    let mut walk = DepWalk {
        dims: Vec::new(),
        has_source: false,
        rows_unscoped: false,
        embedding_generation,
    };
    walk.ops(&plan.ops)?;
    // A plan with no graph SOURCE op (e.g. a pure federation/tsdb seed) is not a bounded graph
    // read — fall back rather than claim a dependency set.
    walk.has_source
        .then(|| medulla_query_cache::dep_scope::DepSet::new(walk.dims))
}

/// What a served answer depends on: [`plan_dependency_set`] plus the graph rows that carry
/// rights. The tenant tree, the stewardship assignments and the members of a source group decide
/// which rows a caller reads, so a write to one of them retires every kept answer
/// (MEDULLA-IDENTITY-R943). A label is answered with the nodes of every class below it, and a
/// write names the class a node carries, so the answer depends on those classes too.
#[cfg(feature = "result-cache")]
pub fn served_dependency_set(
    plan: &medulla_query_types::wire::Plan,
    embedding_generation: Option<u64>,
    view: &medulla_graph_core::graph::GraphView,
) -> Option<medulla_query_cache::dep_scope::DepSet> {
    use medulla_query_cache::dep_scope::{DepSet, Dim};
    let reads = plan_dependency_set(plan, embedding_generation)?;
    let rights = [
        Dim::Label(medulla_row_guards::authority_guard::TENANT_PARENT_LABEL.into()),
        Dim::Label(medulla_catalog_source_types::stewardship::ASSIGNMENT_LABEL.into()),
        Dim::Key("members".into()),
    ];
    let mut dims = reads.dims().to_vec();
    for read in reads.dims() {
        if let Dim::Label(label) = read {
            let below = medulla_exec::exec::classes_below(view, label);
            dims.extend(below.into_iter().map(Dim::Label));
        }
    }
    dims.extend(rights);
    Some(DepSet::new(dims))
}

#[cfg(all(test, feature = "result-cache", feature = "query"))]
mod plan_deps_tests;

/// The accumulator [`plan_dependency_set`] threads through a plan (and each `FuseRrf` branch).
#[cfg(feature = "result-cache")]
struct DepWalk {
    dims: Vec<medulla_query_cache::dep_scope::Dim>,
    has_source: bool,
    /// The current rows may be nodes of ANY label (a traversal reached them).
    rows_unscoped: bool,
    embedding_generation: Option<u64>,
}

#[cfg(feature = "result-cache")]
impl DepWalk {
    fn ops(&mut self, ops: &[medulla_query_types::wire::Op]) -> Option<()> {
        ops.iter().try_for_each(|op| self.op(op))
    }

    fn op(&mut self, op: &medulla_query_types::wire::Op) -> Option<()> {
        use medulla_query_cache::dep_scope::Dim;
        match op {
            medulla_query_types::wire::Op::Scan { label } => self.source(label),
            medulla_query_types::wire::Op::ScanAll {} => self.source(""),
            medulla_query_types::wire::Op::Filter { .. } if self.rows_unscoped => {
                self.dims.push(Dim::AllNodes)
            }
            medulla_query_types::wire::Op::Filter { .. }
            | medulla_query_types::wire::Op::Limit { .. }
            | medulla_query_types::wire::Op::Project { .. } => {}
            medulla_query_types::wire::Op::Traverse { rel, .. } => {
                self.dims.push(Dim::EdgeType(rel.clone()));
                self.dims.push(Dim::RowVisibility);
                self.rows_unscoped = true;
            }
            medulla_query_types::wire::Op::RankNodeDistance { .. }
            | medulla_query_types::wire::Op::RankMentions {} => {
                self.dims.push(Dim::AllEdges);
                self.dims.push(Dim::RowVisibility);
            }
            medulla_query_types::wire::Op::Rank { .. }
            | medulla_query_types::wire::Op::RankEmbed { .. }
            | medulla_query_types::wire::Op::RankMmr { .. } => {
                self.dims
                    .push(Dim::EmbeddingGeneration(self.embedding_generation?));
            }
            #[cfg(feature = "text")]
            medulla_query_types::wire::Op::FuseRrf { branches, .. } => self.fuse(branches)?,
            // Any op reading state outside the dependency clock's model ⇒ coarse fallback.
            _ => return None,
        }
        Some(())
    }

    fn source(&mut self, label: &str) {
        use medulla_query_cache::dep_scope::Dim;
        self.has_source = true;
        self.rows_unscoped = false;
        self.dims.push(if label.is_empty() {
            Dim::AllNodes
        } else {
            Dim::Label(label.to_string())
        });
    }

    /// Each branch runs over the SAME input rows; the fused rows are unscoped when any branch's
    /// are. A branch's own `Scan` does not make the plan sourced (the fused input is).
    #[cfg(feature = "text")]
    fn fuse(&mut self, branches: &[Vec<medulla_query_types::wire::Op>]) -> Option<()> {
        let input_unscoped = self.rows_unscoped;
        let has_source = self.has_source;
        let mut fused_unscoped = input_unscoped;
        for branch in branches {
            self.rows_unscoped = input_unscoped;
            self.ops(branch)?;
            fused_unscoped |= self.rows_unscoped;
        }
        self.rows_unscoped = fused_unscoped;
        self.has_source = has_source;
        Some(())
    }
}

/// Does `ops` reference a lexical text op — an `Op::RankText` at the top level or nested
/// inside an `Op::FuseRrf` branch (CONCEPT:MEDULLA-KG.query.served-text-index-binding)? Drives whether
/// `run_unified` builds+binds a served text index at all, so a non-text plan pays nothing.
#[cfg(all(feature = "query", feature = "text"))]
pub fn plan_needs_text(ops: &[medulla_query_types::wire::Op]) -> bool {
    ops.iter().any(|op| match op {
        medulla_query_types::wire::Op::RankText { .. } => true,
        medulla_query_types::wire::Op::FuseRrf { branches, .. } => {
            branches.iter().any(|b| plan_needs_text(b))
        }
        _ => false,
    })
}

/// Does `ops` reference `Op::SpatialScan` — at the top level or nested inside an
/// `Op::FuseRrf` branch (CONCEPT:MEDULLA-KG.storage.incremental-spatial, L37, mirroring `plan_needs_text`)?
/// Drives whether `run_unified` binds the served spatial index at all, so a non-spatial
/// plan pays nothing.
#[cfg(all(feature = "query", feature = "geo"))]
pub fn plan_needs_spatial(ops: &[medulla_query_types::wire::Op]) -> bool {
    ops.iter().any(|op| match op {
        medulla_query_types::wire::Op::SpatialScan { .. } => true,
        medulla_query_types::wire::Op::FuseRrf { branches, .. } => {
            branches.iter().any(|b| plan_needs_spatial(b))
        }
        _ => false,
    })
}

/// Does `ops` read the decision log — a `DECISIONS` source (EH-066), at the top level
/// or inside an `Op::FuseRrf` branch? Only then is the caller's log bound to the plan.
#[cfg(all(feature = "query", feature = "decide"))]
pub fn plan_needs_decisions(ops: &[medulla_query_types::wire::Op]) -> bool {
    ops.iter().any(|op| match op {
        medulla_query_types::wire::Op::DecisionScan { .. } => true,
        #[cfg(feature = "text")]
        medulla_query_types::wire::Op::FuseRrf { branches, .. } => {
            branches.iter().any(|b| plan_needs_decisions(b))
        }
        _ => false,
    })
}

/// Does `ops` read the caller's usage log — a `USAGE` source (MEDULLA-TYPED-PACKS-R108.8), at
/// the top level or inside an `Op::FuseRrf` branch? Only then is the usage log bound to the plan.
#[cfg(feature = "query")]
pub fn plan_needs_usage(ops: &[medulla_query_types::wire::Op]) -> bool {
    ops.iter().any(|op| match op {
        medulla_query_types::wire::Op::UsageScan { .. } => true,
        #[cfg(feature = "text")]
        medulla_query_types::wire::Op::FuseRrf { branches, .. } => {
            branches.iter().any(|b| plan_needs_usage(b))
        }
        _ => false,
    })
}

/// Does `ops` hold a `SOURCE RELIABILITY` stage (EH-525), which learns from the caller's
/// decision log when one can be bound — and keeps its belief-graph prior when not?
#[cfg(all(feature = "query", feature = "decide"))]
pub fn plan_reads_reputation(ops: &[medulla_query_types::wire::Op]) -> bool {
    ops.iter().any(is_reliability_stage)
}

#[cfg(all(feature = "query", feature = "decide", feature = "epistemic"))]
fn is_reliability_stage(op: &medulla_query_types::wire::Op) -> bool {
    matches!(op, medulla_query_types::wire::Op::SourceReliability { .. })
}

#[cfg(all(feature = "query", feature = "decide", not(feature = "epistemic")))]
fn is_reliability_stage(_op: &medulla_query_types::wire::Op) -> bool {
    false
}

/// Build a BM25 [`medulla_text::TextIndex`] from a graph snapshot's node blobs
/// (CONCEPT:MEDULLA-KG.query.served-text-index-binding) — the served lexical index for `Op::RankText` /
/// `Op::FuseRrf`. Each node's indexable text is the concatenation of every STRING leaf in its
/// JSON property blob (so `name` / `description` / `text` / `content` / `title` / … are all
/// searchable, matching the human-readable fields `Discover` hydrates), keyed by node id. An
/// in-memory index (no persist dir needed — it is rebuilt per served text query off the exact
/// queried snapshot, so it is always current with the read). Returns `None` on a build/commit
/// error (the plan then degrades to no lexical hits — never errs), mirroring an absent index.
#[cfg(all(feature = "query", feature = "text"))]
pub fn build_text_index_from_view(
    view: &medulla_graph_core::graph::GraphView,
) -> Option<medulla_text::TextIndex> {
    /// Append every string leaf in `v` (recursing objects/arrays) to `out`, space-separated.
    fn collect_strings(v: &serde_json::Value, out: &mut String) {
        match v {
            serde_json::Value::String(s) => {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(s);
            }
            serde_json::Value::Array(a) => a.iter().for_each(|e| collect_strings(e, out)),
            serde_json::Value::Object(o) => o.values().for_each(|e| collect_strings(e, out)),
            _ => {}
        }
    }
    let mut index = medulla_text::TextIndex::in_memory().ok()?;
    for (id, blob) in &view.node_properties {
        let Ok(v) = medulla_types::msgpack::decode_property_value(blob.as_slice()) else {
            continue;
        };
        let mut text = String::new();
        collect_strings(&v, &mut text);
        if !text.is_empty() {
            index.upsert(id, &text);
        }
    }
    index.commit().ok()?;
    Some(index)
}

/// Bundles the served-adapter modality indexes `run_unified` pushes a plan's legs down
/// into (CONCEPT:MEDULLA-KG.query.served-text-index-binding / CONCEPT:MEDULLA-KG.storage.incremental-spatial) — ONE parameter
/// rather than one per modality, so `run_unified`'s argument count stays sane as more
/// served-index modalities are added over time (L37 added spatial beside text; a future
/// modality adds a field here, not a new top-level parameter). Each field is `Some` and
/// `.available()` ⇒ the matching op searches the MAINTAINED persistent index directly, NO
/// per-query rebuild; otherwise `run_unified` falls back to the prior behavior (a
/// snapshot-derived index for text, an unbound `PlanCtx::spatial` — ephemeral R-tree — for
/// spatial), exactly as if this bundle were never passed.
#[cfg(feature = "query")]
#[derive(Default)]
pub struct ServedIndexes<'a> {
    /// MEDULLA-FEDERATED-QUERY-R040.1.4 — the graph revision the query reads, bound when
    /// the served indexes are opened. `None` (a plan run outside a served read) leaves
    /// a constraint pin with nothing to compare against: `CONSTRAINT_UNEVALUABLE`.
    pub graph_revision: Option<u64>,
    #[cfg(feature = "text")]
    pub text: Option<&'a medulla_h_retrieve::secondary_indexes::ServedTextIndex>,
    #[cfg(feature = "geo")]
    pub spatial: Option<&'a medulla_h_retrieve::secondary_indexes::ServedSpatialIndex>,
    /// CONCEPT:MEDULLA-KG.query.closure-backed-source — the CALLER'S owner-scoped foreign
    /// registry (EH-373), built by
    /// [`medulla_server_api::api::query_txn::foreign_catalog::ForeignSourceCatalog::registry_for`] from only the
    /// caller's own (tenant+principal) `RegisterForeignSource` entries. An `Op::Foreign`
    /// (the UQL `FOREIGN "<name>"` marker) / a `Named` `Op::ForeignScan` resolves through
    /// it, so another principal's source name resolves as not-registered. `None` ⇒ no registry is
    /// bound and a name-resolving op stays a clean typed error — never a silent empty
    /// set, never silently-local rows.
    #[cfg(feature = "federation")]
    pub foreign: Option<&'a medulla_federation_engine::federation::ForeignSourceRegistry>,
    /// EH-196 — the graph's composed GraphSchema SHACL shapes
    /// (`handlers::rdf::ServedShapes`), which a `VALIDATE SHAPE` stage without its own
    /// `USING` document validates against. `None` ⇒ such a stage is a typed error.
    #[cfg(all(feature = "shacl", feature = "owl-plan"))]
    pub shapes: Option<&'a dyn medulla_exec_incremental::exec::ShapeSource>,
    // Keeps `'a` used even when neither `text` nor `geo` is built, so `ServedIndexes<'_>`
    // stays a valid (zero-field-active) type in every feature combination.
    #[cfg(not(any(feature = "text", feature = "geo")))]
    pub _marker: std::marker::PhantomData<&'a ()>,
}

/// A graph's maintained secondary indexes, opened where a plan runs (inside
/// the off-lock closure) and lent to `run_unified` as [`ServedIndexes`]: the
/// one construction every served plan path shares (UnifiedQuery, NL, in-txn
/// overlay, wire UQL, mining-sourced plans).
pub struct CoreIndexes<'c> {
    #[cfg(feature = "text")]
    text: medulla_h_retrieve::secondary_indexes::ServedTextIndex,
    #[cfg(feature = "geo")]
    spatial: medulla_h_retrieve::secondary_indexes::ServedSpatialIndex,
    #[cfg(all(feature = "shacl", feature = "owl-plan"))]
    shapes: medulla_h_sparql::rdf::ServedShapes<'c>,
    core: std::marker::PhantomData<&'c ()>,
}

impl<'c> CoreIndexes<'c> {
    pub fn open(core: &'c std::sync::Arc<medulla_graph_core::graph::GraphCore>) -> Self {
        #[cfg(not(any(
            feature = "text",
            feature = "geo",
            all(feature = "shacl", feature = "owl-plan")
        )))]
        let _ = core;
        Self {
            #[cfg(feature = "text")]
            text: medulla_h_retrieve::secondary_indexes::ServedTextIndex::new(core.clone()),
            #[cfg(feature = "geo")]
            spatial: medulla_h_retrieve::secondary_indexes::ServedSpatialIndex::new(core.clone()),
            #[cfg(all(feature = "shacl", feature = "owl-plan"))]
            shapes: medulla_h_sparql::rdf::ServedShapes::new(core),
            core: std::marker::PhantomData,
        }
    }

    /// These indexes as `run_unified` takes them, with the caller's owner-scoped
    /// foreign registry (EH-373) when the plan names a foreign source.
    pub fn served<'a>(
        &'a self,
        #[cfg(feature = "federation")] foreign: Option<
            &'a medulla_federation_engine::federation::ForeignSourceRegistry,
        >,
    ) -> ServedIndexes<'a> {
        ServedIndexes {
            graph_revision: None,
            #[cfg(feature = "text")]
            text: Some(&self.text),
            #[cfg(feature = "geo")]
            spatial: Some(&self.spatial),
            #[cfg(feature = "federation")]
            foreign,
            #[cfg(all(feature = "shacl", feature = "owl-plan"))]
            shapes: Some(&self.shapes),
            #[cfg(not(any(feature = "text", feature = "geo")))]
            _marker: std::marker::PhantomData,
        }
    }
}

/// Leg binding with a caller-chosen `finish` over the fully bound
/// `PlanCtx` — `UnifiedQuery` executes and projects rows; `Method::Uql` runs a whole
/// statement (EXPLAIN/PROFILE/channels/DAG) over the SAME bindings (UQL-07/08/09).
/// `plan` decides which legs are bound (every op of the statement).
#[cfg(feature = "query")]
pub fn run_unified_with<T>(
    plan: medulla_query_types::wire::Plan,
    view: &medulla_graph_core::graph::GraphView,
    semantic: &medulla_semantic_index::semantic::SemanticStore,
    served: ServedIndexes<'_>,
    #[cfg(feature = "tsdb")] tsdb_ctx: TsdbLegBind<'_>,
    retrieval: Option<&medulla_index_types::retrieval_request::RetrievalRequest>,
    finish: impl FnOnce(
        &medulla_query_types::wire::Plan,
        &medulla_exec_incremental::exec::PlanCtx,
    ) -> Result<T, String>,
) -> Result<T, String> {
    #[cfg(feature = "tsdb")]
    let TsdbLegBind {
        tsdb,
        tsdb_tenant,
        tsdb_graph,
        staged_series,
    } = tsdb_ctx;
    // MEDULLA-FEDERATED-QUERY-R040.1.4 — the revision a constraint pin is checked against.
    let graph_revision = served.graph_revision;
    #[cfg(feature = "text")]
    let served_text = served.text;
    #[cfg(feature = "geo")]
    let served_spatial = served.spatial;
    #[cfg(all(feature = "shacl", feature = "owl-plan"))]
    let served_shapes = served.shapes;
    #[cfg(not(any(feature = "text", feature = "geo", feature = "federation")))]
    let ServedIndexes { .. } = served;
    use medulla_exec_incremental::exec::PlanCtx;

    // CONCEPT:MEDULLA-KG.query.served-plan-optimize-routing — the served path hands the plan
    // directly to `medulla_plan::execute`, which applies the complete cost optimizer using
    // snapshot-derived cardinality and cost statistics. Optimizer rules are
    // answer-preserving within the MEDULLA-405 non-empty guard.
    let ops = plan.ops;
    // EH-563 — one federation-optimizer session per served query that touches a foreign
    // source: the server budget, the plan's LIMIT hints and the per-fragment trace.
    #[cfg(feature = "federation")]
    let federation = plan_touches_foreign(&ops).then(|| {
        let session = medulla_federation_engine::federation_opt::FederationSession::from_env();
        let knobs = medulla_server_api_knob_config::knob_config::knobs();
        session.set_snapshot_bound(medulla_federation_engine::federation_opt::SnapshotBound {
            replica_lag_bound_ms: knobs.federation_replica_lag_bound_ms,
            statement_timeout_ms: knobs.federation_statement_timeout_ms,
        });
        // MEDULLA-UNIFIED-DATA-PLANE-R031.2: a source without its own quota runs under the
        // resolved `foreign.default_quota.*` knobs.
        session.set_default_quota(
            medulla_catalog_source_types::consolidation_isolation::SourceQuota {
                max_concurrent: u32::try_from(knobs.foreign_default_quota_max_concurrent)
                    .unwrap_or(u32::MAX),
                max_rows: knobs.foreign_default_quota_max_rows,
                max_wall_ms: knobs.foreign_default_quota_max_wall_ms,
            },
        );
        // MEDULLA-FEDERATED-QUERY-R729: the price of a KiB a raw-access source scans.
        session.set_raw_scan_cost_per_kib(knobs.federated_raw_scan_cost_per_kib);
        // MEDULLA-UNIFIED-DATA-PLANE-R038.2.2: the copy route's row bound and watermark ttl.
        session.set_copy_knobs(medulla_federation_engine::federation_opt::CopyKnobs {
            max_copy_rows: knobs.acceleration_max_copy_rows,
            watermark_ttl_ms: knobs.acceleration_watermark_ttl_ms,
        });
        session
    });

    // CONCEPT:MEDULLA-KG.query.served-text-index-binding — bind a live BM25 lexical search surface into the
    // served `PlanCtx` so a served `UnifiedQuery`/`Uql` whose plan carries
    // `Op::RankText` or an `Op::FuseRrf` text branch gets REAL lexical scores (it
    // previously always rebuilt a throwaway index from the queried snapshot on EVERY
    // request — the MEDULLA-P1-4 gap). Preference order:
    //   1. the MAINTAINED persistent per-graph `GraphTextIndex`, via `served_text`, when
    //      one is registered — no per-query rebuild, and it reflects every committed
    //      write incrementally (CONCEPT:MEDULLA-KG.storage.incremental-text);
    //   2. a snapshot-derived `medulla_text::TextIndex` built from `view` (the PRIOR
    //      behavior), for a graph with no `ServerIndexFactory` installed (a bare test
    //      harness, or a graph that predates the factory).
    // Built/bound ONLY when the plan actually references a text op, so a non-text
    // served query pays nothing either way.
    // The GROUP stage's key-group bound is the registry knob `uql.group.max_groups`
    // (MEDULLA-FEDERATED-QUERY-R733); the integrity-shape node budget is the registry
    // knob `validate_shape.node_budget` (MEDULLA-FEDERATED-QUERY-R005.700).
    let ctx = PlanCtx::new(view, semantic)
        .with_budget(medulla_exec_incremental::budget::Budget {
            max_groups: usize::try_from(
                medulla_server_api_knob_config::knob_config::knobs().uql_group_max_groups,
            )
            .unwrap_or(usize::MAX),
            max_shape_nodes: usize::try_from(
                medulla_server_api_knob_config::knob_config::knobs().validate_shape_node_budget,
            )
            .unwrap_or(usize::MAX),
            ..medulla_exec_incremental::budget::Budget::default()
        })
        // MEDULLA-FEDERATED-QUERY-R039: the replenishment rounds and first oversample window
        // are the registry knobs `retrieval.replenish_max_rounds` / `retrieval.oversample_factor`.
        .with_replenish(
            medulla_exec_incremental::exec::vector_rank::ReplenishPolicy {
                max_rounds: usize::try_from(
                    medulla_server_api_knob_config::knob_config::knobs()
                        .retrieval_replenish_max_rounds,
                )
                .unwrap_or(usize::MAX),
                oversample: usize::try_from(
                    medulla_server_api_knob_config::knob_config::knobs()
                        .retrieval_oversample_factor,
                )
                .unwrap_or(usize::MAX),
            },
        )
        // MEDULLA-CQ-XSRC-R009.3: a `DECAY HALF_LIFE` stage measures age against the engine
        // clock, never the process wall clock, so a replica and a test clock offset agree.
        .with_now_ms(
            i64::try_from(medulla_kernel::kernel::dispatch_support::authoritative_now_ms())
                .unwrap_or(i64::MAX),
        );
    #[cfg(feature = "text")]
    let need_text = plan_needs_text(&ops);
    #[cfg(feature = "text")]
    let persistent_text = served_text.filter(|st| st.available());
    #[cfg(feature = "text")]
    let snapshot_text_index: Option<medulla_text::TextIndex> =
        if need_text && persistent_text.is_none() {
            build_text_index_from_view(view)
        } else {
            None
        };
    #[cfg(feature = "text")]
    let ctx = if !need_text {
        ctx
    } else if let Some(served) = persistent_text {
        ctx.with_text(served)
    } else if let Some(index) = snapshot_text_index.as_ref() {
        ctx.with_text(index)
    } else {
        ctx
    };
    // CONCEPT:MEDULLA-KG.storage.incremental-spatial, L37 — bind a persistent spatial index into the served `PlanCtx` so a
    // served `Op::SpatialScan` gets pushed into the MAINTAINED per-graph
    // `GraphSpatialIndex` instead of rebuilding a throwaway packed Hilbert R-tree on
    // EVERY request. `None` (no factory installed, or the plan has no spatial op) keeps
    // `spatial_scan`'s prior ephemeral-build fallback — byte-for-byte the old behavior.
    #[cfg(feature = "geo")]
    let ctx = run_unified_bind_spatial(ctx, &ops, served_spatial);
    // CONCEPT:MEDULLA-KG.query.closure-backed-source — bind the caller's owner-scoped
    // foreign registry so a served `Op::Foreign` (`FOREIGN "<name>"`) / a `Named`
    // `Op::ForeignScan` resolves the caller's OWN registered sources (EH-373).
    #[cfg(feature = "federation")]
    let federated =
        medulla_federation::federation_opt::FederatedExec::new(served.foreign, federation.as_ref());
    #[cfg(feature = "federation")]
    let ctx = run_unified_bind_foreign(ctx, &federated);
    // CONCEPT:MEDULLA-KG.query.bind-server-side-text — bind the server-side text→vector embedder so a UQL `RANK BY ~ "text"`
    // (`Op::RankEmbed`) resolves its query vector at exec time (the NL→vector seam,
    // MEDULLA-411). This is the facade INJECTION POINT: the engine stores embeddings but
    // produces them CLIENT-side today (no in-process model), so a real embedding model — an
    // ONNX/remote embedding-service impl of `medulla_plan::TextEmbedder` producing vectors in the
    // graph's embedding space — is bound HERE. Absent a bound model an `Op::RankEmbed` is a
    // clean typed error (never a panic), exactly the documented unbound behavior. The
    // deterministic `HashEmbedder` fallback is opt-in via `MEDULLA_UQL_TEXT_EMBEDDER=hash` so the
    // seam is exercisable end-to-end offline (its ranking is deterministic but semantically
    // arbitrary — never the production default).
    let ctx = run_unified_bind_embedder(ctx);
    // RECONCILE (CONCEPT:MEDULLA-KG.query.native-time-series): attach the committed
    // store and its ownership scope atomically, plus the txn's staged-series
    // overlay (CONCEPT:MEDULLA-KG.query.txn-tsdb-read-your). A partial/missing scope never
    // leaves a raw store reachable through `TsScan`.
    #[cfg(feature = "tsdb")]
    let ctx = run_unified_bind_tsdb(ctx, tsdb, tsdb_tenant, tsdb_graph, staged_series);
    // CONCEPT:MEDULLA-KG.storage.derived-tensor-writeback-sink — bind the tensor CAS
    // write-back sink so a served `Op::TensorOp` actually runs instead of its
    // documented-but-unreachable "TensorOp requires a bound tensor store" error.
    #[cfg(feature = "tensor")]
    let ctx = run_unified_bind_tensor(ctx);
    #[cfg(all(feature = "shacl", feature = "owl-plan"))]
    let ctx = match served_shapes {
        Some(shapes) => ctx.with_shape_source(shapes),
        None => ctx,
    };
    // MEDULLA-FEDERATED-QUERY-R040.1.7 — the served retrieval request binds the
    // compiled constraints, the topic policy and the modality pair onto the context.
    let ctx = match retrieval {
        Some(request) => {
            let ctx = run_unified_bind_retrieval(ctx, view, graph_revision, request)?;
            match &request.modality {
                Some(pair) => bind_modality_encoders(ctx, &ops, pair)?,
                None => ctx,
            }
        }
        None => ctx,
    };
    let result = finish(&medulla_query_types::wire::Plan::new(ops), &ctx);
    #[cfg(feature = "federation")]
    log_federation_trace(federation.as_ref());
    result
}

/// The `Op::SpatialScan` leg-binding of [`run_unified_with`] (CONCEPT:MEDULLA-KG.storage.incremental-spatial, L37): bind a
/// persistent spatial index into the served `PlanCtx` only when the plan needs one
/// and a live, available index was supplied — otherwise keep `spatial_scan`'s
/// prior ephemeral-build fallback, byte-for-byte the old behavior.
#[cfg(feature = "geo")]
pub fn run_unified_bind_spatial<'a>(
    ctx: medulla_exec_incremental::exec::PlanCtx<'a>,
    ops: &[medulla_query_types::wire::Op],
    served_spatial: Option<&'a medulla_h_retrieve::secondary_indexes::ServedSpatialIndex>,
) -> medulla_exec_incremental::exec::PlanCtx<'a> {
    if !plan_needs_spatial(ops) {
        return ctx;
    }
    match served_spatial.filter(|s| s.available()) {
        Some(served) => ctx.with_spatial(served),
        None => ctx,
    }
}

/// Does `ops` read any foreign source (named or inline, top level or inside an
/// `Op::FuseRrf` branch)? Such a plan runs under a federation-optimizer session (EH-563).
#[cfg(all(feature = "query", feature = "federation"))]
fn plan_touches_foreign(ops: &[medulla_query_types::wire::Op]) -> bool {
    ops.iter().any(|op| match op {
        medulla_query_types::wire::Op::Foreign { .. }
        | medulla_query_types::wire::Op::ForeignScan { .. } => true,
        medulla_query_types::wire::Op::FuseRrf { branches, .. } => {
            branches.iter().any(|b| plan_touches_foreign(b))
        }
        _ => false,
    })
}

/// Log what one served federated query moved, fragment by fragment (EH-563 §7).
#[cfg(all(feature = "query", feature = "federation"))]
fn log_federation_trace(
    session: Option<&medulla_federation_engine::federation_opt::FederationSession>,
) {
    let Some(trace) = session.map(|s| s.trace()).filter(|t| !t.is_empty()) else {
        return;
    };
    tracing::info!(
        fragments = trace.len(),
        trace = %medulla_federation_engine::federation_opt::trace::render_trace(&trace),
        "federated query (EH-563)"
    );
}

/// The `Op::Foreign`/`Op::ForeignScan` leg-binding of [`run_unified_with`]
/// (CONCEPT:MEDULLA-KG.query.closure-backed-source): attach the caller's owner-scoped registry and
/// the query's federation-optimizer session (EH-563), each if any.
#[cfg(feature = "federation")]
pub fn run_unified_bind_foreign<'a>(
    ctx: medulla_exec_incremental::exec::PlanCtx<'a>,
    federated: &'a medulla_federation::federation_opt::FederatedExec<'a>,
) -> medulla_exec_incremental::exec::PlanCtx<'a> {
    if let Some(session) = federated.session {
        session.set_cache_scope(
            federated
                .registry
                .and_then(|registry| registry.cache_scope().cloned()),
        );
    }
    ctx.with_foreign_executor(federated)
}

/// The `Op::RankEmbed` leg-binding of [`run_unified_with`] (CONCEPT:MEDULLA-KG.query.bind-server-side-text): attach the
/// server-side text→vector embedder, if one is bound (`MEDULLA_UQL_TEXT_EMBEDDER=hash`
/// for the deterministic offline fallback; otherwise absent, and `Op::RankEmbed` is
/// a clean typed error).
#[cfg(feature = "query")]
pub fn run_unified_bind_embedder(
    ctx: medulla_exec_incremental::exec::PlanCtx<'_>,
) -> medulla_exec_incremental::exec::PlanCtx<'_> {
    match uql_text_embedder() {
        Some(embedder) => ctx.with_embedder(embedder),
        None => ctx,
    }
}

/// Does `ops` embed a query text (`Op::RankEmbed`), at the top level or inside an
/// `Op::FuseRrf` branch? Only such a plan needs a modality encoder.
#[cfg(feature = "query")]
fn plan_needs_embedder(ops: &[medulla_query_types::wire::Op]) -> bool {
    ops.iter().any(|op| match op {
        medulla_query_types::wire::Op::RankEmbed { .. } => true,
        medulla_query_types::wire::Op::FuseRrf { branches, .. } => {
            branches.iter().any(|b| plan_needs_embedder(b))
        }
        _ => false,
    })
}

/// The modality-encoder binding of [`run_unified_with`] (MEDULLA-FEDERATED-QUERY-R039.1.3):
/// a plan that embeds its query text under a modality pair takes the encoder of the pair's
/// query modality from the engine-local registry, looked up by the id the store's declared
/// space binds for that modality and the space's exact `(id, dimensions, revision)` tuple.
/// No entry refuses `QUERY_ENCODER_UNAVAILABLE`. A space that does not bind the query
/// modality is left to the rank step, which refuses `EMBEDDING_SPACE_INCOMPATIBLE`.
#[cfg(feature = "query")]
pub fn bind_modality_encoders<'a>(
    ctx: medulla_exec_incremental::exec::PlanCtx<'a>,
    ops: &[medulla_query_types::wire::Op],
    pair: &medulla_index_types::retrieval_request::ModalityPair,
) -> Result<medulla_exec_incremental::exec::PlanCtx<'a>, String> {
    if !plan_needs_embedder(ops) {
        return Ok(ctx);
    }
    let semantic = ctx.semantic;
    let Some(space) = semantic.space() else {
        return Ok(ctx);
    };
    let Some(binding) = space
        .modalities
        .iter()
        .find(|binding| binding.modality == pair.query)
    else {
        return Ok(ctx);
    };
    let encoder = medulla_plan::embed_registry::modality_encoders().lookup(
        &binding.encoder,
        &space.id,
        space.dimensions,
        &space.revision,
    )?;
    // MEDULLA-FEDERATED-QUERY-R039.1.5: each call the registry encoder serves is recorded once.
    let recorder = std::sync::Arc::new(medulla_exec_incremental::exec::EncodingRecorder::new(
        binding.encoder.clone(),
        space.revision.clone(),
        modality_name(pair.query).to_string(),
    ));
    Ok(ctx.with_embedder(encoder).with_encoding_recorder(recorder))
}

/// The lowercase name of a modality, as the receipt and the wire spell it.
pub fn modality_name(modality: medulla_index_types::embedding::Modality) -> &'static str {
    use medulla_index_types::embedding::Modality;
    match modality {
        Modality::Text => "text",
        Modality::Image => "image",
        Modality::Audio => "audio",
        Modality::Video => "video",
    }
}

/// The retrieval-request binding of [`run_unified_with`]
/// (MEDULLA-FEDERATED-QUERY-R040.1.7): compile the request's hard constraints over
/// the read view, cut topic fusion by the request's bounds and carry the modality
/// pair. Only the ranking steps R040.1.3, R040.2.3 and R039.1.3 read what this binds.
#[cfg(feature = "query")]
pub fn run_unified_bind_retrieval<'a>(
    ctx: medulla_exec_incremental::exec::PlanCtx<'a>,
    view: &'a medulla_graph_core::graph::GraphView,
    graph_revision: Option<u64>,
    request: &medulla_index_types::retrieval_request::RetrievalRequest,
) -> Result<medulla_exec_incremental::exec::PlanCtx<'a>, String> {
    let mut ctx = ctx;
    if let Some(constraints) = &request.constraints {
        let set = medulla_exec_incremental::exec::constraints::compile_constraints(
            view,
            constraints,
            graph_revision,
        )?;
        ctx = ctx.with_constraints(set);
    }
    if let Some(topic) = &request.topic {
        let top_topics = usize::try_from(topic.top_topics)
            .map_err(|_| "topic top_topics exceeds the platform word".to_string())?;
        // The fusion weight is the registry knob `retrieval.topic_weight`; the request
        // carries only the cut bounds (MEDULLA-FEDERATED-QUERY-R040.2.2).
        let policy = medulla_exec_incremental::exec::topic::TopicRankingPolicy::new(
            top_topics,
            topic.min_weight,
        )?
        .with_weight(
            medulla_server_api_knob_config::knob_config::knobs().retrieval_topic_weight as f32,
        )?;
        ctx = ctx.with_topic_policy(policy);
        // MEDULLA-FEDERATED-QUERY-R040.2.3: the one served backend reads the centroid nodes of
        // the read snapshot; no request field selects another. The centroids carry the
        // corpus revision the request names, and the graph revision the query reads is
        // what that revision must equal.
        ctx = ctx.with_topic_fusion(medulla_exec_incremental::exec::topic::TopicFusion {
            backend: std::sync::Arc::new(
                medulla_exec_incremental::exec::topic::StoredCentroidTopicBackend::new(
                    view,
                    topic.corpus_revision,
                    topic.space.clone(),
                ),
            ),
            current_corpus_revision: graph_revision,
        });
    }
    if let Some(pair) = &request.modality {
        ctx = ctx.with_modality_pair(pair.clone());
    }
    Ok(ctx)
}

/// The `Op::TsScan` leg-binding of [`run_unified_with`] (CONCEPT:MEDULLA-KG.query.native-time-series): attach the committed
/// store and its ownership scope atomically (a partial/missing scope never leaves
/// a raw store reachable through `TsScan`), then the txn's staged-series overlay
/// (CONCEPT:MEDULLA-KG.query.txn-tsdb-read-your) so an in-txn `TsScan` reads its own uncommitted points.
#[cfg(all(feature = "query", feature = "tsdb"))]
pub fn run_unified_bind_tsdb<'a>(
    ctx: medulla_exec_incremental::exec::PlanCtx<'a>,
    tsdb: Option<&'a medulla_tsdb::store::SeriesStore>,
    tsdb_tenant: Option<&'a str>,
    tsdb_graph: Option<&'a str>,
    staged_series: Option<&'a medulla_exec_incremental::exec::StagedSeries>,
) -> medulla_exec_incremental::exec::PlanCtx<'a> {
    let ctx = match (tsdb, tsdb_tenant, tsdb_graph) {
        (Some(store), Some(tenant), Some(graph)) => {
            ctx.with_tsdb(store).with_tsdb_scope(tenant, graph)
        }
        _ => ctx,
    };
    match staged_series {
        Some(staged) => ctx.with_staged_series(staged),
        None => ctx,
    }
}

/// The `Op::TensorOp` leg-binding of [`run_unified_with`] (CONCEPT:MEDULLA-KG.storage.derived-tensor-writeback-sink): bind the
/// tensor CAS write-back sink so a served `Op::TensorOp` actually runs instead of
/// its documented-but-unreachable "TensorOp requires a bound tensor store" error.
/// `Op::TensorScan`/`Op::TensorOp` read their INPUT tensor directly off the
/// queried `GraphView`'s node properties (`medulla_plan::exec::row_tensor`) — this
/// store is purely the write-back destination for a TensorOp's DERIVED output, so
/// a process-wide singleton (not threaded through `ServerState`/callers) is
/// sufficient and still gives real content-address dedup across requests, unlike a
/// fresh store per call. In-memory only for now — `TensorStore::persist`/`load`
/// (disk durability across restarts) is a follow-up, tracked the same way
/// `tsdb_store` earned its own dedicated `ServerState` wiring.
#[cfg(feature = "tensor")]
pub fn run_unified_bind_tensor(
    ctx: medulla_exec_incremental::exec::PlanCtx<'_>,
) -> medulla_exec_incremental::exec::PlanCtx<'_> {
    static TENSOR_STORE: std::sync::OnceLock<std::sync::Mutex<medulla_tensor::TensorStore>> =
        std::sync::OnceLock::new();
    let store =
        TENSOR_STORE.get_or_init(|| std::sync::Mutex::new(medulla_tensor::TensorStore::new()));
    ctx.with_tensor_store(store)
}

/// What a unified plan run hands back: the outer `Err` is a ready response
/// (off-lock execution failed), the inner result is the plan's scored rows or
/// its error message.
#[cfg(feature = "query")]
pub type UnifiedRunOutcome =
    Result<Result<Vec<medulla_types::unified_row::UnifiedRow>, String>, Response>;

/// The verified-carrier-scoped legs of one served unified plan, resolved once per
/// request before the result-cache probe: the tsdb `(tenant, namespace)` scope and the
/// caller's owner-scoped (tenant+principal) foreign-source registry (EH-373). Both are
/// derived from the verified read authority only, and both make a result
/// caller-specific, so
/// [`Self::salt_cache_key`] folds them into the result-cache key.
#[cfg(feature = "query")]
#[derive(Default)]
pub struct ServedPlanLegs {
    #[cfg(feature = "tsdb")]
    pub tsdb_scope: Option<(String, String)>,
    #[cfg(feature = "federation")]
    pub foreign: Option<medulla_server_ops::api::query_txn::foreign_catalog::OwnedForeignRegistry>,
    /// MEDULLA-CQ-CONN-R090 — per-source coverage of a host-driven foreign read: every
    /// named source, and whether the caller could read it.
    #[cfg(feature = "federation")]
    pub foreign_coverage: Vec<medulla_query_types::wire::UqlSourceCoverage>,
    /// EH-066 — the caller's visible decision log, bound when the plan reads it.
    #[cfg(feature = "decide")]
    pub decisions: Option<Arc<dyn medulla_exec_incremental::exec::DecisionSource>>,
    /// MEDULLA-TYPED-PACKS-R108.8 — the caller's usage log, bound when the plan reads it.
    pub usage: Option<Arc<dyn medulla_exec_incremental::exec::UsageSource>>,
    /// EH-400 — whether the named foreign sources the plan reads are fresh, and their
    /// watermarks (see [`ForeignWatermarks`]).
    #[cfg(feature = "result-cache")]
    pub watermarks: ForeignWatermarks,
    /// Whether the plan has a stage whose answer changes though no source it names does
    /// ([`answers_anew`]).
    #[cfg(feature = "result-cache")]
    pub answers_anew: bool,
    /// EH-396 — the tenant's active query adapter for this graph, bound when the plan
    /// ranks by vector.
    #[cfg(feature = "decide")]
    pub adapter: Option<Arc<medulla_server_ops::api::admin::served_adapter::ServedAdapter>>,
}

/// Whether a stage of `ops` answers anew for the same graph: it asks the clock (a `DECAY` stage
/// weighs a row by its age at the time of the read, MEDULLA-CQ-XSRC-R009.3) or runs a
/// registered function, which is replaced without a graph write.
#[cfg(all(feature = "query", feature = "result-cache"))]
fn answers_anew(ops: &[medulla_query_types::wire::Op]) -> bool {
    use medulla_query_types::wire::Op;
    ops.iter().any(|op| match op {
        Op::Decay { .. } => true,
        #[cfg(feature = "wasm-udf")]
        Op::Udf { .. } => true,
        #[cfg(feature = "text")]
        Op::FuseRrf { branches, .. } => branches.iter().any(|branch| answers_anew(branch)),
        _ => false,
    })
}

#[cfg(feature = "query")]
impl ServedPlanLegs {
    /// Resolve both legs for `plan`; `Err` is the caller-facing refusal text.
    pub async fn resolve(
        state: &Arc<RwLock<ServerState>>,
        graph_name: &str,
        read_authority: Option<&GraphReadAuthority>,
        plan: &medulla_query_types::wire::Plan,
        foreign_execution: Option<&medulla_catalog_types::foreign_read::ForeignReadExecutionRef>,
        foreign_executions: &[medulla_catalog_types::foreign_read::ForeignReadExecutionRef],
        same_as: Option<medulla_catalog_source_types::entity_link_proposal::SameAsResolver>,
    ) -> Result<Self, String> {
        #[cfg(not(feature = "tsdb"))]
        let _ = graph_name;
        #[cfg(not(any(feature = "federation", feature = "decide")))]
        let _ = state;
        #[cfg(not(any(feature = "tsdb", feature = "federation", feature = "decide")))]
        let _ = (read_authority, plan, foreign_execution, foreign_executions);
        #[cfg(not(feature = "federation"))]
        let _ = &same_as;
        #[cfg(feature = "federation")]
        let foreign_leg = served_foreign_leg(
            state,
            plan,
            read_authority,
            foreign_execution,
            foreign_executions,
            same_as,
        )
        .await?;
        Ok(Self {
            #[cfg(feature = "tsdb")]
            tsdb_scope: served_tsdb_scope(plan, graph_name, read_authority)?,
            #[cfg(feature = "federation")]
            foreign: foreign_leg.registry,
            #[cfg(feature = "federation")]
            foreign_coverage: foreign_leg.coverage,
            #[cfg(feature = "decide")]
            decisions: served_decision_leg(state, plan, read_authority).await?,
            usage: super::asset_usage::served_usage_leg(state, graph_name, read_authority, plan)
                .await?,
            #[cfg(feature = "result-cache")]
            watermarks: ForeignWatermarks::NotRead,
            #[cfg(feature = "result-cache")]
            answers_anew: answers_anew(&plan.ops),
            #[cfg(feature = "decide")]
            adapter: medulla_server_ops::api::admin::served_adapter::served_plan_adapter(
                state,
                graph_name,
                read_authority,
                plan,
            )
            .await,
        })
    }

    /// Whether the plan's answer may be cached: not when a leg reads state outside the
    /// graph version (the decision log changes without a graph write).
    #[cfg(feature = "result-cache")]
    pub fn cacheable(&self) -> bool {
        // MEDULLA-IDENTITY-R943: a point is appended to a series without a graph write.
        #[cfg(feature = "tsdb")]
        if self.tsdb_scope.is_some() {
            return false;
        }
        if self.answers_anew {
            return false;
        }
        // MEDULLA-TYPED-PACKS-R108.8: the usage log changes without a graph write.
        if self.usage.is_some() {
            return false;
        }
        #[cfg(feature = "decide")]
        return self.decisions.is_none();
        #[cfg(not(feature = "decide"))]
        true
    }

    /// Whether the plan's answer may be cached at all: [`Self::cacheable`] AND every named
    /// foreign source it reads has a fresh watermark (EH-400).
    #[cfg(feature = "result-cache")]
    pub fn cache_admissible(&self) -> bool {
        self.cacheable() && self.watermarks.cacheable()
    }

    /// Append the foreign sources' watermarks to a result-cache key payload (EH-400), so a
    /// connector checkpoint advance retires the cached answer.
    #[cfg(feature = "result-cache")]
    pub fn salt_watermarks(&self, payload: &mut Vec<u8>) {
        self.watermarks.salt(payload);
    }

    /// Decide the watermark leg for `plan` against the queried graph's watermark nodes.
    #[cfg(feature = "result-cache")]
    fn with_watermarks(mut self, core: &GraphCore, plan: &medulla_query_types::wire::Plan) -> Self {
        self.watermarks = ForeignWatermarks::for_ops(core, &plan.ops);
        #[cfg(feature = "federation")]
        if let Some(foreign) = self.foreign.as_mut() {
            let ttl_s =
                medulla_server_api_knob_config::knob_config::knobs().federation_web_cache_ttl_s;
            let web_ttl_ms = |name: &str| {
                let spec = foreign.registry().spec(name)?;
                medulla_federation::federation_opt::web_entry_ttl_ms(
                    spec,
                    ttl_s,
                    foreign.registry().allow(),
                )
            };
            // The declared caches are read from the graph's authority rows, once and only
            // when a named non-web source is read.
            let declared = std::cell::OnceCell::new();
            let declared_cache_s = |name: &str| {
                declared
                    .get_or_init(|| {
                        medulla_virtual_graph::source_selection::fixture_from_schema_sources(
                            &core.schema_sources(),
                        )
                        .map(|fixture| fixture.declared_caches())
                        .unwrap_or_default()
                    })
                    .get(name)
                    .copied()
            };
            // An undeclared source is virtual: its answer is never kept as a whole-result copy
            // either (MEDULLA-CQ-CONN-R067.6).
            let watermarks = std::mem::take(&mut self.watermarks).only_declared(
                &plan.ops,
                &web_ttl_ms,
                &declared_cache_s,
            );
            let fragments = ForeignWatermarks::fragment_sources(
                core,
                &plan.ops,
                &web_ttl_ms,
                &declared_cache_s,
            );
            self.watermarks = watermarks;
            // The scope also names the verified owner a plan-evolution run observes and keeps
            // plans under (MEDULLA-FEDERATED-QUERY-R091.3), so every registry gets one. A
            // source without an entry in it stores and serves no copy.
            foreign.install_fragment_cache(fragments.unwrap_or_default());
        }
        self
    }

    #[cfg(not(feature = "result-cache"))]
    fn with_watermarks(self, _core: &GraphCore, _plan: &medulla_query_types::wire::Plan) -> Self {
        self
    }

    /// Append the tenant-specific parts of these legs to a result-cache key payload
    /// (the tsdb tenant + namespace first, byte-identical to the prior tsdb salt, then the
    /// foreign registry's digest of its owner and every resolved source, so a grant,
    /// revocation or re-registration never serves stale foreign rows).
    #[cfg(feature = "result-cache")]
    pub fn salt_cache_key(&self, payload: &mut Vec<u8>) {
        #[cfg(feature = "tsdb")]
        if let Some((tenant, graph)) = self.tsdb_scope.as_ref() {
            payload.extend_from_slice(tenant.as_bytes());
            payload.extend_from_slice(graph.as_bytes());
        }
        #[cfg(feature = "federation")]
        if let Some(foreign) = self.foreign.as_ref() {
            payload.extend_from_slice(foreign.cache_salt().as_bytes());
        }
        // EH-396: the active adapter re-aims vector ranks, so it keys the answer.
        #[cfg(feature = "decide")]
        medulla_server_ops::api::admin::served_adapter::salt(self.adapter.as_deref(), payload);
        #[cfg(not(any(feature = "tsdb", feature = "federation", feature = "decide")))]
        let _ = payload;
    }
}

/// The caller's visible decision log for a plan with a `DECISIONS` source (EH-066) or
/// a `SOURCE RELIABILITY` stage (EH-525), derived from the verified carrier only; `None`
/// for a plan that does not read it, and for a reputation-only plan without a carrier
/// or a log (the stage then keeps its belief-graph prior).
#[cfg(all(feature = "query", feature = "decide"))]
async fn served_decision_leg(
    state: &Arc<RwLock<ServerState>>,
    plan: &medulla_query_types::wire::Plan,
    read_authority: Option<&GraphReadAuthority>,
) -> Result<Option<Arc<dyn medulla_exec_incremental::exec::DecisionSource>>, String> {
    let required = plan_needs_decisions(&plan.ops);
    if !required && !plan_reads_reputation(&plan.ops) {
        return Ok(None);
    }
    let source = served_reputation_source(state, read_authority).await;
    if read_authority
        .and_then(GraphReadAuthority::carrier)
        .is_none()
        && required
    {
        medulla_kernel::metrics::process().access_denied();
        return Err("ACCESS_DENIED: DECISIONS requires a verified tenant carrier".to_string());
    }
    if source.is_none() && required {
        return Err("DECISIONS: the decision log is unavailable on this server".to_string());
    }
    Ok(source)
}

/// The caller's visible decision log for a reader of learned reputation (`SOURCE
/// RELIABILITY`, `EpistemicStatus`, `RankByProvenance`), derived from the verified carrier
/// only; `None` without a carrier or a log, where the reader keeps the belief-graph prior.
#[cfg(all(feature = "query", feature = "decide"))]
pub async fn served_reputation_source(
    state: &Arc<RwLock<ServerState>>,
    read_authority: Option<&GraphReadAuthority>,
) -> Option<Arc<dyn medulla_exec_incremental::exec::DecisionSource>> {
    let carrier = read_authority.and_then(GraphReadAuthority::carrier)?;
    match medulla_server_ops::api::admin::decide_seam(state).await {
        Some(decide) => decide.decision_source(state, carrier).await,
        None => None,
    }
}

/// Parse UQL `text` into the `wire::Plan` every UQL front-end runs; a parse error is
/// the caret-annotated refusal response.
#[cfg(feature = "query")]
pub fn parse_uql(req_id: u64, text: &str) -> Result<medulla_query_types::wire::Plan, Response> {
    medulla_uql::parse(text)
        .map_err(|e| Response::err(req_id, format!("{}: {}", e.code, e.render(text))))
}

/// Digest convention for a host-driven UQL foreign read. Formatting and bound
/// parameter values are part of the query identity; the parsed plan digest is
/// checked separately by the served leg resolver.
#[cfg(feature = "query")]
pub fn foreign_uql_query_digest(
    text: &str,
    params: &std::collections::BTreeMap<String, medulla_query_types::wire::UqlParam>,
) -> Result<medulla_types_contract::contract::Digest256, String> {
    let params_bytes = rmp_serde::to_vec_named(params)
        .map_err(|error| format!("INTERNAL: UQL parameter digest serialization failed: {error}"))?;
    medulla_types_contract::contract::Digest256::framed(
        b"eg/foreign-read/uql-query/v1",
        &[text.as_bytes(), &params_bytes],
    )
}

#[cfg(all(test, feature = "query"))]
mod foreign_query_digest_tests {
    use super::foreign_uql_query_digest;
    use medulla_server_ops::api::query_txn::query_support::canonical_plan_digest;
    use std::collections::BTreeMap;

    #[test]
    fn plan_pin_is_available_without_federation() {
        let plan = medulla_uql::parse("MATCH (:Issue)").expect("valid plan");
        let canonical =
            medulla_types_contract::contract::canonical_value_of(&plan).expect("canonical plan");
        let bytes = rmp_serde::to_vec_named(&canonical).expect("serializable plan");
        assert_eq!(
            canonical_plan_digest(&plan).expect("canonical digest"),
            medulla_types_contract::contract::Digest256::sha256(&bytes)
        );
    }

    #[test]
    fn uql_query_digest_binds_text_and_typed_parameters() {
        let empty = BTreeMap::new();
        let baseline = foreign_uql_query_digest("MATCH (:Issue)", &empty).expect("digest");
        assert_eq!(
            baseline,
            foreign_uql_query_digest("MATCH (:Issue)", &empty).expect("same digest")
        );

        let mut params = BTreeMap::new();
        params.insert(
            "state".to_string(),
            medulla_query_types::wire::UqlParam::Str("open".to_string()),
        );
        let bound = foreign_uql_query_digest("MATCH (:Issue)", &params).expect("bound digest");
        assert_ne!(
            baseline, bound,
            "typed parameters are part of the query pin"
        );
        assert_ne!(
            bound,
            foreign_uql_query_digest("MATCH (:Issue) |> LIMIT 1", &params)
                .expect("different text digest"),
            "query text is part of the query pin"
        );
    }
}

#[cfg(feature = "query")]
impl QueryHandlerCtx<'_> {
    pub async fn served_legs_with_foreign_executions(
        &self,
        plan: &medulla_query_types::wire::Plan,
        foreign_execution: Option<&medulla_catalog_types::foreign_read::ForeignReadExecutionRef>,
        foreign_executions: &[medulla_catalog_types::foreign_read::ForeignReadExecutionRef],
    ) -> Result<ServedPlanLegs, Response> {
        // MEDULLA-CQ-XSRC-R004.5: a read of two or more sources joins across the approved
        // `owl:sameAs` links the caller may read. The links are read from the caller's
        // served snapshot narrowed by the read scope (the view the query itself runs on),
        // once per query, and the components around the rows are resolved at bind time.
        // A single-source read keeps the host's own row ids.
        let same_as: Option<medulla_catalog_source_types::entity_link_proposal::SameAsResolver> =
            if foreign_executions.len() >= 2 {
                let (snap, _) = super::sql_read::sql_read_snapshot(
                    self.core,
                    #[cfg(feature = "security")]
                    self.caller,
                    #[cfg(feature = "security")]
                    self.rls,
                    #[cfg(feature = "security")]
                    self.read_authority,
                );
                let reader = medulla_server_api_knob_config::read_scope::ReadCaller::from_authority(
                    self.read_authority,
                    self.graph_name,
                );
                let scoped = super::segment_filter::filter_visible_units(
                    snap,
                    &reader,
                    &medulla_server_api_knob_config::read_scope::bound_variables(plan),
                )
                .map_err(|error| Response::err(self.req_id, error.to_string()))?;
                let view = scoped.view;
                Some(
                    Arc::new(move |seeds: &[String]| {
                        super::entity_link::approved_same_as_components(&view, seeds)
                    })
                        as medulla_catalog_source_types::entity_link_proposal::SameAsResolver,
                )
            } else {
                None
            };
        ServedPlanLegs::resolve(
            self.state,
            self.graph_name,
            self.read_authority,
            plan,
            foreign_execution,
            foreign_executions,
            same_as,
        )
        .await
        .map(|legs| {
            if foreign_execution.is_some() || !foreign_executions.is_empty() {
                // Page-backed executions are request-scoped; catalog watermarks
                // cannot prove their transient row buffers are cache-equivalent.
                #[allow(unused_mut)]
                let mut legs = legs;
                #[cfg(feature = "result-cache")]
                {
                    legs.watermarks = ForeignWatermarks::Unfresh;
                }
                legs
            } else {
                legs.with_watermarks(self.core, plan)
            }
        })
        .map_err(|denied| Response::err(self.req_id, denied))
    }
}

/// Resolve the tsdb/text/geo/federation legs and run `plan` off-lock via
/// `run_unified`, exactly as `UnifiedQuery`/`Uql`/`NlQuery` already
/// did inline — pure extract-method out of those three arms' bodies (identical
/// duplicated code in each), no behaviour change. Returns `compute_off_lock`'s
/// raw nested result unchanged; callers keep doing their own
/// `Ok(Ok(rows))`/`Ok(Err(msg))`/`Err(resp)` handling (result-cache storage and
/// the error message text differ per caller, so that stays out of here).
#[cfg(feature = "query")]
pub async fn run_unified_off_lock(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    core: &Arc<GraphCore>,
    read: UnifiedRead,
    scope: &ReadScope,
) -> UnifiedRunOutcome {
    run_unified_off_lock_with(state, req_id, core, read, scope, execute_rows).await
}

/// What one off-lock unified read runs: the snapshot, the plan and its bound legs.
#[cfg(feature = "query")]
pub struct UnifiedRead {
    pub snap: Arc<medulla_graph_core::graph::GraphView>,
    pub plan: medulla_query_types::wire::Plan,
    pub legs: ServedPlanLegs,
    /// MEDULLA-FEDERATED-QUERY-R040.1.7: the served retrieval request, already validated.
    pub retrieval: Option<medulla_index_types::retrieval_request::RetrievalRequest>,
    /// The query policies of the tenant (MEDULLA-FEDERATED-QUERY-R706); `None` when it has none,
    /// or when the finisher binds them itself.
    pub policies: Option<StatementPolicies>,
}

/// [`run_unified_off_lock`] with a caller-chosen finisher (see [`run_unified_with`]).
#[cfg(feature = "query")]
pub async fn run_unified_off_lock_with<T, F>(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    core: &Arc<GraphCore>,
    read: UnifiedRead,
    scope: &ReadScope,
    finish: F,
) -> Result<Result<T, String>, Response>
where
    T: Send + 'static,
    F: FnOnce(
            &medulla_query_types::wire::Plan,
            &medulla_exec_incremental::exec::PlanCtx,
        ) -> Result<T, String>
        + Send
        + 'static,
{
    let UnifiedRead {
        snap,
        plan,
        legs,
        retrieval,
        policies,
    } = read;
    let evaluations = policies.as_ref().map(StatementPolicies::log);
    // MEDULLA-IDENTITY-R023.3 / R610.3: the one read chokepoint narrows the snapshot to
    // the verified caller's tenant and visible knowledge units, after the row-level
    // security view and before any answer is computed or cached.
    let snap = scope.narrow(
        req_id,
        core.version(),
        snap,
        &medulla_server_api_knob_config::read_scope::bound_variables(&plan),
    )?;
    let core_for_ctx = core.clone();
    let ServedPlanLegs {
        #[cfg(feature = "tsdb")]
        tsdb_scope,
        #[cfg(feature = "federation")]
        foreign,
        #[cfg(feature = "decide")]
        decisions,
        usage,
        #[cfg(feature = "decide")]
        adapter,
        ..
    } = legs;
    #[cfg(feature = "tsdb")]
    let (tsdb, tsdb_tenant, tsdb_graph) = bound_tsdb_leg(state, tsdb_scope).await;
    #[cfg(not(feature = "tsdb"))]
    let _ = state;
    let result = compute_off_lock(req_id, move || {
        let finish = move |plan: &medulla_query_types::wire::Plan,
                           ctx: &medulla_exec_incremental::exec::PlanCtx<'_>| {
            match &policies {
                Some(policies) => policies.bound(ctx, |ctx| finish(plan, ctx)),
                None => finish(plan, ctx),
            }
        };
        let finish = with_usage_log(usage, finish);
        #[cfg(feature = "decide")]
        let finish = with_decision_log(decisions, finish);
        // EH-396: the tenant's adapter re-aims every vector rank of the plan.
        #[cfg(feature = "decide")]
        let plan = medulla_server_ops::api::admin::served_adapter::adapt_plan(
            plan,
            adapter,
            uql_text_embedder(),
        );
        run_unified_with_staged_finish(
            plan,
            &snap,
            (&core_for_ctx, &[]),
            #[cfg(feature = "federation")]
            bound_registry(&foreign),
            #[cfg(feature = "tsdb")]
            TsdbLegBind {
                tsdb: tsdb.as_deref(),
                tsdb_tenant: tsdb_tenant.as_deref(),
                tsdb_graph: tsdb_graph.as_deref(),
                // Off-txn: no staged-series overlay (CONCEPT:MEDULLA-KG.query.txn-tsdb-read-your).
                staged_series: None,
            },
            retrieval.as_ref(),
            finish,
        )
    })
    .await;
    scope
        .audit_policy_log(req_id, evaluations.as_ref())
        .map_err(|code| Response::err(req_id, code.as_str()))?;
    // MEDULLA-IDENTITY-R023.5: the read ran, so its audit outcome is owed.
    scope
        .close(matches!(result, Ok(Ok(_))))
        .map_err(|code| Response::err(req_id, code.as_str()))?;
    result
}

#[cfg(feature = "tsdb")]
pub async fn bound_tsdb_leg(
    state: &Arc<RwLock<ServerState>>,
    scope: Option<(String, String)>,
) -> (
    Option<Arc<medulla_tsdb::store::SeriesStore>>,
    Option<String>,
    Option<String>,
) {
    let store = if scope.is_some() {
        state.read().await.tsdb_store.clone()
    } else {
        None
    };
    let (tenant, graph) = scope.map_or((None, None), |(tenant, graph)| (Some(tenant), Some(graph)));
    (store, tenant, graph)
}

/// Wrap `finish` so it runs over a ctx with the caller's usage log bound
/// (MEDULLA-TYPED-PACKS-R108.8).
#[cfg(feature = "query")]
fn with_usage_log<T>(
    log: Option<Arc<dyn medulla_exec_incremental::exec::UsageSource>>,
    finish: impl FnOnce(
        &medulla_query_types::wire::Plan,
        &medulla_exec_incremental::exec::PlanCtx,
    ) -> Result<T, String>,
) -> impl FnOnce(
    &medulla_query_types::wire::Plan,
    &medulla_exec_incremental::exec::PlanCtx,
) -> Result<T, String> {
    move |plan, ctx| match log.as_deref() {
        Some(log) => finish(plan, &ctx.clone().with_usage(log)),
        None => finish(plan, ctx),
    }
}

/// Wrap `finish` so it runs over a ctx with the caller's decision log bound (EH-066).
#[cfg(all(feature = "query", feature = "decide"))]
fn with_decision_log<T>(
    log: Option<Arc<dyn medulla_exec_incremental::exec::DecisionSource>>,
    finish: impl FnOnce(
        &medulla_query_types::wire::Plan,
        &medulla_exec_incremental::exec::PlanCtx,
    ) -> Result<T, String>,
) -> impl FnOnce(
    &medulla_query_types::wire::Plan,
    &medulla_exec_incremental::exec::PlanCtx,
) -> Result<T, String> {
    move |plan, ctx| match log.as_deref() {
        Some(log) => finish(plan, &ctx.clone().with_decisions(log)),
        None => finish(plan, ctx),
    }
}

// EH-563 — the served path runs foreign leaves through the federation optimizer.
#[cfg(all(test, feature = "federation"))]
mod federation_served_tests;

/// CONCEPT:MEDULLA-KG.storage.derived-tensor-writeback-sink — served-path proof that
/// `run_unified` (not just `medulla-plan`'s own internal executor, already proven by
/// `crates/medulla-plan/src/tensor_tests.rs`) now binds a tensor store: an
/// `Op::TensorScan` + `Op::TensorOp` plan run through the SAME entry point every
/// `UnifiedQuery`/`Uql` request uses now executes and returns rows
/// instead of the "TensorOp requires a bound tensor store" error `run_unified`
/// deterministically returned before the `.with_tensor_store(...)` binding was
/// added.
#[cfg(all(test, feature = "tensor"))]
mod tensor_served_round_trip_tests {
    use super::*;
    use medulla_graph_core::graph::GraphCore;
    use medulla_query_types::wire::{TensorOpKind, TensorReduceKind};
    use medulla_semantic_index::semantic::SemanticStore;
    use medulla_tensor::{Buffer, Tensor};

    fn blob(v: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&v).unwrap()
    }

    /// A `Frame` layer of three nodes each holding the same dense 2×3 tensor in
    /// their conventional `tensor` property, mirroring
    /// `medulla_plan::tensor_tests::frames()`.
    fn frames_view() -> medulla_graph_core::graph::GraphView {
        let core = GraphCore::new();
        let t = Tensor::new(vec![2, 3], Buffer::F32(vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0])).unwrap();
        let tv = serde_json::to_value(&t).unwrap();
        for id in ["F1", "F2", "F3"] {
            core.add_node(
                id.into(),
                blob(serde_json::json!({ "type": "Frame", "tensor": tv })),
            );
        }
        core.analysis_snapshot()
    }

    fn served_indexes() -> ServedIndexes<'static> {
        ServedIndexes {
            graph_revision: None,
            #[cfg(feature = "text")]
            text: None,
            #[cfg(feature = "geo")]
            spatial: None,
            #[cfg(feature = "federation")]
            foreign: None,
            #[cfg(all(feature = "shacl", feature = "owl-plan"))]
            shapes: None,
            #[cfg(not(any(feature = "text", feature = "geo")))]
            _marker: std::marker::PhantomData,
        }
    }

    fn call_run_unified(
        plan: medulla_query_types::wire::Plan,
    ) -> Result<Vec<(String, Option<f32>)>, String> {
        let view = frames_view();
        let semantic = SemanticStore::new();
        run_unified_with(
            plan,
            &view,
            &semantic,
            served_indexes(),
            #[cfg(feature = "tsdb")]
            TsdbLegBind {
                tsdb: None,
                tsdb_tenant: None,
                tsdb_graph: None,
                staged_series: None,
            },
            None,
            execute_rows,
        )
        .map(|rows| {
            rows.iter()
                .map(medulla_types::unified_row::UnifiedRow::pair)
                .collect()
        })
    }

    #[test]
    fn served_tensor_scan_and_op_executes_instead_of_erroring() {
        let plan = medulla_query_types::wire::Plan::new(vec![
            medulla_query_types::wire::Op::TensorScan {
                layer: "Frame".into(),
            },
            medulla_query_types::wire::Op::TensorOp {
                kind: TensorOpKind::Reduce {
                    axis: 1,
                    kind: TensorReduceKind::Mean,
                },
            },
        ]);
        let rows = call_run_unified(plan).expect(
            "served TensorOp must execute now that run_unified binds a tensor store, \
             not error with 'TensorOp requires a bound tensor store'",
        );
        let mut ids: Vec<&str> = rows.iter().map(|(id, _)| id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, vec!["F1", "F2", "F3"]);
    }

    /// Before the fix, `run_unified` had no `tensor_store` binding at all, so this
    /// exact plan deterministically failed with "TensorOp requires a bound tensor
    /// store" regardless of input — the gap this test closes.
    #[test]
    fn served_tensor_op_without_the_fix_would_have_errored() {
        let plan = medulla_query_types::wire::Plan::new(vec![
            medulla_query_types::wire::Op::TensorScan {
                layer: "Frame".into(),
            },
            medulla_query_types::wire::Op::TensorOp {
                kind: TensorOpKind::Elementwise {
                    op: medulla_query_types::wire::TensorElementwiseOp::Mul,
                    scalar: 2.0,
                },
            },
        ]);
        assert!(
            call_run_unified(plan).is_ok(),
            "TensorOp over the served path must not deterministically error"
        );
    }
}

// MEDULLA-IDENTITY-R610.3 — served-path proof that the ONE read chokepoint
// `run_unified_off_lock_with` (the funnel of `Method::Uql`, `Method::UnifiedQuery`
// and `Method::Sql`) injects the tenant predicate: it collects the plan's bound
// node variables and the verified carrier's tenant (never the query text) and
// narrows the snapshot to the accessible graph set — the tenant's own graph,
// its sharing ancestors' graphs, nearest first, and the commons — built from the
// stored `TenantParent` links. No other caller duplicates the injection.
#[cfg(all(test, feature = "query"))]
mod tenant_scope_served_tests {
    use super::{run_unified_off_lock_with, ServedPlanLegs, UnifiedRead};
    use crate::query::segment_filter::ReadScope;
    use medulla_graph_core::graph::{GraphCore, GraphView};
    use medulla_identity_core_types_relations::segment::UnitPrincipal;
    use medulla_identity_core_types_relations::tenancy::TenantId;
    use medulla_query_types::wire::{Op, Plan};
    use medulla_server_api::state::ServerState;
    use medulla_server_api_knob_config::read_scope::{bound_variables, ReadCaller};
    use medulla_server_ops::api::query_txn::query_support::execute_rows;
    use std::sync::Arc;
    use tokio::sync::RwLock;

    fn blob(v: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&v).unwrap()
    }

    fn state() -> Arc<RwLock<ServerState>> {
        let isolation = ServerState::test_isolation("tenant-scope-test-agent");
        Arc::new(RwLock::new(
            medulla_server::seams_install::new_state_for_test("unit-test-secret", isolation),
        ))
    }

    fn caller(principal: &str, tenant: &str) -> ReadCaller {
        ReadCaller {
            principal: UnitPrincipal {
                id: principal.into(),
                placement: format!("tenant__{tenant}"),
                tenant: tenant.into(),
            },
            tenant: TenantId::new(tenant).ok(),
            held_markings: Default::default(),
            reader: medulla_graph_core::rls::Reader::Person,
        }
    }

    fn scope(tenant: &str) -> ReadScope {
        ReadScope {
            caller: caller("usr:team-user", tenant),
            graph_name: format!("tenant__{tenant}"),
            #[cfg(all(feature = "security", feature = "redb"))]
            persistence: None,
            #[cfg(all(feature = "security", feature = "redb"))]
            pending: std::sync::Mutex::new(None),
        }
    }

    /// The stored graph: `team` -> `corp` as a `TenantParent` link with `corp`
    /// shared, one node placed in each of `team` and `corp`, one unplaced commons
    /// node and one node placed in a foreign tenant.
    fn tenant_graph() -> (Arc<GraphCore>, Arc<GraphView>) {
        let core = GraphCore::new();
        core.add_node(
            "tp-team-corp".into(),
            blob(serde_json::json!({
                "node_type": "TenantParent",
                "tenant": "team",
                "parent": "corp",
                "shared": true,
            })),
        );
        core.add_node("own".into(), blob(serde_json::json!({ "tenant": "team" })));
        core.add_node(
            "shared_ancestor".into(),
            blob(serde_json::json!({ "tenant": "corp" })),
        );
        core.add_node(
            "common".into(),
            blob(serde_json::json!({ "title": "a commons document" })),
        );
        core.add_node(
            "foreign".into(),
            blob(serde_json::json!({ "tenant": "other" })),
        );
        let view = core.analysis_snapshot();
        (Arc::new(core), Arc::new(view))
    }

    async fn run(
        core: &Arc<GraphCore>,
        snap: Arc<GraphView>,
        plan: Plan,
        tenant: &str,
    ) -> Result<
        Result<Vec<(String, Option<f32>)>, String>,
        medulla_protocol_types_result_contract::support_04::Response,
    > {
        run_unified_off_lock_with(
            &state(),
            1,
            core,
            UnifiedRead {
                snap,
                plan,
                legs: ServedPlanLegs::default(),
                retrieval: None,
                policies: None,
            },
            &scope(tenant),
            execute_rows,
        )
        .await
        .map(|result| {
            result.map(|rows| {
                rows.iter()
                    .map(medulla_types::unified_row::UnifiedRow::pair)
                    .collect()
            })
        })
    }

    // spec: MEDULLA-CQ-XSRC-R004.5
    #[test]
    fn the_same_as_walk_follows_only_edges_the_caller_may_read() {
        use crate::query::entity_link::approved_same_as_components;
        use crate::query::segment_filter::filter_visible_units;
        let core = GraphCore::new();
        core.add_node(
            "tp-team-corp".into(),
            blob(serde_json::json!({
                "node_type": "TenantParent", "tenant": "team", "parent": "corp", "shared": true,
            })),
        );
        for (id, tenant) in [
            ("src_a:1", "other"),
            ("src_b:1", "other"),
            ("src_a:2", "team"),
            ("src_b:2", "team"),
            ("src_c:1", "team"),
        ] {
            core.add_node(id.into(), blob(serde_json::json!({ "tenant": tenant })));
        }
        let approved = blob(serde_json::json!({
            "relationship": "owl:sameAs", "approved_by": "ops@local",
        }));
        // A foreign tenant's approved link, a link between two of the caller's own nodes, and
        // an approved edge from the caller's own node to the foreign tenant's node.
        for (from, to) in [
            ("src_a:1", "src_b:1"),
            ("src_a:2", "src_b:2"),
            ("src_c:1", "src_a:1"),
        ] {
            core.add_edge(from.into(), to.into(), approved.clone())
                .expect("both endpoints exist");
        }
        let seeds: Vec<String> = ["src_a:1", "src_b:1", "src_a:2", "src_b:2", "src_c:1"]
            .map(String::from)
            .to_vec();
        let scoped = filter_visible_units(
            Arc::new(core.analysis_snapshot()),
            &caller("usr:team-user", "team"),
            &["n".to_owned()],
        )
        .expect("the plan binds a node variable");
        let components = approved_same_as_components(&scoped.view, &seeds);
        // The caller's own approved link joins.
        assert_eq!(components.canonical_row_id("src_b", "2"), "src_a:2");
        // The foreign tenant's link never joins, nor does an edge into a node the caller
        // cannot read.
        assert_eq!(components.canonical_row_id("src_a", "1"), "src_a:1");
        assert_eq!(components.canonical_row_id("src_b", "1"), "src_b:1");
        assert_eq!(components.canonical_row_id("src_c", "1"), "src_c:1");
        // The same walk over the unscoped view joins all three, so the scope is what
        // keeps the foreign link out.
        let all = approved_same_as_components(&core.analysis_snapshot(), &seeds);
        assert_eq!(all.canonical_row_id("src_b", "1"), "src_a:1");
        assert_eq!(all.canonical_row_id("src_c", "1"), "src_a:1");
    }

    // spec: MEDULLA-IDENTITY-R610.3
    #[tokio::test]
    async fn the_served_read_chokepoint_scopes_the_plan_to_the_tenant_predicate() {
        let (core, snap) = tenant_graph();
        let plan = Plan::new(vec![Op::ScanAll {}]);
        // The executor collects the plan's bound node variables; the predicate
        // binds the first one.
        assert_eq!(bound_variables(&plan), vec!["n".to_owned()]);
        let rows = run(&core, snap, plan, "team")
            .await
            .expect("the chokepoint scopes and runs; only a refusal may refuse here")
            .expect("the scoped read executes");
        let mut ids: Vec<&str> = rows.iter().map(|(id, _)| id.as_str()).collect();
        ids.sort();
        assert_eq!(
            ids,
            vec!["common", "own", "shared_ancestor", "tp-team-corp"],
            "the tenant sees its own graph, the shared ancestor's graph and the \
             commons, and nothing else — the foreign tenant's node is hidden"
        );
    }

    /// One store holding four tenants: `mid` -> `root` with `root` shared,
    /// `leaf` -> `mid` with `mid` private, a foreign `other`, and an unplaced
    /// commons note.
    fn chain_graph() -> (Arc<GraphCore>, Arc<GraphView>) {
        let core = GraphCore::new();
        core.add_node(
            "link-mid".into(),
            blob(serde_json::json!({
                "node_type": "TenantParent", "tenant": "mid", "parent": "root", "shared": true,
            })),
        );
        core.add_node(
            "link-leaf".into(),
            blob(serde_json::json!({
                "node_type": "TenantParent", "tenant": "leaf", "parent": "mid",
            })),
        );
        for tenant in ["root", "mid", "leaf", "other"] {
            core.add_node(
                format!("note-{tenant}"),
                blob(serde_json::json!({ "node_type": "Note", "tenant": tenant })),
            );
        }
        core.add_node(
            "note-commons".into(),
            blob(serde_json::json!({ "node_type": "Note" })),
        );
        let view = core.analysis_snapshot();
        (Arc::new(core), Arc::new(view))
    }

    async fn visible_notes(
        core: &Arc<GraphCore>,
        snap: Arc<GraphView>,
        tenant: &str,
    ) -> Vec<String> {
        let rows = run(core, snap, Plan::new(vec![Op::ScanAll {}]), tenant)
            .await
            .expect("the chokepoint scopes and runs")
            .expect("the scoped read executes");
        let mut ids: Vec<String> = rows
            .into_iter()
            .map(|(id, _)| id)
            .filter(|id| id.starts_with("note-"))
            .collect();
        ids.sort();
        ids
    }

    /// Several tenants read the SAME store through the one chokepoint: each sees
    /// its own graph, its sharing ancestors' graphs and the commons, and nothing
    /// else. A private ancestor (`mid`) is skipped while a shared one further up
    /// (`root`) still reaches the leaf; the foreign tenant sees only its own.
    // spec: MEDULLA-IDENTITY-R610.3
    #[tokio::test]
    async fn tenants_in_one_store_see_own_shared_ancestors_and_commons_only() {
        let (core, snap) = chain_graph();
        let expected: [(&str, &[&str]); 4] = [
            ("root", &["note-commons", "note-root"]),
            ("mid", &["note-commons", "note-mid", "note-root"]),
            ("leaf", &["note-commons", "note-leaf", "note-root"]),
            ("other", &["note-commons", "note-other"]),
        ];
        for (tenant, want) in expected {
            assert_eq!(
                visible_notes(&core, snap.clone(), tenant).await,
                want.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
                "tenant {tenant} reads exactly its own, shared-ancestor and commons notes"
            );
        }
    }

    /// The three-level chain read by its leaf, then an unscopable plan from the
    /// same leaf: refused with `QUERY_UNSCOPABLE`, and the store is unchanged.
    // spec: MEDULLA-IDENTITY-R610.6
    #[tokio::test]
    async fn chain_leaf_reads_in_order_and_unscopable_plan_is_refused() {
        let (core, snap) = chain_graph();
        let want = vec!["note-commons", "note-leaf", "note-root"];
        assert_eq!(visible_notes(&core, snap.clone(), "leaf").await, want);
        // A filter that opens a plan reads the graph, and reads it through the same scope: the
        // private parent, its link and the foreign tenant stay out.
        let filter = Plan::new(vec![Op::Filter { preds: Vec::new() }]);
        let read = run(&core, snap.clone(), filter, "leaf").await;
        let rows = read.expect("it is scoped").expect("the scoped read runs");
        let mut ids: Vec<&str> = rows.iter().map(|(id, _)| id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["link-leaf", "note-commons", "note-leaf", "note-root"]);

        let version = core.version();
        let ranked = Op::Rank { query: vec![1.0] };
        let refused = run(
            &core,
            snap.clone(),
            Plan::new(vec![ranked, Op::Filter { preds: Vec::new() }]),
            "leaf",
        )
        .await
        .expect_err("an unscopable plan refuses before anything runs");
        assert!(
            format!("{refused:?}").contains("QUERY_UNSCOPABLE"),
            "the refusal carries the typed code: {refused:?}"
        );
        assert_eq!(core.version(), version, "the refusal changes nothing");
        assert_eq!(visible_notes(&core, snap, "leaf").await, want);
    }

    /// A plan with no bound node variable has nothing for the tenant predicate to
    /// bind to, so the chokepoint refuses before anything runs (the typed
    /// `QUERY_UNSCOPABLE` code of MEDULLA-IDENTITY-R610.4, bound in
    /// `medulla-server-api`'s `read_scope` tests).
    #[tokio::test]
    async fn the_served_read_chokepoint_refuses_a_plan_without_a_bound_variable() {
        let (core, snap) = tenant_graph();
        let ranked = Op::Rank { query: vec![1.0] };
        let plan = Plan::new(vec![ranked, Op::Filter { preds: Vec::new() }]);
        assert!(
            bound_variables(&plan).is_empty(),
            "a plan that opens with a transform binds no node variable"
        );
        let filter = Plan::new(vec![Op::Filter { preds: Vec::new() }]);
        assert_eq!(bound_variables(&filter), ["n"]);
        let outcome = run(&core, snap, plan, "team").await;
        assert!(
            outcome.is_err(),
            "the unscopable plan refuses before anything runs"
        );
    }
}

// MEDULLA-FEDERATED-QUERY-R040.1.7 — the served retrieval request binds the compiled
// constraints, the topic policy and the modality pair onto the `PlanCtx` `finish` sees.
#[cfg(all(test, feature = "query"))]
mod tests {
    use super::*;
    use medulla_graph_core::graph::GraphCore;
    use medulla_index_types::embedding::{EmbeddingSpaceRef, Modality, ModalityBinding};
    use medulla_index_types::retrieval_request::{ModalityPair, RetrievalRequest, TopicRequest};
    use medulla_query_types::wire::{EntityPredicate, PredLiteral, RetrievalConstraints};
    use medulla_semantic_index::semantic::SemanticStore;
    use medulla_types_contract::contract::BoundedVec;

    fn request() -> RetrievalRequest {
        let space = EmbeddingSpaceRef::pinned("model", "1", "hash", "pre", 8, true)
            .unwrap()
            .with_modalities(
                Modality::ALL
                    .iter()
                    .map(|modality| ModalityBinding {
                        modality: *modality,
                        encoder: format!("encoder-{modality:?}"),
                    })
                    .collect(),
            )
            .unwrap();
        RetrievalRequest {
            constraints: Some(RetrievalConstraints {
                graph_revision: 0,
                entity_predicates: BoundedVec::new(vec![EntityPredicate::Eq {
                    property: "kind".into(),
                    value: PredLiteral::Str("person".into()),
                }])
                .unwrap(),
                relationship_predicates: Default::default(),
            }),
            topic: Some(TopicRequest {
                top_topics: 3,
                min_weight: 0.25,
                corpus_revision: 5,
                space,
            }),
            modality: Some(ModalityPair {
                query: Modality::Text,
                target: Modality::Audio,
            }),
        }
    }

    type Bound = (
        Option<medulla_exec_incremental::exec::constraints::ConstraintSet>,
        Option<medulla_exec_incremental::exec::topic::TopicRankingPolicy>,
        Option<ModalityPair>,
    );

    fn bound_by(
        view: &medulla_graph_core::graph::GraphView,
        retrieval: Option<&RetrievalRequest>,
    ) -> Bound {
        let semantic = SemanticStore::new();
        run_unified_with(
            medulla_query_types::wire::Plan::new(Vec::new()),
            view,
            &semantic,
            ServedIndexes::default(),
            #[cfg(feature = "tsdb")]
            TsdbLegBind {
                tsdb: None,
                tsdb_tenant: None,
                tsdb_graph: None,
                staged_series: None,
            },
            retrieval,
            |_plan, ctx| {
                Ok((
                    ctx.constraints.clone(),
                    ctx.topic_policy,
                    ctx.modality_pair.clone(),
                ))
            },
        )
        .unwrap()
    }

    // spec: MEDULLA-FEDERATED-QUERY-R040.1.7
    #[test]
    fn retrieval_request_binds_plan_ctx() {
        let core = GraphCore::new();
        core.add_node(
            "ada".into(),
            rmp_serde::to_vec_named(&serde_json::json!({ "kind": "person" })).unwrap(),
        );
        core.add_node(
            "acme".into(),
            rmp_serde::to_vec_named(&serde_json::json!({ "kind": "company" })).unwrap(),
        );
        let view = core.analysis_snapshot();
        let request = request();

        let (constraints, topic, pair) = bound_by(&view, Some(&request));
        let expected = medulla_exec_incremental::exec::constraints::compile_constraints(
            &view,
            request.constraints.as_ref().unwrap(),
            None,
        )
        .unwrap();
        assert_eq!(constraints, Some(expected));
        assert_eq!(
            topic,
            Some(
                medulla_exec_incremental::exec::topic::TopicRankingPolicy::new(3, 0.25)
                    .unwrap()
                    .with_weight(
                        medulla_server_api_knob_config::knob_config::knobs().retrieval_topic_weight
                            as f32
                    )
                    .unwrap()
            )
        );
        assert_eq!(pair, request.modality);

        let (constraints, topic, pair) = bound_by(&view, None);
        assert!(constraints.is_none() && topic.is_none() && pair.is_none());
    }

    // spec: MEDULLA-FEDERATED-QUERY-R039.1.3
    #[test]
    fn modality_encoder_binds_from_the_registry_or_refuses() {
        let space = EmbeddingSpaceRef::pinned("bind-model", "r1", "hash", "pre", 4, true)
            .unwrap()
            .with_modalities(
                Modality::ALL
                    .iter()
                    .map(|modality| ModalityBinding {
                        modality: *modality,
                        encoder: format!("bind-enc-{modality:?}"),
                    })
                    .collect(),
            )
            .unwrap();
        let store = SemanticStore::new_in_space(space).unwrap();
        let view = GraphCore::new().analysis_snapshot();
        let embed = [medulla_query_types::wire::Op::RankEmbed { text: "q".into() }];
        let pair = ModalityPair {
            query: Modality::Image,
            target: Modality::Text,
        };
        // No registry entry: the request refuses before any rank.
        let ctx = medulla_exec_incremental::exec::PlanCtx::new(&view, &store);
        let refusal = bind_modality_encoders(ctx, &embed, &pair).err().unwrap();
        assert!(
            refusal.starts_with("QUERY_ENCODER_UNAVAILABLE"),
            "{refusal}"
        );
        // A plan that embeds no text needs no encoder.
        let ctx = medulla_exec_incremental::exec::PlanCtx::new(&view, &store);
        assert!(bind_modality_encoders(ctx, &[], &pair)
            .unwrap()
            .embedder
            .is_none());
        // The registered encoder for the exact space tuple is the one bound.
        medulla_plan::embed_registry::modality_encoders()
            .register(
                "bind-enc-Image",
                "bind-model",
                4,
                "r1",
                Box::new(medulla_exec::exec::HashEmbedder::new(4)),
            )
            .unwrap();
        let ctx = medulla_exec_incremental::exec::PlanCtx::new(&view, &store);
        let bound = bind_modality_encoders(ctx, &embed, &pair).unwrap();
        assert_eq!(bound.embedder.unwrap().embed("q").unwrap().len(), 4);
    }
}
