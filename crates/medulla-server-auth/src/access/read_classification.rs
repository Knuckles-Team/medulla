//! The read-method RLS coverage classification.
//!
//! Split out of `medulla_server::access` because it is one self-contained ratchet: a
//! partition of every non-mutating method into three documented buckets, plus
//! the reason each non-row-scoped entry cites. `access.rs` keeps the
//! authority types and the per-request checks; this file keeps the inventory
//! they are audited against. Both architecture gates read the module TREE, so
//! moving the inventory here changes nothing they can see.

// ── L-RLS-1 (next-level-analysis report §9 item #10): read-method RLS coverage ──

/// Every non-mutating (`mutates == false`) protocol method falls into EXACTLY
/// one documented bucket below — there is no silent fourth category. Mirrors
/// `medulla_server::mutation::tests::gateway_routed_set_matches_mutating_policy_surface`'s
/// exhaustive-partition idiom (mutation side) on the READ side.
///
/// **[`RLS_ROUTED`]** — the method's serving handler filters its `GraphView`/
/// `GraphCore` through [`GraphReadAuthority::filter_view`]/
/// [`GraphReadAuthority::project_core`] (which call
/// `crate::isolation::IsolationLayer::can_see_row`,
/// `crates/medulla-core/src/isolation.rs`) before any row reaches the caller. Every
/// entry was confirmed by reading its owning handler's actual `project_core`/
/// `filter_view` call site, not assumed from the method's name — see
/// `every_read_method_routes_through_rls_or_is_a_documented_exception`'s own
/// test module for the file:line evidence recorded per group.
///
/// **[`NON_ROW_SCOPED`]** — the method never constructs a `GraphView`/
/// `GraphCore` at all: either it is pure compute over caller-supplied data
/// with no server-held row (finance/datascience math, a sandboxed WASM UDF),
/// or it reads a DIFFERENT store whose authority is a verified tenant/actor/
/// owner/membership scope rather than per-node `_owner`/`_visibility`/
/// `_grants` — each entry names the real mechanism and why RLS's public/
/// grants sharing model does not apply to that store's data shape.
/// `TsRange`/`TsAsofJoin`/`TsWindow`/`TsGapFill`
/// (`src/server/handlers/timeseries.rs`) are the exact gap the next-level-
/// analysis report §9 item #10 named; see that file's module doc for the full
/// reasoning [`REASON_TENANT_KEY_SCOPED_SERIES`] cites.
///
/// **[`NOT_YET_AUDITED`]** — this pass did not trace the method's handler to
/// a `project_core`/`filter_view` call with enough confidence to assert
/// either of the above buckets. Deliberately distinct from both: a flagged,
/// visible TODO for a human/future pass, never a silent assumption of safety
/// in either direction.
///
/// Ratchet, mirroring the mutation-side gate: `UNDOCUMENTED` (a method whose
/// name matches none of the three lists) is the only HARD test failure below.
/// Shrinking [`NOT_YET_AUDITED`] to zero — by moving an entry into
/// `RLS_ROUTED` or `NON_ROW_SCOPED` backed by a real, cited call site — is the
/// intended burn-down, exactly like `OPEN_NOT_JUSTIFIED` on the mutation side.
///
/// **Blind spot this method-level ratchet cannot see, and where its coverage
/// continues (W1b / L-RLS-2):** `AnalyticsJob` never appears in `RLS_ROUTED`/
/// `NON_ROW_SCOPED`/`NOT_YET_AUDITED` below at all, because
/// `medulla_capabilities`'s static policy table classifies the WHOLE method
/// `mutates: true` (a conservative upper bound — one wire method carries
/// `Submit`/`Status`/`Cancel`/`Resume` `op`s of different shapes, and `Status`
/// is genuinely a read), so it never reaches this file's `!p.mutates` read
/// partition. The actual per-request row-read question for `AnalyticsJob`
/// isn't "does this method read a row" (bundled with three writes, it always
/// says yes) but "does THIS SUBMISSION's `JobKind` read a graph row
/// server-side" — a question this method-granularity table cannot express.
/// That finer axis is ratcheted separately, at job-KIND granularity, by
/// `medulla_h_jobs::jobs::reads_graph_rows_server_side` (an exhaustive, no-wildcard
/// match a new `JobKind` variant cannot silently skip) plus the architecture
/// test in `handlers::jobs_read_rls_architecture` (declared from
/// `handlers::jobs`'s own test module), which independently cross-checks that
/// classification and textually pins `handle_submit`'s fail-closed ordering.
/// Both ratchets currently agree: zero shipped read surfaces of any kind
/// bypass RLS without a documented, checked reason.
pub(super) const RLS_ROUTED: &[&str] = &[
    "BatchL2Normalize",
    "BestTrajectory",
    "BetweennessCentrality",
    // MEDULLA-DURABLE-KERNEL-R877.2: `export_bundle` reads every part of each graph from one
    // snapshot of the caller's row-projected view (`projected_snapshot`), so a hidden node
    // never enters a bundle.
    "BundleExport",
    // `graph_ops::bus::roster` reads the core `terminal::try_handle` projected
    // through `read_authority.project_core` (graph_ops/terminal.rs).
    "BusRoster",
    // MEDULLA-TYPED-PACKS-R108.17: every op runs a registered stored query through the served
    // SPARQL read, which narrows each row to the caller's read grants.
    "CatalogRead",
    // MEDULLA-DURABLE-KERNEL-R878: `streaming::try_handle` fails the whole carrier closed under
    // active RLS (a watermark reveals the rate of filtered rows) before it answers.
    "AwaitWatermark",
    "CdcRead",
    "CommunityDetectEphemeral",
    "CommunityDetection",
    // `Impact` reads the stored `Column` edges of the core `read_authority.project_core`
    // projected (MEDULLA-UNIFIED-DATA-PLANE-R763.3); the other two ops read no graph row.
    "ColumnLineage",
    // MEDULLA-UNIFIED-DATA-PLANE-R029.2: `schema_context::handle_schema_context` walks the stored
    // column edges of the core `read_authority.project_core` projected for the table's impact.
    "SchemaContext",
    // MEDULLA-CQ-XSRC-R008.4: `cross_source_question::items_of` keeps only the nodes
    // `read_authority.row_readable` admits; the authority rows are schema sources, not rows.
    "CrossSourceQuestion",
    // MEDULLA-CQ-XSRC-R011: `supply_chain_impact::impact_rows` keeps only the nodes
    // `read_authority.row_readable` admits; the authority rows are schema sources, not rows.
    "SupplyChainImpact",
    "ComputeSimilarityEdges",
    "ConnectedComponents",
    "ContextFacts",
    // MEDULLA-UNIFIED-DATA-PLANE-R701.3: `handle_standards_drift` reads the standard and
    // asset nodes of the core `read_authority.project_core` projected.
    "StandardsDrift",
    // MEDULLA-ORCH-VOCAB-R009.100: `handle_run_trace_export` walks the run-trace nodes of the
    // core `read_authority.project_core` projected.
    "RunTraceExport",
    // MEDULLA-ORCH-VOCAB-R820.1: `handle_run_metrics` reads the run-trace nodes of the core
    // `read_authority.project_core` projected.
    "RunMetrics",
    // MEDULLA-INGEST-WORKER-R003.21: `handle_node_body` reads the node of the core
    // `read_authority.project_core` projected.
    "NodeBody",
    "ReadSpan",
    // MEDULLA-INGEST-WORKER-R003.3: atoms listed from the core `read_authority` projected.
    "AtomContext",
    "ArchitectureModelExport",
    "ProcessModelExport",
    "ProcessDocumentExport",
    // MEDULLA-CQ-ORCH-R010.3: `mining::architecture::handle_architecture_view` derives the view
    // from the core `read_authority.project_core` projected.
    "ArchitectureView",
    "OpenGraphSnapshot",
    "ReadGraphChanges",
    // MEDULLA-INGEST-WORKER-R001.1008: the handler reads declaration nodes only
    // through `CoreDeclarationView`, whose `visible` closure is
    // `read_authority.row_readable` (graph_pipeline/data_prep.rs).
    "DataPrepDeclarationRead",
    // MEDULLA-INGEST-WORKER-R003.17.1: both handlers read their nodes only through
    // `read_authority.row_readable` (graph_pipeline/source_reads.rs).
    "TranscriptRead",
    "QuarantineRead",
    // MEDULLA-INGEST-WORKER-R921.7: the handler reads claims, atoms and documents only through
    // `read_authority.row_readable` (graph_pipeline/ontology_modelling.rs).
    "ExplainFact",
    "DegreeCentrality",
    "DegreeCentralityAll",
    "DiffAgainst",
    "DiscountedReturn",
    "ContextCompile",
    "RetrievalContextSearch",
    // MEDULLA-DECISION-ENGINE-R144.3: indexless reads of the caller's visible documents.
    "IndexlessRetrieve",
    "SynthesizeSearchTask",
    "RetrievalRound",
    "EncodedDocumentSearch",
    "ProjectionRead",
    "CorpusRetrieve",
    "SourceCoverage",
    "CodeContext",
    "BookmarkSemanticSearch",
    "BookmarkRelations",
    // MEDULLA-MEDIA-VOCAB-R001.103, R001.104: the handlers read the records of the core
    // `read_authority.project_core` projected.
    "CodeExplanationRead",
    "CodeExplanationNotes",
    "DesignSkillSequenceRead",
    "DesignArtifactRead",
    "CodeHealthSweep",
    // MEDULLA-FEDERATED-QUERY-R654.8: `handle_code_navigation` reads the code index of the core
    // `read_authority.project_core` projected.
    "CodeNavigation",
    "Diagnose",
    "ViewportQuery",
    "ResolveViewportSelection",
    "Discover",
    "DistributedCompute",
    "EdgeCount",
    "EmbeddingSpaceGet",
    // EH-351: searches the caller's `filter_view` view; each edge's own
    // visibility is checked inside the index walk (`can_see_node`).
    "EdgeSearch",
    "EpistemicStatus",
    "ExplainBelief",
    "ExplainEvidence",
    "ExplainPlan",
    "ExplainPolicy",
    "ExplainProvenance",
    "ExplainProvenanceByIds",
    "FinanceAccountProject",
    "FinancePerformance",
    "RegimeForecast",
    "RegimeSizingInput",
    "FinanceRecordGet",
    "FinanceReceiptList",
    "FinanceOrderLimitCheck",
    "FinanceOrderReceiptGet",
    "FindCycle",
    "FiredTriggers",
    "Fork",
    "GetBlastRadius",
    "GetContextView",
    "GetEdgeProperties",
    "GetEdgePropertiesBatch",
    "GetEdges",
    "GetEdgesPage",
    "GetMatView",
    "GetNeighbors",
    "GetNeighborhood",
    "GetNeighborsBatch",
    "GetNodeProperties",
    "GetNodePropertiesBatch",
    "GetNodes",
    "GetNodesByLabel",
    "GetPredecessors",
    "GetRdf",
    "GetShortestPath",
    "GetSubgraph",
    "GetSuccessors",
    "GraphColoring",
    "GraphLearnPredictNary",
    "HasEdge",
    "HasNode",
    "HasNodesBatch",
    "InDegree",
    // `dispatch::incident::load` keeps only incidents `can_see_node` admits.
    "IncidentEvidence",
    // `handle_incident_related_claims` reads claims from `project_core` of the
    // request graph, after `load`'s `can_see_node` incident filter.
    "IncidentRelatedClaims",
    // `dispatch_sdlc_methods::proposal_list` keeps only proposal nodes `can_see_node` admits.
    "ProposalList",
    // `dispatch_sdlc_methods::deploy_record_get` and `deploy_record_list` read only a
    // `DeployRecord` node `can_see_node` admits, of the verified tenant.
    "DeployRecordGet",
    "DeployRecordList",
    // `dispatch_sdlc_methods::approval_gate_resolve` reads only an `ApprovalRule` node
    // `can_see_node` admits, of the verified tenant.
    "ApprovalGateResolve",
    // `dispatch_sdlc_methods::goal_list` and `goal_iterations` read only an `AgentGoal` or
    // `AgentGoalIteration` node `can_see_node` admits, of the verified tenant.
    "GoalList",
    "GoalIterations",
    // `dispatch_sdlc_methods::connector_runs` reads only a `ConnectorRun` node `can_see_node`
    // admits, of the verified tenant.
    "ConnectorRuns",
    // `dispatch_sdlc_methods::connector_run_get`, `source_connection_get`, `source_connection_list`
    // and `source_mapping_get` read only a node `can_see_node` admits, of the verified tenant.
    "ConnectorRunGet",
    "SourceConnectionGet",
    "SourceConnectionList",
    "SourceMappingGet",
    // `action::handle_action_list` reads only `ActionSpec` nodes of the verified tenant (or with
    // no tenant stamp) in the graph the request gate already authorized for reading.
    "ActionList",
    // `dispatch_sdlc_methods::config_layers` reads only a node `can_see_node` admits.
    "ConfigLayers",
    // `dispatch_sdlc_methods::project_mode_get` reads only a node `can_see_node` admits.
    "ProjectModeGet",
    // `dispatch_sdlc_methods::spec_question` reads only nodes `can_see_node` admits.
    "SpecQuestion",
    // `dispatch_sdlc_methods::spec_status` reads only nodes `can_see_node` admits.
    "SpecStatus",
    "DeliveryStatus",
    "DeliveryList",
    // `dispatch_catalog_admin_methods` serves the drift reads from the nodes `can_see_node` admits.
    "SchemaDriftList",
    "SchemaDriftGet",
    // `dispatch_sdlc_methods::lifecycle_trace` reads only nodes `can_see_node` admits.
    "LifecycleTrace",
    // `dispatch_sdlc_methods::get_defect` reads only a node `can_see_node` admits.
    "GetDefect",
    "KnowledgeStream",
    "ListGraphs",
    // `graph_ops::memory_snapshot::{list, read}` read the projected core of
    // `terminal::try_handle`, like `BusRoster`.
    "ArgumentMapEvaluate",
    "ArgumentMapGet",
    "ListMemorySnapshots",
    "ListRegisteredServers",
    "ListTriggers",
    "LiveArtifactGet",
    // MEDULLA-FEDERATED-QUERY-R708.12: both read the stored-query head and version nodes of the
    // core `read_authority.project_core` projected, then keep what the reader may call.
    "StoredQueryGet",
    "StoredQueryList",
    "MatchOntologyTerms",
    "MaterializationStatus",
    // MEDULLA-DECISION-ENGINE-R651.3: both read the memory nodes of the core
    // `read_authority.project_core` projected, then keep the verified tenant's.
    "MemoryExport",
    "MemoryRecall",
    // MEDULLA-MEDIA-VOCAB-R001.101.7: both read the transcript head, revision and summary
    // rows through `read_authority.row_readable`, so a row the reader cannot see reads as absent.
    "MeetingTranscriptRead",
    "MeetingSummaryGet",
    "MineClassifyFit",
    // MEDULLA-DECISION-ENGINE-R655.4: reads participants, claims' sessions and card nodes of the
    // projected core, then keeps the verified tenant's.
    "ParticipantRead",
    "ProcessConformance",
    "MineTopology",
    // t1-grounding-0802 follow-up audit: `medulla_h_graph::pipeline::try_handle` (module doc,
    // `src/server/handlers/pipeline.rs`) receives the SAME `core.clone()` the mining/
    // graphlearn handlers ahead of it in dispatch.rs's `'dispatch` block do -- the
    // already-`project_core`-projected core built once at the top of
    // `graph_ops::try_handle`. `Evaluate`/`Compare`'s feature-extraction steps read
    // the live subgraph through that core; `Train`/`Serve`/`Predict` are separately
    // GATEWAY_ROUTED writes.
    "MiningPipelineCompare",
    "MiningPipelineEvaluate",
    "MinimumSpanningTree",
    "NlQuery",
    "NlQueryExplain",
    "NlQueryPlan",
    "NodeCount",
    "NodeCountBySource",
    "NodeIds",
    "ObserveScreen",
    "OutDegree",
    "OwlExplain",
    "OwlReason",
    "OwlReasonDistributed",
    "PageRank",
    "ParseFile",
    "ParseFiles",
    "PersonalizedPageRank",
    "PlanMatViewGet",
    "RankByProvenance",
    "ReadContinuousQuery",
    "ReadMemorySnapshot",
    "ResolveCandidates",
    "ResolveConflict",
    "RunRules",
    "SceneChildren",
    "SelectWebPages",
    "SemanticSearch",
    "ShaclValidate",
    "ShexValidate",
    "Sparql",
    "SparqlVirtual",
    "StaleMaterializations",
    "StreamCommittedOffset",
    "StreamRead",
    "StronglyConnectedComponents",
    "SummariesAtLevel",
    "SummaryChildren",
    "ToMsgpack",
    "TopologicalSort",
    "TxnUnifiedQuery",
    "TxnUql",
    "UnifiedQuery",
    "UnionGetNeighbors",
    "UnionGetNodeProperties",
    "UnionGetNodesByLabel",
    "Uql",
    "Vf2SubgraphMatch",
    "WalletKeyTrustGet",
    "Watch",
    "WhatChanged",
    "WorldTransform",
];

pub(super) const REASON_SERVER_LIFECYCLE: &str =
    "server-lifecycle / liveness methods touch no tenant-owned row";
pub(super) const REASON_AUDIT_CHAIN_ADMIN_GATED: &str =
    "AuditVerify/AuditReadEvent/AuditProveInclusion walk the hash-chained audit log under security:audit and graph ACL; audit events are control records, not graph rows";
// BUG A1 (2026-08-12): GetLedger was previously (wrongly) RLS_ROUTED. Its handler
// (`medulla_h_graph::graph_ops::try_handle`, `Method::GetLedger` arm) reads the mutation
// ledger off `raw_core` (captured before `read_authority.project_core` shadows
// `core`), the SAME raw-core pattern `raw_ledger_len` uses just above in that file
// for `Metrics.total_mutations` -- the ledger is process-observability (an
// audit/debug trail of every committed mutation string), never row-visible node/edge
// data, so RLS's per-row `_owner`/`_visibility`/`_grants` model does not apply to it
// at all. It is instead authorized by its own dedicated `admin:ledger` RBAC action
// (`medulla_capabilities::policy`), enforced in `dispatch.rs` (`verified_context.
// allows_method`) BEFORE any handler runs -- routing it through row-level
// `project_core` as well was a redundant SECOND gate that, instead of narrowing
// visibility, silently destroyed the data: `project_core`'s detached copy is built
// via `add_node_no_ledger`/`add_edge_no_ledger` and therefore never carries a ledger
// at all (see `build_projection`'s own doc), so GetLedger returned `[]` on every
// request in the default (`security`-compiled) build regardless of how many
// mutations had committed.
pub(super) const REASON_LEDGER_ADMIN_OBSERVABILITY: &str =
    "src/server/handlers/graph_ops.rs's GetLedger arm reads raw_core.get_ledger() (captured before project_core shadows core, same pattern as raw_ledger_len for Metrics.total_mutations) -- the mutation ledger is process-observability, not row-visible data, and is gated by its own admin:ledger RBAC authz_action (medulla_capabilities::policy) enforced in dispatch.rs before any handler runs, not by per-row RLS";
pub(super) const REASON_RESIDENCY_CACHE_CONTROL: &str =
    "EvictLRU (medulla_server_graph graph_dispatch.rs evict_graph, MEDULLA-DURABLE-KERNEL-R086.2) takes a graph the durable tier confirms out of memory whole and answers only the evicted count -- it returns no row, so there is nothing for RLS to filter; it is gated by its own node:admin authz_action enforced before any handler runs";
pub(super) const REASON_VERIFIED_TENANT_CLAIM: &str =
    "dispatch.rs compares the request's tenant against verified_context.claims().tenant before serving it (GetChangeEnvelope/GetContentVersion/GetChangeCursor) -- an explicit verified-tenant-claim check, not a graph row";
pub(super) const REASON_NATIVE_CAPACITY_TENANT_GATED: &str =
    "CapacityStatus/ReconcileCapacity page native capacity CELLS and LEASES out of redb (redb_store::capacity_lease::read) -- control-plane rows keyed by (graph, cell/lease id), never a GraphView node/edge row, so there is no row for RLS to filter. dispatch.rs compares the request's tenant against verified_context.tenant() and requires kg:admin or capacity:read:aggregate to cross it, on top of the capacity:read method gate in allows_method";
pub(super) const REASON_CLUSTER_ADMIN_GATED: &str =
    "cluster-wide / control-plane methods gated by the kg:admin capability (IsolationLayer::require_admin_capability) -- span the whole registry/cluster, not one resolved graph's rows, mirroring mutation.rs's own NON_GATEWAY_COORDINATED classification of the equivalent admin writes";
pub(super) const REASON_CHANNEL_MEMBERSHIP: &str =
    "dispatch.rs checks ServerState::channels.authorize_member(channel_id, tenant_scope, agent_id) before returning channel messages/roster -- channel membership is the authority, not graph row visibility";
pub(super) const REASON_PURE_COMPUTE: &str =
    "pure compute over caller-supplied arrays/parameters (finance/datascience primitives) -- no server-held graph row is read";
pub(super) const REASON_ASR_PURE_COMPUTE: &str =
    "src/server/handlers/asr.rs::handle/transcribe_file only verifies a caller-resolved model artifact and transcribes caller-supplied audio -- it never reads GraphCore or a tenant-owned row, so cross-tenant row RLS is not applicable";
pub(super) const REASON_QUANTUM_PURE_COMPUTE: &str =
    "src/server/handlers/quantum.rs::handle builds and executes a bounded circuit from caller-supplied candidates/programs -- it never reads GraphCore or a tenant-owned row, so ranking is not a graph-row read and cannot bypass RLS";
pub(super) const REASON_VIZ_CARRIER_SCOPED: &str =
    "src/server/handlers/viz.rs never reads GraphCore: its persistent ColumnStore/provenance side-store is an owner-scoped non-row surface, and verified CarrierAuthority namespaces dataset handles plus result references before lookup, cache, ingestion, or shaping";
pub(super) const REASON_SANDBOXED_UDF: &str =
    "wasm_udf.rs's RunUdf executes a sandboxed WASM module over an opaque caller-supplied byte payload only -- no graph state is read";
pub(super) const REASON_TENANT_KEY_SCOPED_SERIES: &str =
    "src/server/handlers/timeseries.rs::scoped_key derives the SeriesKey from CarrierAuthority (verified tenant+actor) -- a series is namespaced under the CALLING actor's own scope, so cross-actor addressing is structurally impossible (never constructs a GraphView). Stronger than default-deny in one respect (no address collision possible at all), but does not support _visibility:public/_grants sharing -- the exact gap the next-level-analysis report section 9 item #10 named; see that file's module doc for the full reasoning";
pub(super) const REASON_BLOB_OWNER_SCOPED: &str =
    "src/server/handlers/blob.rs checks authority.owner_scope() against the stored manifest/cursor owner_scope on every fetch (ensure_blob_owner/authorize_fetch); content is addressed by digest, not by a graph row";
pub(super) const REASON_TENANT_KEY_SCOPED_KV: &str =
    "src/server/kv.rs namespaces every key via CarrierAuthority::namespace(\"kv-namespace\", ...) -- the identical tenant+actor-scoped-key pattern as timeseries; never constructs a GraphView";
pub(super) const REASON_BRANCH_CHAIN_TENANT_SCOPED: &str =
    "crates/medulla-h-graph/src/graph_ops/branch/time_travel.rs reads the branch commit chain from the branch registry after `resolve_target`, which refuses any branch whose tenant is not the verified tenant (BRANCH_TENANT_DENIED); the door of the graph right has asked the read right to the graph before (MEDULLA-IDENTITY-R779.3), and the answer is folded from that chain's recorded mutations";
pub(super) const REASON_ADMIN_ONLY_CEP: &str =
    "src/server/cep.rs gates CEP subscription management, including polling one, behind CarrierAuthority::require_admin -- stricter than row RLS, not row-scoped at all";
// L-RLS-1 follow-up audit (CONCEPT:EPI-P3-3/P3-6): the 5 formerly-`NOT_YET_AUDITED` epistemic
// read methods were traced to their handlers in `src/server/handlers/query.rs`. Two
// (`ResolveConflict`/`ExplainEvidence`) DO build a `BeliefGraph` off `core.analysis_snapshot()`
// and are now `RLS_ROUTED` above (their handler arms were fixed to `rls.filter_view` the
// snapshot first -- see those arms' own doc comments). `RankByProvenance` joined them once it read learned source reliability (priors come from a graph snapshot, `rls.filter_view`ed first). The other two below never touch
// `core`/`state`/`GraphView` at all.
pub(super) const REASON_EPISTEMIC_CAUSAL_PURE_COMPUTE: &str =
    "src/server/handlers/query.rs's causal_estimate_wire/causal_counterfactual_wire (Method::CausalEstimate/CausalCounterfactual) build an ephemeral medulla_epistemic::CausalGraph purely from the REQUEST's own variables/do_values/actual fields -- these two handler arms never call core.analysis_snapshot() or reference state/core/GraphView at all (confirmed by reading each arm and its wire fn body), so there is no tenant-owned graph row in play to RLS-scope; the same posture as REASON_PURE_COMPUTE's finance/datascience primitives, just epistemic-causal's own request-scoped SCM inputs instead";
// MEDULLA-LEAN-JUSTIFICATION-R002/R003: JustifyClaim joins the pure-compute
// bucket, traced to its handler arm.
pub(super) const REASON_LEAN_JUSTIFICATION_PURE_COMPUTE: &str =
    "crates/medulla-h-sparql/src/rdf/justification.rs's handle_justify_claim (Method::JustifyClaim) dispatches only the REQUEST's own claim_id/content fields through medulla_prover::dispatch to the out-of-band prover backend and reads exactly one scalar from the engine -- GraphCore::version(), the OCC write-version the read paths already bind scopes to (uql_statement.rs, dispatch.rs) -- as the proof's serving generation; it never calls core.analysis_snapshot(), never constructs a GraphView and reads no node/edge rows, so there is no tenant-owned row in play to RLS-scope (confirmed by reading the arm and the handler body)";
// t1-grounding-0802 follow-up audit: `ClusterMembers` was added (ADR-1/W1.1
// engine-authoritative cluster-topology discovery) without a classification here.
// Auth-unification wave 1 (Workstream C): `GetIdentity` is the identity READ-BACK that
// closes `RegisterIdentity`'s blind-upsert gap -- `RegisterIdentity` REPLACES a principal's
// whole role set, so a merge-before-register caller must be able to read the current set
// first (the production graph-os scheduler logged `existing_roles is unknown (None)` at every
// boot precisely because no such RPC existed).
pub(super) const REASON_IDENTITY_STORE_ADMIN_GATED: &str =
    "src/server/dispatch.rs's GetIdentity arm answers from IsolationLayer::get_identity -- a point read of the in-memory RBAC identity map (`agents: HashMap<String, AgentIdentity>`, crates/medulla-core/src/isolation.rs), the SAME store RegisterIdentity writes and RbacAdmin governs. It is control-plane principal metadata (agent_id/role/teams/roles), not one resolved graph's rows: it never constructs a GraphView/GraphCore and never calls project_core/filter_view, so there is no per-node `_owner`/`_visibility`/`_grants` for RLS to filter on. Authority is the same `security:admin` authz_action the rest of the Zero-Trust Consensus family carries (crates/medulla-capabilities/src/lib.rs), so it grants no visibility to any caller who could not already call RegisterIdentity/RbacAdmin against that identical store";
pub(super) const REASON_OWNERSHIP_PLAN_ADMIN_GATED: &str =
    "GraphOwnershipPlan answers from the durable write ledger and creator of one graph's shard file (crates/medulla-store/src/redb_store/write_ledger.rs) and the identity store's ownership records, never from node or edge rows: it reads per-principal write counts, not graph content, so there is no per-node RLS to filter on; authority is the exact identity:admin scope";
pub(super) const REASON_DELEGATION_RECORD_TENANT_SCOPED: &str =
    "GetDelegationRecord answers from the engine identity store's delegation table (crates/medulla-identity-core-types-store/src/store/delegation.rs), a point read keyed by WorkItem id under the verified request tenant: another tenant's record resolves as absent. It is control-plane identity metadata, not one resolved graph's rows, so there is no per-node RLS to filter on; authority is the exact identity:read scope";
pub(super) const REASON_OBSERVER_LOG_TENANT_SCOPED: &str = "ObserverList answers from the verified tenant's own observer log (crates/medulla-store/src/redb_store/observer_log.rs), a redb table keyed by the tenant's log scope that no other tenant's verified context can name, never from node or edge rows: there is no per-node RLS to filter on; authority is the verified tenant plus the exact events:read scope";
pub(super) const REASON_TELEMETRY_TENANT_SCOPED: &str =
    "GetTelemetrySnapshot reads the in-process observability series store (crates/medulla-server-obs/src/obs/telemetry_snapshot.rs), never a GraphView/GraphCore: it keeps only series whose `medulla_tenant` label equals the verified request tenant and refuses a tenant argument that differs, so authority is the verified tenant plus the exact telemetry:read scope rather than per-node _owner/_visibility/_grants";
pub(super) const REASON_IDENTITY_ACCESS_CHECK: &str =
    "src/server/dispatch/router/identity_access.rs's CheckAccess arm answers IsolationLayer::check_access (the same decision check_graph_access applies to a principal's own requests) for one named principal on the REQUEST graph, after first requiring the CALLER's own Read access to that graph. It returns one boolean, never a GraphView row, identity or policy, so there is nothing for RLS to filter; its own authz_action is security:check (not security:admin), which reveals no more than whether that principal's request would be admitted";
pub(super) const REASON_RESOURCE_ACCESS_CHECK: &str =
    "CheckResourceAccess answers from the resource grant ledger of the RBAC policy image (crates/medulla-identity-types/src/resource_grant.rs) for one named agent, resource, protocol and operation. It is control-plane policy metadata, not one resolved graph's rows: it never constructs a GraphView/GraphCore, so there is no per-node RLS to filter on. It returns one decision (allow, grant id, scope ceiling, expiry, revision or a refusal reason), never the ledger, and its authz_action is security:check, the same as CheckAccess; a request for another tenant is refused at the door";
pub(super) const REASON_CLUSTER_TOPOLOGY_READ: &str =
    "src/server/handlers/topology.rs::handle_cluster_members answers from the durable NodeInfoStore + live MultiRaft membership (self-reported node/raft-group topology) -- not one resolved graph's rows, never touches core/GraphView/project_core. Gated by its own authz_action `cluster:topology-read` (crates/medulla-capabilities/src/lib.rs), deliberately NOT kg:admin (REASON_CLUSTER_ADMIN_GATED) so ordinary service roles can re-resolve after a failover -- a distinct, weaker gate than the admin-only cluster methods above, so it gets its own reason rather than being folded into theirs";
// BUG-044-class facade audit (push/medulla-merge-artifacts): `QueryWorkItemReservation`/
// `ResourceReservationStatus` route in `dispatch.rs` (the `is_resource_reservation_query_method`
// guard, just above the WorkItem claim-capability block) straight to
// `PersistenceBackend::read_resource_reservation`/`read_resource_reservation_status` against the
// dedicated native reservation ledger -- never a `GraphView`/`core.analysis_snapshot()`. Under
// placement it is served only by the current group leader (the SAME `routed_raft`/linearizable
// read-barrier gate `REASON_CLUSTER_TOPOLOGY_READ`'s neighbor uses); `ResourceReservationStatus`
// additionally redacts aggregate host totals unless the caller holds `resource:read:aggregate`/
// `kg:admin` (see `redact_resource_status_result`) -- native reservation-scoped authority, not
// per-row RLS.
pub(super) const REASON_NATIVE_RESERVATION_READ: &str =
    "dispatch.rs's is_resource_reservation_query_method guard routes QueryWorkItemReservation/ResourceReservationStatus directly to PersistenceBackend::read_resource_reservation/read_resource_reservation_status against the dedicated native reservation ledger (redb_store.rs), gated by the current placement leader + linearizable read barrier under raft -- never a GraphView/core.analysis_snapshot() row read; ResourceReservationStatus additionally redacts aggregate totals unless the caller holds resource:read:aggregate/kg:admin";
// `VerifyWorkItemClaimCapability` shares `MintWorkItemClaimCapability`'s dedicated block in
// dispatch.rs ("Native WorkItem claim capabilities use a dedicated private ledger and never
// enter MutationBatch/result/outbox/CDC projections"): it reads
// `redb_store::work_item_capability::verify_work_item_claim_capability` keyed by an
// `AuthenticatedAuthority` built from the verified request context (tenant/principal/session),
// never a `GraphView`.
pub(super) const REASON_NATIVE_CAPABILITY_LEDGER: &str =
    "dispatch.rs's dedicated WorkItem-claim-capability block routes VerifyWorkItemClaimCapability to redb_store::work_item_capability::verify_work_item_claim_capability against its own private ledger, keyed by an AuthenticatedAuthority derived from the verified request context -- never enters MutationBatch/result/outbox/CDC projections or a GraphView, same posture as MintWorkItemClaimCapability's write-side native ledger";
// RMDD-28 dispatch wiring (fix/medulla-devlane-dispatch): `DevelopmentLaneStatus`/
// `QueryDevelopmentLane` now route through `medulla_h_jobs_executor_quality::development_lane::try_handle` to
// `PersistenceBackend::read_development_lane[_status]`, which call
// `redb_store::development_lane::read_development_lane[_status]` directly against the native
// `development_lane_*` redb tables -- never a `GraphView`/`core.analysis_snapshot()`. Gated by
// the current placement leader under raft, same posture as `REASON_NATIVE_RESERVATION_READ`.
// The kernel's own `public_hold` projection (not a dispatch-layer redaction step) already
// redacts `worktree_locator`/`host_ref`/`host_target_alias` on every row returned, so no
// additional per-caller redaction is needed here the way `ResourceReservationStatus` needs one.
pub(super) const REASON_NATIVE_DEVELOPMENT_LANE_READ: &str =
    "medulla_h_jobs_executor_quality::development_lane::try_handle routes DevelopmentLaneStatus/QueryDevelopmentLane directly to PersistenceBackend::read_development_lane/read_development_lane_status, which call redb_store::development_lane::read_development_lane/read_development_lane_status against the native development_lane_* redb tables (redb_store/development_lane.rs), gated by the current placement leader under raft -- never a GraphView/core.analysis_snapshot() row read; the kernel's own public_hold projection already redacts worktree_locator/host_ref/host_target_alias on every row, so no dispatch-layer redaction is needed";

// RF-ADR-010 A1: an assembly reads ONE tenant-bound agent_library.redb snapshot
// through the same tenant-scoped accessors the four agent layers use. The
// candidate set is a component catalog, not graph rows, so there is no
// `GraphView` to filter -- the tenant binding IS the scope, exactly as it is
// for `AgentComponent.Search`, whose result set this read is drawn from.
pub(super) const REASON_AGENT_LIBRARY_TENANT_SNAPSHOT: &str =
    "AgentAssemble reads one tenant-bound agent_library.redb snapshot through the same tenant-scoped component accessors AgentComponent.Search uses -- a component catalog, never a GraphView/core.analysis_snapshot() row read, so the tenant binding is the whole scope";
// The solver is a pure function of its request: it opens no store, reads no
// clock and returns a certificate a caller can re-verify without the engine.
// There is no row for RLS to scope.
pub(super) const REASON_SOLVE_PURE_COMPUTE: &str =
    "Solve is a pure function of the model in its request: no store is opened, no clock is read, and the certificate it returns is independently verifiable -- there is no row to scope";
// X9 / MEDULLA-TYPED-PACKS-R813: the schema-source list and one source's documents are the
// request graph's own schema, an ordinary ontology read (`owl:read`) so a served read operation
// can serve them. Both read through the one disclosed-source accessor
// (`schema_read::disclosed_sources`), so neither can show a source the other would not, and
// neither constructs a GraphView or row. The writes stay `GraphSchema` behind `security:admin`.
pub(super) const REASON_GRAPH_SCHEMA_CONTROL_STATE: &str =
    "GraphSchemaList and GraphSchemaGet read the request graph's own attached schema sources (keys, origins, digests and stored documents) through the one disclosed-source accessor behind owl:read, never a GraphView/core.analysis_snapshot() row read; the writes stay GraphSchema behind security:admin and the RBAC admin capability";
// MEDULLA-UNIFIED-DATA-PLANE-R794.1: the ICV violation log is the graph's own policy audit trail
// (focus node, shape and message of each violation a `record` graph accepted), written by the
// integrity guard and read behind `graph:read`; it is never a GraphView/core.analysis_snapshot()
// row read.
pub(super) const REASON_ICV_VIOLATION_LOG: &str =
    "IcvViolations reads the request graph's violation log, the policy audit trail the integrity guard wrote in record mode, behind graph:read, never a GraphView/core.analysis_snapshot() row read";
// EH-389: the class/property vocabulary the composed schema declares -- the
// ontology's own terms and the key of the source declaring each, never graph
// rows and never the source documents. Gated like every ontology read
// (`owl:read`); the request graph's read authority is the whole scope.
pub(super) const REASON_GRAPH_SCHEMA_VOCABULARY: &str =
    "GraphSchemaClasses reads the declared class/property IRIs of the request graph's composed schema and the key of the source declaring each -- schema vocabulary behind owl:read, never a GraphView/core.analysis_snapshot() row read and never a source document";
// `OntologyInspect` parses caller-supplied documents or the request graph's
// composed GraphSchema source documents -- schema, not data. Its `validation:read`
// scope is the one `ShaclValidate` already needs to apply those same composed
// shapes; no GraphView or row is ever constructed.
pub(super) const REASON_ONTOLOGY_SCHEMA_DOCUMENTS: &str =
    "OntologyInspect parses caller-supplied Turtle or the request graph's composed GraphSchema source documents behind validation:read (the scope ShaclValidate needs to apply the same composed shapes) -- schema documents, never a GraphView/core.analysis_snapshot() row read";
// MEDULLA-INGEST-WORKER-R913.1: the slice reads the request graph's admitted ontology documents
// and scores their classes against the caller's text; the graph's rows are never read.
pub(super) const REASON_ONTOLOGY_SLICE: &str =
    "OntologySlice scores the classes of the request graph's admitted ontology documents against the caller-supplied unit text behind source:read -- schema vocabulary, never a GraphView/core.analysis_snapshot() row read";
// `OntologyCanonicalHash` canonicalizes and hashes the caller-supplied Turtle
// payload alone: no graph, schema source or row is read.
pub(super) const REASON_ONTOLOGY_CANONICAL_HASH: &str =
    "OntologyCanonicalHash parses, canonicalizes and hashes the caller-supplied Turtle payload behind validation:read -- no graph is opened, never a GraphView/core.analysis_snapshot() row read";
// RF-ADR-009: status reads one source-partition marker keyed by the verified
// tenant, graph, connector and stream. The marker is ingestion control state,
// not a caller-visible graph row; its `source:ingest` capability and verified
// tenant binding are the complete read scope.
pub(super) const REASON_SOURCE_INGESTION_MARKER: &str =
    "SourceIngestStatus reads one durable source-partition marker keyed by verified tenant, request graph, connector and stream behind source:ingest -- ingestion control state, never a GraphView/core.analysis_snapshot() row read";
// MEDULLA-CONTRACT-R054: `DescribeContract` serves the engine's own contract --
// one bounded page of method descriptors, the scope registry on the first page
// and the contract catalog digest on every page -- from the static
// `medulla_capabilities` catalog; no durable substrates are read, so it serves
// in every build, including non-`redb`.
pub(super) const REASON_CONTRACT_CATALOG_METADATA: &str =
    "DescribeContract answers from the static medulla_capabilities catalog (medulla_h_admin_content::admin::describe_contract, routed by the control-plane admin arm in dispatch/router/control_plane.rs): one bounded page of method descriptors, the scope registry on the first page and the contract catalog digest on every page -- no durable substrates are read and no GraphView/core.analysis_snapshot() is ever constructed, so there is no row for RLS to filter; gated by the contract:read scope";

// MEDULLA-OBSERVE-R006.1: `Introspect` reads the process's own runtime registries (tasks,
// per-graph readiness and the sections that follow); the rows describe the engine, not
// graph content, and carry no payload and no token, so there is no row for RLS to filter.
pub(super) const REASON_RUNTIME_INTROSPECTION: &str =
    "Introspect answers from the process-wide runtime registries of medulla_observe (medulla_h_admin_content::admin::introspect, routed by the control-plane admin arm in dispatch/router/control_plane.rs): rows describe the engine's own tasks, readiness and runtime, carry no payload and no token, and no GraphView/core.analysis_snapshot() is ever constructed, so there is no row for RLS to filter; gated by the observe:read scope";

// MEDULLA-OBSERVE-R010.1: `Profile` samples the process's own threads or snapshots the same
// runtime registries as `Introspect`; frames and rows describe the engine, never graph content.
pub(super) const REASON_RUNTIME_PROFILE: &str =
    "Profile answers from the process itself (medulla_h_admin_content::admin::profile, routed by the control-plane admin arm in dispatch/router/control_plane.rs): folded stacks of the engine's own threads, or a snapshot of the runtime registries; it holds no graph content and no token, so there is no row for RLS to filter.";

// RF-ADR-010 DL-4: `Decide` reads its candidates from ONE tenant-bound
// agent_library.redb snapshot through `AgentComponent.Search`'s accessor, and
// its pinned feature schema, head and policy bodies from the same owner. The
// graph arm of `CandidateSource` is REFUSED before any graph is opened
// (`CANDIDATE_PLAN_REFUSED`) until graph-sourced records land; that package
// moves this entry to `RLS_ROUTED` with a structural pin.
pub(super) const REASON_DECIDE_LIBRARY_SNAPSHOT: &str =
    "Decide reads its candidates and pinned catalog bodies from one tenant-bound agent_library.redb snapshot through AgentComponent.Search's accessor and refuses graph-sourced candidates before opening any graph -- never a GraphView/core.analysis_snapshot() row read";

// EH-219: `GetWorkItem`/`ListWorkItems` route through `native_routes::route_work_item_reads`
// (placement leader + read barrier under raft) to `handlers::work_item_read`, which refuses any
// request tenant other than the VERIFIED carrier tenant and then reads the redb authority's
// node rows through `redb_store::work_item::{read_work_item, list_work_items}` -- never a
// `GraphView`/`core.analysis_snapshot()`. A WorkItem row is control-plane state whose scope is
// its `tenant` field, not per-node `_owner`/`_visibility`/`_grants`; the projection returns only
// the caller view (no lease owner/epoch/fencing token).
// MEDULLA-DURABLE-KERNEL-R077: the shard-writer width is a process configuration
// count (the durable backend's shard count), never a graph row.
pub(super) const REASON_SHARD_WRITER_WIDTH_CONFIG: &str =
    "native_routes::route_work_item_reads routes GetShardWriterWidth to handlers::worker_admission, which refuses any request tenant other than the verified carrier tenant and returns only the redb backend's configured shard count -- process configuration, never a GraphView/core.analysis_snapshot() row read; gated by scheduler:read in allows_method";
// MEDULLA-DURABLE-KERNEL-R076.2: the scheduler policy is process configuration.
pub(super) const REASON_SCHEDULER_CONFIG: &str =
    "control_plane::dispatch_scheduler_config_arm routes GetSchedulerConfig to handlers::scheduler_config, which returns only the stored or knob-derived scheduler policy -- process configuration, never a GraphView/core.analysis_snapshot() row read; gated by scheduler:admin in allows_method";
// MEDULLA-INGEST-WORKER-R001.11: the ingest queue depth is the verified tenant's own queue load.
pub(super) const REASON_INGEST_QUEUE_DEPTH: &str =
    "source_ingest::ingest_queue_depth reads the verified tenant's queued and running task counts and oldest enqueue time of the reserved ingest queues from the jobs seam -- queue load of the caller's own tenant, never a GraphView/core.analysis_snapshot() row read; gated by task:enqueue in allows_method";
// MEDULLA-INGEST-WORKER-R605.5: a drain's status is the verified tenant's own drain record.
pub(super) const REASON_SOURCE_DRAIN_STATUS: &str =
    "source_ingest::source_drain_status reads the one source_drain:<id> node of the verified tenant through the graph client under the caller's own graph read authority -- the drain record of the caller's own tenant, never a GraphView/core.analysis_snapshot() row read; gated by task:enqueue in allows_method";
// MEDULLA-REPO-INGEST-R002.651.3: the dead-letter list is the verified tenant's own parked tasks.
pub(super) const REASON_DEAD_LETTER_LIST: &str =
    "control_plane::dispatch_task_queue_arm routes DeadLetterList to medulla_h_jobs_executor_quality::task_queue, which lists only the dead-letter rows whose failed task row names the verified tenant -- queue state of the caller's own tenant, never a GraphView/core.analysis_snapshot() row read; gated by task:work in allows_method";
// MEDULLA-DURABLE-KERNEL-R101.5: the recorded downtime selections are engine-owned commons facts.
// MEDULLA-DURABLE-KERNEL-R074.2: the worker registry is in-memory process state.
pub(super) const REASON_WORKER_REGISTRY: &str =
    "control_plane::dispatch_worker_registry_arm routes WorkerRegister/WorkerHeartbeat/AdmitWorkerTask to handlers::worker_registry, which touches only the in-memory worker registry of this process (worker id, capacity facts and lease deadline, owned by the verified principal) and the job-store lane counts of the verified tenant -- process state, never a GraphView/core.analysis_snapshot() row read; gated by worker:register in allows_method";
pub(super) const REASON_DOWNTIME_SELECTIONS: &str =
    "control_plane::dispatch_scheduler_config_arm routes DowntimeSelections to handlers::scheduler_config, which pages the engine-owned dw:Selection facts of the commons graph (job type IRIs, intent names, skip reasons and job ids written by the downtime tick, no tenant row; a row that names an owner is none of them and is left out) -- scheduler records, never a tenant GraphView row read; gated by jobs:read in allows_method";
pub(super) const REASON_NATIVE_WORK_ITEM_TENANT_READ: &str =
    "native_routes::route_work_item_reads routes GetWorkItem/ListWorkItems/GetWorkItemOutcome/GetControlLease/ListControlLeases/GapGet/GapList (placement leader + read barrier under raft) to handlers::work_item_read, which refuses any request tenant other than the verified carrier tenant, then reads redb node rows via redb_store::work_item::{read_work_item, list_work_items, read_work_item_outcome, read_control_lease, list_control_leases, read_gap, list_gaps} and projects only rows whose `tenant` equals it -- never a GraphView/core.analysis_snapshot() row read; lease owner/epoch/fencing token are never projected";

// RF-ADR-010 DL-5: `DecisionLog.get`/`aggregate` read committed decision
// records and their evaluations from the agent_library.redb control owner,
// never graph rows. Each record carries its own visibility: tenant-wide for a
// library-sourced record (its inputs are tenant-wide), the committing
// principal only for a graph-sourced one; every read filters by it before a
// record, a count or a pooled rate is formed.
pub(super) const REASON_DECISION_LOG_VISIBILITY: &str =
    "DecisionLog reads committed decision records and evaluations from the tenant-bound agent_library.redb control owner, filtered by each record's own visibility (tenant for library-sourced, committing principal for graph-sourced) before any record or aggregate is formed -- never a GraphView/core.analysis_snapshot() row read";
// MEDULLA-DECISION-ENGINE-R652.5: `Claims.Get` reads one claim or one sealed artifact from the
// tenant-keyed statechart store; the instance id derives from the verified tenant, so another
// tenant's id never resolves.
pub(super) const REASON_LOOPS_TENANT_STATE: &str =
    "Loops.Get reads one loop with its lease epochs, transitions, offer inputs, mined support and ratchet comparison from the statecharts.redb instance keyed by the verified request tenant and the caller's id (another tenant derives another key and gets LOOP_NOT_FOUND), behind agent:loop-read -- never a GraphView/core.analysis_snapshot() row read";
pub(super) const REASON_FEATURE_LEDGER_TENANT_STATE: &str =
    "FeatureLedger.Get reads the entries of the verified request tenant's ledger from the statecharts.redb instance keyed by that tenant alone (another tenant derives another key and finds none of these entries), behind agent:feature-ledger-read -- never a GraphView/core.analysis_snapshot() row read";
pub(super) const REASON_CLAIMS_TENANT_STATE: &str =
    "Claims.Get reads one claim or one sealed research artifact, and Claims.ProvenClaims lists the claims holding a machine-checked receipt, from the statecharts.redb instances keyed by the verified request tenant and the caller's id (another tenant derives another key and gets CLAIM_NOT_FOUND, or is never listed), behind agent:claim-read -- never a GraphView/core.analysis_snapshot() row read";
// EH-400: `FreshnessFeed` returns change METADATA, not rows: invalidation events are (version,
// class names, edge-type names) straight from the dependency clock; the volatility policy is
// annotations on schema classes (visible to every reader of the graph, see `RLS_SCHEMA_KEY`);
// and foreign-source watermark nodes -- the only instance rows it reads -- are filtered through
// the caller's `IsolationLayer::can_see_row` before they are reported.
pub(super) const REASON_FRESHNESS_METADATA: &str =
    "medulla_h_query_read::query::freshness_feed reads the DepClock invalidation log (versions + class/edge-type names, no row ids or content) and schema-class volatility annotations; the only instance rows it reports, ForeignSourceWatermark nodes, pass IsolationLayer::can_see_row for the caller first";

// EH-572: `QueryForeignColumns` resolves a named source from the caller's OWN owner-scoped
// (tenant+principal) ForeignSourceCatalog and fetches rows from the external source; it never
// constructs a GraphView/GraphCore, and foreign rows are not local graph rows. Gated on kg:read.
pub(super) const REASON_FOREIGN_SOURCE_OWNER_SCOPED: &str =
    "QueryForeignColumns resolves a named source from the caller's own owner-scoped (verified tenant+principal) ForeignSourceCatalog behind kg:read and returns rows fetched from that external source -- never a GraphView/core.analysis_snapshot() row read";

// `ForeignRead{Open,Chunk,Complete,Abort}` (handlers::federation) are gated on kg:read and run
// against the caller's own owner-scoped approved-source catalog and foreign-read sessions; they
// never construct a GraphView/GraphCore, and foreign rows are not local graph rows.
pub(super) const REASON_FOREIGN_READ_SESSION_OWNER_SCOPED: &str =
    "ForeignRead{Open,Chunk,Complete,Abort} resolve an approved source and a read session from the caller's own owner-scoped (verified tenant+principal) catalog behind kg:read and return rows fetched from that external source -- never a GraphView/core.analysis_snapshot() row read; VerifySourceQueryApproval reads one control-lease row and the same catalog and returns a validity, never a graph row";

// MEDULLA-TYPED-PACKS-R804.3: a read operation carried by a gateway-routed
// (mutating) method. `GraphSchema` as a whole needs graph write authority, but
// `DiffOntology` reads the staged graph and returns the diff and impact; it
// installs no schema source, writes no node and records no edit.
pub(super) const REASON_ONTOLOGY_DIFF_READ_OP: &str =
    "GraphSchema.DiffOntology reads the active revision of one connector-owned ontology and the staged graph's data, shapes, mappings and stored queries to report what a candidate would break -- it installs nothing and writes nothing, and the caller's tenant is verified before any read";

/// Operations of mutating methods that only read: `(method, op token, reason)`.
/// The op token is the operation's audit token, so the entry cannot drift from
/// the operation it names.
pub(super) const READ_ONLY_OPS: &[(&str, &str, &str)] =
    &[("GraphSchema", "diff_ontology", REASON_ONTOLOGY_DIFF_READ_OP)];

pub(super) const NON_ROW_SCOPED: &[(&str, &str)] = &[
    // REASON_FOREIGN_READ_SESSION_OWNER_SCOPED
    ("ForeignReadAbort", REASON_FOREIGN_READ_SESSION_OWNER_SCOPED),
    ("ForeignReadChunk", REASON_FOREIGN_READ_SESSION_OWNER_SCOPED),
    (
        "ForeignReadComplete",
        REASON_FOREIGN_READ_SESSION_OWNER_SCOPED,
    ),
    ("ForeignReadOpen", REASON_FOREIGN_READ_SESSION_OWNER_SCOPED),
    (
        "VerifySourceQueryApproval",
        REASON_FOREIGN_READ_SESSION_OWNER_SCOPED,
    ),
    // REASON_FOREIGN_SOURCE_OWNER_SCOPED (EH-572)
    ("QueryForeignColumns", REASON_FOREIGN_SOURCE_OWNER_SCOPED),
    ("ListForeignSources", REASON_FOREIGN_SOURCE_OWNER_SCOPED),
    ("GetForeignSource", REASON_FOREIGN_SOURCE_OWNER_SCOPED),
    ("ProbeForeignSource", REASON_FOREIGN_SOURCE_OWNER_SCOPED),
    ("ForeignSourceParity", REASON_FOREIGN_SOURCE_OWNER_SCOPED),
    // REASON_DECIDE_LIBRARY_SNAPSHOT
    ("Decide", REASON_DECIDE_LIBRARY_SNAPSHOT),
    // REASON_DECISION_LOG_VISIBILITY
    ("DecisionLog", REASON_DECISION_LOG_VISIBILITY),
    // REASON_CLAIMS_TENANT_STATE (MEDULLA-DECISION-ENGINE-R652.5)
    ("Claims", REASON_CLAIMS_TENANT_STATE),
    ("Loops", REASON_LOOPS_TENANT_STATE),
    ("FeatureLedger", REASON_FEATURE_LEDGER_TENANT_STATE),
    // REASON_FRESHNESS_METADATA
    ("FreshnessFeed", REASON_FRESHNESS_METADATA),
    // REASON_AGENT_LIBRARY_TENANT_SNAPSHOT
    ("AgentAssemble", REASON_AGENT_LIBRARY_TENANT_SNAPSHOT),
    // REASON_AGENT_LIBRARY_TENANT_SNAPSHOT (MEDULLA-DECISION-ENGINE-R126.2.1)
    ("CapabilityCoverage", REASON_AGENT_LIBRARY_TENANT_SNAPSHOT),
    // REASON_AGENT_LIBRARY_TENANT_SNAPSHOT (MEDULLA-CQ-ORCH-R008.2)
    ("AgentExecutionAnswer", REASON_AGENT_LIBRARY_TENANT_SNAPSHOT),
    ("RevisionProposalList", REASON_AGENT_LIBRARY_TENANT_SNAPSHOT),
    ("GuardrailEntailment", REASON_AGENT_LIBRARY_TENANT_SNAPSHOT),
    // REASON_SOLVE_PURE_COMPUTE
    ("Solve", REASON_SOLVE_PURE_COMPUTE),
    // REASON_GRAPH_SCHEMA_CONTROL_STATE
    ("GraphSchemaList", REASON_GRAPH_SCHEMA_CONTROL_STATE),
    ("GraphSchemaGet", REASON_GRAPH_SCHEMA_CONTROL_STATE),
    // REASON_ICV_VIOLATION_LOG
    ("IcvViolations", REASON_ICV_VIOLATION_LOG),
    // REASON_GRAPH_SCHEMA_VOCABULARY
    ("GraphSchemaClasses", REASON_GRAPH_SCHEMA_VOCABULARY),
    // REASON_ONTOLOGY_SCHEMA_DOCUMENTS
    ("OntologyInspect", REASON_ONTOLOGY_SCHEMA_DOCUMENTS),
    // REASON_ONTOLOGY_SLICE
    ("OntologySlice", REASON_ONTOLOGY_SLICE),
    ("OntologyCanonicalHash", REASON_ONTOLOGY_CANONICAL_HASH),
    // REASON_SOURCE_INGESTION_MARKER
    ("SourceIngestStatus", REASON_SOURCE_INGESTION_MARKER),
    // REASON_SERVER_LIFECYCLE
    ("CancelRequest", REASON_SERVER_LIFECYCLE),
    ("EngineCapabilities", REASON_SERVER_LIFECYCLE),
    ("Health", REASON_SERVER_LIFECYCLE),
    ("IngestWorkerStatus", REASON_SERVER_LIFECYCLE),
    ("Metrics", REASON_SERVER_LIFECYCLE),
    ("Ping", REASON_SERVER_LIFECYCLE),
    // MEDULLA-DURABLE-KERNEL-R043.100.5: answers engine config only, no tenant row.
    ("GraphLiveLimits", REASON_SERVER_LIFECYCLE),
    // MEDULLA-ORCH-VOCAB-R820.3: answers engine config only, no tenant row.
    ("UsageLiveLimits", REASON_SERVER_LIFECYCLE),
    ("ResourceStatsPage", REASON_SERVER_LIFECYCLE),
    // REASON_AUDIT_CHAIN_ADMIN_GATED
    ("AuditVerify", REASON_AUDIT_CHAIN_ADMIN_GATED),
    ("AuditReadEvent", REASON_AUDIT_CHAIN_ADMIN_GATED),
    ("AuditList", REASON_AUDIT_CHAIN_ADMIN_GATED),
    ("AuditProveInclusion", REASON_AUDIT_CHAIN_ADMIN_GATED),
    // REASON_LEDGER_ADMIN_OBSERVABILITY
    ("GetLedger", REASON_LEDGER_ADMIN_OBSERVABILITY),
    // REASON_RESIDENCY_CACHE_CONTROL
    ("EvictLRU", REASON_RESIDENCY_CACHE_CONTROL),
    // REASON_VERIFIED_TENANT_CLAIM
    ("GetChangeCursor", REASON_VERIFIED_TENANT_CLAIM),
    ("GetChangeEnvelope", REASON_VERIFIED_TENANT_CLAIM),
    ("GetContentVersion", REASON_VERIFIED_TENANT_CLAIM),
    // REASON_CLUSTER_ADMIN_GATED
    ("Backup", REASON_CLUSTER_ADMIN_GATED),
    ("CatalogList", REASON_CLUSTER_ADMIN_GATED),
    ("ExportSqliteFile", REASON_CLUSTER_ADMIN_GATED),
    ("PlacementRoute", REASON_CLUSTER_ADMIN_GATED),
    ("RebalancePlan", REASON_CLUSTER_ADMIN_GATED),
    // REASON_NATIVE_CAPACITY_TENANT_GATED
    ("CapacityStatus", REASON_NATIVE_CAPACITY_TENANT_GATED),
    ("ReconcileCapacity", REASON_NATIVE_CAPACITY_TENANT_GATED),
    // REASON_CLUSTER_TOPOLOGY_READ
    ("ClusterMembers", REASON_CLUSTER_TOPOLOGY_READ),
    ("GetIdentity", REASON_IDENTITY_STORE_ADMIN_GATED),
    ("GraphOwnershipPlan", REASON_OWNERSHIP_PLAN_ADMIN_GATED),
    ("CheckAccess", REASON_IDENTITY_ACCESS_CHECK),
    ("CheckResourceAccess", REASON_RESOURCE_ACCESS_CHECK),
    ("GetTelemetrySnapshot", REASON_TELEMETRY_TENANT_SCOPED),
    ("ObserverList", REASON_OBSERVER_LOG_TENANT_SCOPED),
    (
        "GetDelegationRecord",
        REASON_DELEGATION_RECORD_TENANT_SCOPED,
    ),
    // REASON_CHANNEL_MEMBERSHIP
    ("GetChannelMembers", REASON_CHANNEL_MEMBERSHIP),
    ("GetChannelMessages", REASON_CHANNEL_MEMBERSHIP),
    ("ListChannels", REASON_CHANNEL_MEMBERSHIP),
    // REASON_PURE_COMPUTE
    ("Asr", REASON_ASR_PURE_COMPUTE),
    ("Quantum", REASON_QUANTUM_PURE_COMPUTE),
    ("DsAdamStep", REASON_PURE_COMPUTE),
    ("DsComputeStats", REASON_PURE_COMPUTE),
    ("DsCrossEntropy", REASON_PURE_COMPUTE),
    ("DsDpoLoss", REASON_PURE_COMPUTE),
    ("DsFitEstimator", REASON_PURE_COMPUTE),
    ("DsGrpoSurrogate", REASON_PURE_COMPUTE),
    ("DsKMeans", REASON_PURE_COMPUTE),
    ("DsKlDivergence", REASON_PURE_COMPUTE),
    ("DsLinearRegression", REASON_PURE_COMPUTE),
    ("DsLogSoftmax", REASON_PURE_COMPUTE),
    ("DsPca", REASON_PURE_COMPUTE),
    ("DsPredictEstimator", REASON_PURE_COMPUTE),
    ("DsSgdStep", REASON_PURE_COMPUTE),
    ("DsSoftmax", REASON_PURE_COMPUTE),
    ("DsTrainTestSplit", REASON_PURE_COMPUTE),
    ("FinanceAlphaCombinationEngine", REASON_PURE_COMPUTE),
    ("FinanceAvellanedaStoikov", REASON_PURE_COMPUTE),
    ("FinanceBayesianKelly", REASON_PURE_COMPUTE),
    ("FinanceBlackLitterman", REASON_PURE_COMPUTE),
    ("FinanceBreakevenAlpha", REASON_PURE_COMPUTE),
    ("FinanceCombineAlphas", REASON_PURE_COMPUTE),
    ("FinanceConvergenceGate", REASON_PURE_COMPUTE),
    ("FinanceCrossSectionalRank", REASON_PURE_COMPUTE),
    ("FinanceCvar", REASON_PURE_COMPUTE),
    ("FinanceDownsideDeviation", REASON_PURE_COMPUTE),
    ("FinanceDrawdownSeries", REASON_PURE_COMPUTE),
    ("FinanceEfficientFrontier", REASON_PURE_COMPUTE),
    ("FinanceEmpiricalKelly", REASON_PURE_COMPUTE),
    ("FinanceExpectedPnlRate", REASON_PURE_COMPUTE),
    ("FinanceForensicReport", REASON_PURE_COMPUTE),
    ("FinanceGlostenMilgromSpread", REASON_PURE_COMPUTE),
    ("FinanceGltQuotes", REASON_PURE_COMPUTE),
    ("FinanceHardimanBouchaud", REASON_PURE_COMPUTE),
    ("FinanceHawkesMle", REASON_PURE_COMPUTE),
    ("FinanceKellyFraction", REASON_PURE_COMPUTE),
    ("FinancePositionSize", REASON_PURE_COMPUTE),
    ("FinanceAmlScreen", REASON_PURE_COMPUTE),
    ("FinanceCapitalRatios", REASON_PURE_COMPUTE),
    ("FinanceExpectedLoss", REASON_PURE_COMPUTE),
    ("FinanceSettlementChain", REASON_PURE_COMPUTE),
    ("FinanceRegimeChain", REASON_PURE_COMPUTE),
    ("FinanceExecutionSchedule", REASON_PURE_COMPUTE),
    ("FinanceMarketMakingQuote", REASON_PURE_COMPUTE),
    ("FinancePairsSignal", REASON_PURE_COMPUTE),
    ("FinanceFactorRank", REASON_PURE_COMPUTE),
    ("FinanceDistributionShift", REASON_PURE_COMPUTE),
    ("FinancePatternClassify", REASON_PURE_COMPUTE),
    ("FinanceProfitAttribution", REASON_PURE_COMPUTE),
    ("FinanceKyleLambda", REASON_PURE_COMPUTE),
    ("FinanceLogitQuotes", REASON_PURE_COMPUTE),
    ("FinanceMarket", REASON_PURE_COMPUTE),
    ("FinanceMarketImpact", REASON_PURE_COMPUTE),
    ("FinanceMarkovTransitionMatrix", REASON_PURE_COMPUTE),
    ("FinanceSignalModels", REASON_PURE_COMPUTE),
    ("NumericEvaluate", REASON_PURE_COMPUTE),
    ("FinanceMatchOrders", REASON_PURE_COMPUTE),
    ("FinanceMaxDrawdown", REASON_PURE_COMPUTE),
    ("FinanceMeanReversion", REASON_PURE_COMPUTE),
    ("FinanceMicropriceSeries", REASON_PURE_COMPUTE),
    ("FinanceMomentum", REASON_PURE_COMPUTE),
    ("FinanceMonteCarloVar", REASON_PURE_COMPUTE),
    ("FinanceOfiSeries", REASON_PURE_COMPUTE),
    ("FinanceOptimizePortfolio", REASON_PURE_COMPUTE),
    ("FinanceOrderBookImbalance", REASON_PURE_COMPUTE),
    ("FinancePairsTrading", REASON_PURE_COMPUTE),
    ("FinancePosteriorCredibleInterval", REASON_PURE_COMPUTE),
    ("FinanceQueueImbalance", REASON_PURE_COMPUTE),
    ("FinanceRealizedVolTick", REASON_PURE_COMPUTE),
    ("FinanceRiskMetrics", REASON_PURE_COMPUTE),
    ("FinanceRiskParity", REASON_PURE_COMPUTE),
    ("FinanceSabrCalibrate", REASON_PURE_COMPUTE),
    ("FinanceSabrImpliedVol", REASON_PURE_COMPUTE),
    ("FinanceSabrSmile", REASON_PURE_COMPUTE),
    ("FinanceSignalDecay", REASON_PURE_COMPUTE),
    ("FinanceSpreadReversion", REASON_PURE_COMPUTE),
    ("FinanceStressTest", REASON_PURE_COMPUTE),
    ("FinanceSurveillanceRisk", REASON_PURE_COMPUTE),
    ("FinanceTwap", REASON_PURE_COMPUTE),
    ("FinanceVar", REASON_PURE_COMPUTE),
    ("FinanceVpinPm", REASON_PURE_COMPUTE),
    ("FinanceVwap", REASON_PURE_COMPUTE),
    // REASON_SANDBOXED_UDF
    ("RunUdf", REASON_SANDBOXED_UDF),
    // REASON_VIZ_CARRIER_SCOPED
    ("Viz", REASON_VIZ_CARRIER_SCOPED),
    // REASON_TENANT_KEY_SCOPED_SERIES
    // MEDULLA-UNIFIED-DATA-PLANE-R764.8: reads only the usage series of the caller's own
    // tenant and graph key; no graph row.
    ("CatalogUsage", REASON_TENANT_KEY_SCOPED_SERIES),
    ("TsAsofJoin", REASON_TENANT_KEY_SCOPED_SERIES),
    ("TsGapFill", REASON_TENANT_KEY_SCOPED_SERIES),
    ("TsListSeries", REASON_TENANT_KEY_SCOPED_SERIES),
    ("TsRange", REASON_TENANT_KEY_SCOPED_SERIES),
    ("TsWindow", REASON_TENANT_KEY_SCOPED_SERIES),
    // REASON_BLOB_OWNER_SCOPED
    ("BlobChunkGet", REASON_BLOB_OWNER_SCOPED),
    ("BlobFetchBegin", REASON_BLOB_OWNER_SCOPED),
    ("BlobFetchEnd", REASON_BLOB_OWNER_SCOPED),
    // MEDULLA-MEDIA-VOCAB-R657.2: the read checks the caller tenant's own media holder.
    ("MediaGet", REASON_BLOB_OWNER_SCOPED),
    // REASON_BRANCH_CHAIN_TENANT_SCOPED (MEDULLA-BRANCH-MERGE-R006)
    ("BranchDiff", REASON_BRANCH_CHAIN_TENANT_SCOPED),
    ("BranchReadAt", REASON_BRANCH_CHAIN_TENANT_SCOPED),
    // MEDULLA-SCM-R004: the tree is folded from the tenant's own branch chain.
    ("ReadTree", REASON_BRANCH_CHAIN_TENANT_SCOPED),
    // MEDULLA-SCM-R005.1: the history index is read from the tenant's own branch registry rows.
    ("ReadPathHistory", REASON_BRANCH_CHAIN_TENANT_SCOPED),
    // MEDULLA-SCM-R005.2: the blame rows are read from the tenant's own branch registry rows.
    ("ReadBlame", REASON_BRANCH_CHAIN_TENANT_SCOPED),
    // MEDULLA-SCM-R007.1: the grants are read from the verified tenant's own registry rows.
    ("ListPathGrants", REASON_BRANCH_CHAIN_TENANT_SCOPED),
    // MEDULLA-SCM-R009: the window is read from the tenant's own branch chain and repository graph.
    ("BisectStep", REASON_BRANCH_CHAIN_TENANT_SCOPED),
    // MEDULLA-SCM-R014: the pack is built from the tenant's own branch chain.
    ("GitExportPack", REASON_BRANCH_CHAIN_TENANT_SCOPED),
    // MEDULLA-SCM-R851: the refs are listed from the tenant's own branch registry rows.
    ("GitRefsList", REASON_BRANCH_CHAIN_TENANT_SCOPED),
    // REASON_TENANT_KEY_SCOPED_KV
    ("KvGet", REASON_TENANT_KEY_SCOPED_KV),
    ("KvScan", REASON_TENANT_KEY_SCOPED_KV),
    ("KvNamespaceDeclaration", REASON_TENANT_KEY_SCOPED_KV),
    // REASON_ADMIN_ONLY_CEP
    ("CepPoll", REASON_ADMIN_ONLY_CEP),
    // REASON_EPISTEMIC_CAUSAL_PURE_COMPUTE
    ("CausalCounterfactual", REASON_EPISTEMIC_CAUSAL_PURE_COMPUTE),
    ("CausalEstimate", REASON_EPISTEMIC_CAUSAL_PURE_COMPUTE),
    ("CausalVerify", REASON_EPISTEMIC_CAUSAL_PURE_COMPUTE),
    // REASON_LEAN_JUSTIFICATION_PURE_COMPUTE
    ("JustifyClaim", REASON_LEAN_JUSTIFICATION_PURE_COMPUTE),
    // REASON_NATIVE_RESERVATION_READ
    ("QueryWorkItemReservation", REASON_NATIVE_RESERVATION_READ),
    ("ResourceReservationStatus", REASON_NATIVE_RESERVATION_READ),
    // REASON_NATIVE_CAPABILITY_LEDGER
    (
        "VerifyWorkItemClaimCapability",
        REASON_NATIVE_CAPABILITY_LEDGER,
    ),
    // REASON_NATIVE_DEVELOPMENT_LANE_READ
    ("DevelopmentLaneStatus", REASON_NATIVE_DEVELOPMENT_LANE_READ),
    ("QueryDevelopmentLane", REASON_NATIVE_DEVELOPMENT_LANE_READ),
    // REASON_NATIVE_WORK_ITEM_TENANT_READ
    ("GetWorkItem", REASON_NATIVE_WORK_ITEM_TENANT_READ),
    (
        "ListWorkItemTransitions",
        REASON_NATIVE_WORK_ITEM_TENANT_READ,
    ),
    ("GetEffectReceipt", REASON_NATIVE_WORK_ITEM_TENANT_READ),
    ("GetAdmittedRequest", REASON_NATIVE_WORK_ITEM_TENANT_READ),
    ("TraceCritique", REASON_NATIVE_WORK_ITEM_TENANT_READ),
    ("GetCurrentPlan", REASON_NATIVE_WORK_ITEM_TENANT_READ),
    ("GetRunCheckpoint", REASON_NATIVE_WORK_ITEM_TENANT_READ),
    ("GetRunWorkItem", REASON_NATIVE_WORK_ITEM_TENANT_READ),
    ("GetSessionUsage", REASON_NATIVE_WORK_ITEM_TENANT_READ),
    ("ListWorkItems", REASON_NATIVE_WORK_ITEM_TENANT_READ),
    ("GetControlLease", REASON_NATIVE_WORK_ITEM_TENANT_READ),
    ("GetWorkItemOutcome", REASON_NATIVE_WORK_ITEM_TENANT_READ),
    ("ListControlLeases", REASON_NATIVE_WORK_ITEM_TENANT_READ),
    ("GapGet", REASON_NATIVE_WORK_ITEM_TENANT_READ),
    ("GapList", REASON_NATIVE_WORK_ITEM_TENANT_READ),
    // REASON_SHARD_WRITER_WIDTH_CONFIG
    ("GetShardWriterWidth", REASON_SHARD_WRITER_WIDTH_CONFIG),
    // REASON_SCHEDULER_CONFIG
    ("GetSchedulerConfig", REASON_SCHEDULER_CONFIG),
    // REASON_INGEST_QUEUE_DEPTH
    ("IngestQueueDepth", REASON_INGEST_QUEUE_DEPTH),
    // REASON_SOURCE_DRAIN_STATUS
    ("SourceDrainStatus", REASON_SOURCE_DRAIN_STATUS),
    // REASON_DEAD_LETTER_LIST
    ("DeadLetterList", REASON_DEAD_LETTER_LIST),
    // REASON_DOWNTIME_SELECTIONS
    ("DowntimeSelections", REASON_DOWNTIME_SELECTIONS),
    // REASON_WORKER_REGISTRY
    ("WorkerRegister", REASON_WORKER_REGISTRY),
    ("WorkerHeartbeat", REASON_WORKER_REGISTRY),
    ("AdmitWorkerTask", REASON_WORKER_REGISTRY),
    // REASON_CONTRACT_CATALOG_METADATA (MEDULLA-CONTRACT-R054)
    ("DescribeContract", REASON_CONTRACT_CATALOG_METADATA),
    // REASON_RUNTIME_INTROSPECTION (MEDULLA-OBSERVE-R006.1)
    ("Introspect", REASON_RUNTIME_INTROSPECTION),
    // REASON_RUNTIME_PROFILE (MEDULLA-OBSERVE-R010.1)
    ("Profile", REASON_RUNTIME_PROFILE),
];

// L-RLS-1 burn-down (CONCEPT:EPI-P3-3/P3-6): the 5 methods this pass covered (see the
// `REASON_EPISTEMIC_CAUSAL_PURE_COMPUTE` doc above) were the entire prior contents of this
// list. Empty is the intended end state, not an initial one -- a future audit pass adds a
// new entry here ONLY as a flagged, visible TODO, never silently.
//
// fix/medulla-devlane-dispatch: `DevelopmentLaneStatus`/`QueryDevelopmentLane` were parked here as
// NOT_YET_AUDITED by the push/medulla-merge-artifacts facade audit (commit 174c381) because they had
// no dispatch.rs routing arm at all. They are now genuinely dispatch-routed (see
// `REASON_NATIVE_DEVELOPMENT_LANE_READ` in `NON_ROW_SCOPED` above), so this list returns to its
// intended empty end state.
pub(super) const NOT_YET_AUDITED: &[(&str, &str)] = &[
    // MEDULLA-REPO-INGEST-R006.1: `MeasureIngestThroughput` is declared in the
    // policy table (medulla_capabilities::domains::ingestion, `source:ingest`,
    // mutates false) but its serving handler is not wired yet: the row's
    // caller chain (router source_ingest.rs -> medulla_h_ingest::
    // ingest_throughput::measure) has not landed, so today a request reaches
    // the terminal catch-all in medulla_h_graph::graph_ops::terminal::try_handle
    // and is refused METHOD_NOT_YET_SERVED -- nothing is read at all yet, which
    // is why there is no handler to trace either way. When it IS served, the
    // row's intent is to read :StageReceipt graph rows, so burn this down by
    // tracing the handler to its project_core/filter_view call site and moving
    // it to RLS_ROUTED with the citation. Never assert NON_ROW_SCOPED for it.
    ("MeasureIngestThroughput", "MEDULLA-REPO-INGEST-R006.1: declared in the policy table but not yet served (terminal catch-all refuses METHOD_NOT_YET_SERVED, nothing is read yet); when served it reads :StageReceipt graph rows, so it must move to RLS_ROUTED with a cited project_core/filter_view call site -- never NON_ROW_SCOPED"),
    // VIZ-1 hierarchical clustering (merged in 6fc8c552). These read the
    // non-authoritative `cluster_hierarchy_store`, not graph rows, so they do not
    // construct a GraphView -- which argues for NON_ROW_SCOPED. But cluster
    // MEMBERSHIP is derived from graph structure, so a cluster listing can reveal
    // that two nodes are connected without the caller being able to read either
    // node. Whether that is a disclosure worth gating has NOT been traced end to
    // end, so these are parked here deliberately rather than asserted safe.
    // Burn down by tracing the handler to a project_core/filter_view call and
    // moving them to RLS_ROUTED, or by justifying NON_ROW_SCOPED with a cited
    // call site.
    // Declared mutates:false because it writes only the derived cache, never
    // graph rows -- but it READS the entire graph to compute the clustering,
    // which is the widest read in this group. Same untraced question, higher
    // stakes: park it, do not assume it safe.
    ("ClusterHierarchyRefresh", "VIZ-1: recomputes the hierarchy by reading the whole graph; writes only the derived cluster_hierarchy store. Widest read of the three; disclosure question untraced"),
    ("ClusterHierarchyClusters", "VIZ-1: reads the derived cluster_hierarchy store, not graph rows; cluster membership still reflects graph structure, and that disclosure question is untraced"),
    ("ClusterHierarchyExpand", "VIZ-1: same store and same untraced disclosure question as ClusterHierarchyClusters"),
];

#[cfg(test)]
mod read_only_ops_tests {
    use super::READ_ONLY_OPS;
    use medulla_catalog_types::graph_schema::{DiffTarget, GraphSchemaOp};
    use medulla_types_contract::contract::ResourceId;

    // spec: MEDULLA-TYPED-PACKS-R804.3
    #[test]
    fn diff_ontology_is_a_classified_read_op_of_graph_schema() {
        let op = GraphSchemaOp::DiffOntology {
            connector: ResourceId::new("weather").unwrap(),
            ontology_iri: "http://example.org/onto".to_string(),
            from_revision: 1,
            to: DiffTarget::Revision(1),
        };
        assert!(READ_ONLY_OPS
            .iter()
            .any(|(method, token, _)| *method == "GraphSchema" && *token == op.action_token()));
        // No other graph-schema operation is a read.
        for (method, token, _) in READ_ONLY_OPS {
            assert_eq!((*method, *token), ("GraphSchema", "diff_ontology"));
        }
    }
}
