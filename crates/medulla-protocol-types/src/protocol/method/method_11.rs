macro_rules! __eg_method_chunk_11 {
    (@acc [$($variants:tt)*]) => {
        __eg_method_step! {
        next = __eg_method_finish, mirror = MethodSchemaChunk11, acc = [$($variants)*], own = [

    /// Assistant profiles and document sets: save with a compare-and-set on
    /// the stored revision, share by role, read back what the caller may read
    /// (MEDULLA-DECISION-ENGINE-R656.2).
    AssistantProfile {
        op: Box<medulla_identity_types::assistant_profile::ProfileOp>,
    },
    /// Run-bound observation state: store the digest a run observed at one
    /// frame of one source, read it back while it is live
    /// (MEDULLA-DECISION-ENGINE-R816).
    ObservationState {
        op: Box<medulla_work_types_orchestration::observation_state::ObservationStateOp>,
    },
    /// The harness edit lifecycle: apply one event of `EditMachine` to a stored harness
    /// edit, or read its recorded status (MEDULLA-DECISION-ENGINE-R173.7).
    HarnessEdit {
        op: Box<medulla_work_types::harness_edit::HarnessEditOp>,
    },
    /// Participants, session membership, memory scopes and observation
    /// settings: every operation is a write (MEDULLA-DECISION-ENGINE-R617.9).
    Participant {
        op: Box<medulla_work_types::participant::ParticipantOp>,
    },
    /// Participant reads: one participant, the list, a question about a participant, a stored
    /// card, the derivation backlog and a derive task's input. Reads only
    /// (MEDULLA-DECISION-ENGINE-R655.4).
    ParticipantRead {
        op: Box<medulla_decision_run_types::participant_memory::ParticipantReadOp>,
    },
    PublishRunCheckpoint { request: medulla_work_types::run_checkpoint::PublishRunCheckpointRequest },
    GetRunCheckpoint { request: medulla_work_types::run_checkpoint::GetRunCheckpointRequest },


    PublishCurrentPlan { request: Box<medulla_decision_outcome_types::current_plan::PublishCurrentPlanRequest> },
    GetCurrentPlan { tenant: String, run_id: String },
    /// Caller-owned committed measurements from one bounded snapshot.
    GetSessionUsage { tenant: String, context_id: String },
    /// The configured shard-writer count `k` for the verified tenant's graphs
    /// (MEDULLA-DURABLE-KERNEL-R077); write-lane slot grants are capped at it.
    GetShardWriterWidth { tenant: String },
    /// Historical native run admission, visible only to its verified immutable
    /// owner. Missing and foreign rows return null; missing original admission
    /// evidence refuses explicitly. Independent of current lease or terminal state.
    GetRunWorkItem { tenant: String, run_id: String },

    // ── Typed WorkItem reads (EH-219) ──────────────────────────────────────
    /// The caller's view of one native WorkItem row, or `null` when no row with
    /// this id is visible to `tenant`. `tenant` must equal the verified request
    /// tenant (`ACCESS_DENIED` otherwise); lease owner, epoch and fencing token
    /// are never returned. See [`crate::work_item_read`].
    /// `include_submitter` adds the verified submitter (MEDULLA-IDENTITY-R763.2),
    /// `include_lease_expiry` the end of a held lease for a reader of all items of the tenant.
    /// Somebody else's item answers without its content (MEDULLA-IDENTITY-R763.4).
    GetWorkItem {
        tenant: String,
        work_item_id: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        include_submitter: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        include_lease_expiry: bool,
    },
    /// One page of a WorkItem's state-transition ledger, in ascending
    /// `lifecycle_revision` (commit order), or `null` when no row with this id is visible to
    /// `tenant` (MEDULLA-DURABLE-KERNEL-R028.2.1). `limit` is in `[1, 200]`; `next_cursor` is
    /// the decimal `lifecycle_revision` of the last entry when more exist. Scope `work:read`.
    ListWorkItemTransitions {
        tenant: String,
        work_item_id: String,
        #[serde(default)]
        cursor: Option<String>,
        #[serde(default = "default_transition_page")]
        limit: u32,
    },
    /// Record, under the live claim, that the worker is about to cause an
    /// external effect (MEDULLA-DURABLE-KERNEL-R820.3). Scope `work:write`.
    MarkWorkItemEffectStarted {
        request: medulla_work_types_orchestration::work_item_read::MarkWorkItemEffectStartedRequest,
    },
    /// Resolve a started effect with its one receipt for `(work_item_id,
    /// attempt)`. An identical replay returns the stored receipt.
    RecordEffectReceipt {
        request: medulla_work_types_orchestration::work_item_read::RecordEffectReceiptRequest,
    },
    /// Store the admitted request's digest and payload ref once under
    /// `(work_item_id, attempt)`.
    SubmitAdmittedRequest {
        request: medulla_work_types_orchestration::work_item_read::SubmitAdmittedRequestRequest,
    },
    /// The receipt of `(work_item_id, attempt)`, or `null`. Scope `work:read`.
    GetEffectReceipt {
        request: medulla_work_types_orchestration::work_item_read::EffectRecordKey,
    },
    /// The admitted request's digest and payload ref, or `null` when absent
    /// or another tenant's or session's. Scope `work:read`.
    GetAdmittedRequest {
        request: medulla_work_types_orchestration::work_item_read::EffectRecordKey,
    },
    /// One authorized page of a stored recursive reasoning trace with its
    /// complete ancestry (MEDULLA-DECISION-ENGINE-R133.7.3). Scope `trace:read`;
    /// the content fields need `trace:read-content`.
    TraceCritique {
        query: medulla_decision_program_types::decision::recursive_trace::TraceCritiqueQuery,
    },
    /// One bounded page of `tenant`'s WorkItems, optionally of one `kind`.
    /// Pages by the limit / scan / byte bounds of `AgentComponent.Search`; an
    /// empty page may still carry `next_cursor`. The cursor is opaque and
    /// bound to the tenant it was minted for.
    ListWorkItems {
        tenant: String,
        #[serde(default)]
        cursor: Option<String>,
        limit: u32,
        #[serde(default)]
        kind: Option<String>,
        /// Keep only items whose top-level `metadata` holds every one of these
        /// key/value pairs exactly (at most 8 keys) -- e.g. a correlation id or
        /// an event subject (graph-os MEDULLA-5). Filters within the same bounded
        /// scan, so it never widens a page's cost.
        #[serde(default)]
        metadata_match: Option<serde_json::Map<String, serde_json::Value>>,
        /// Keep only the items this principal submitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        submitter: Option<String>,
        /// Add the verified submitter to each item.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        include_submitter: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        include_lease_expiry: bool,
        /// Keep only the items in one of these states; empty is every state.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        states: Vec<String>,
        /// Keep only the items whose lease ended before this time.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lease_ended_before_ms: Option<u64>,
        /// The ended items of this conversation, newest first.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conversation_id: Option<String>,
    },

    /// A terminal WorkItem of `tenant` and the provenance (RunTrace /
    /// ToolCall refs and the verified OutcomeEvaluation receipt) its native
    /// `CommitWorkItemResult { outcome_extension }` bound, or `null` when the
    /// item is not visible or carries no committed outcome (graph-os MEDULLA-3).
    GetWorkItemOutcome {
        tenant: String,
        work_item_id: String,
    },

    // ── Native control leases (graph-os MEDULLA-2) ──────────────────────────────
    /// Issue one active control lease: an immutable, time-boxed grant record.
    /// A row already holding the id answers `collision` and is left untouched.
    /// `request.tenant` must equal the verified request tenant. See
    /// [`crate::control_lease`].
    /// Persist a grant from an explicitly authorized host-start issuer.
    IssueHostStartGrant { request: medulla_work_types_orchestration::host_start::IssueHostStartGrantRequest },
    IssueControlLease {
        request: medulla_work_types_orchestration::control_lease::IssueControlLeaseRequest,
    },
    /// Move one control lease along a legal edge (`active -> consumed |
    /// revoked | expired`, `consumed -> revoked | expired`), compare-and-set
    /// on the revision the caller read. A lease never returns to `active`.
    TransitionControlLease {
        request: medulla_work_types_orchestration::control_lease::TransitionControlLeaseRequest,
    },
    /// The caller's view of one control lease, or `null` when no lease with
    /// this id is visible to `tenant` (which must equal the verified tenant).
    GetControlLease {
        tenant: String,
        lease_id: String,
    },

    // ── Declared freshness (EH-400) ────────────────────────────────────────
    /// The request graph's per-class invalidation events with `version >
    /// after_version` (at most `limit`; 0 = the default page), its
    /// `eg:volatilityClass` policy when that changed since `policy_after`
    /// (`None` = always include it), and the watermark freshness of every foreign
    /// source the graph holds a watermark for. A caller that sees `gap`, or an
    /// `epoch` different from the one it last saw, must drop everything it cached
    /// for the graph. See [`crate::freshness`].
    FreshnessFeed {
        after_version: u64,
        #[serde(default)]
        limit: u32,
        #[serde(default)]
        policy_after: Option<u64>,
    },

    // ── Policy evolution (EH-346 / EH-347) ────────────────────────────────
    /// Capture-first open-weight policy evolution: the attested capability,
    /// trajectory captures, immutable model-policy versions, external
    /// training-run receipts and held-out evaluation receipts. Every record is
    /// immutable and content-addressed in the request graph; each write
    /// self-translates into exactly one `CreateNodeIfAbsent`. EG records and
    /// relates -- it never trains. See [`crate::policy_evolution`].
    PolicyEvolution {
        op: Box<medulla_decision_outcome_types::policy_evolution::PolicyEvolutionOp>,
    },
    /// ENGINE-INTERNAL: the durable WorkItem-kernel write that stores one
    /// record `PolicyEvolution` already admitted. Refused from the wire; the
    /// only way a policy-evolution row can be created (generic graph writes to
    /// such rows are refused by the row guard).
    PolicyEvolutionStore {
        request: Box<medulla_decision_outcome_types::policy_evolution::StoredPolicyRecord>,
    },
    /// One bounded page of `request.tenant`'s control leases, filtered by
    /// kind, status and exact grant pairs (graph-os MEDULLA-5: the pending
    /// `action.approval` queue). `null`-free: an empty page may still carry a
    /// cursor.
    ListControlLeases {
        request: medulla_work_types_orchestration::control_lease::ListControlLeasesRequest,
    },

    // ── Work market (EH-348) ───────────────────────────────────────────────
    /// Fold evidence into `request.tenant`'s ONE canonical Gap and ensure its
    /// native WorkItem, atomically: a new Gap is created together with its
    /// WorkItem or not at all; evidence the Gap has not seen reopens a closed
    /// Gap as a new generation with a new WorkItem; evidence it has seen
    /// changes nothing. See [`crate::work_market`].
    GapUpsert {
        request: medulla_work_types_orchestration::work_market::GapUpsertRequest,
    },
    /// Move a Gap along a legal lifecycle edge, compare-and-set on the
    /// revision the caller read.
    GapTransition {
        request: medulla_work_types_orchestration::work_market::GapTransitionRequest,
    },
    /// Record the Gap's current WorkItem outcome, read by the engine from the
    /// WorkItem row, as evidence on the Gap; a terminal outcome closes a live
    /// Gap (succeeded -> resolved, otherwise deferred).
    GapSettle {
        request: medulla_work_types_orchestration::work_market::GapSettleRequest,
    },
    /// Record the versioned, derived pricing of a live Gap's current
    /// WorkItem, compare-and-set on the offer version the caller read. The
    /// engine computes the deterministic utility rate.
    WorkOfferPut {
        request: medulla_work_types_orchestration::work_market::WorkOfferPutRequest,
    },
    /// The caller's view of one Gap, or `null` when no Gap with this id is
    /// visible to `tenant` (which must equal the verified tenant).
    GapGet {
        tenant: String,
        gap_id: String,
    },
    /// One bounded page of `request.tenant`'s Gaps in row-key order,
    /// optionally of one status and source. A listing, never a ranking.
    GapList {
        request: medulla_work_types_orchestration::work_market::GapListRequest,
    },

    // ── Telemetry facts (EH-408 / EH-409) ──────────────────────────────────
    /// Derive ontology-bound telemetry facts in the request graph. Reads the
    /// caller's stored log records (from the named `streams`, each of which
    /// must lie in the caller's tenant namespace), metric samples and spans
    /// over `[from_ms, to_ms)`; binds them to the graph's declared Server /
    /// Service / Host / Workload / Agent individuals; rolls them up, runs the
    /// declared CEP patterns and the declared-health conformance check; and
    /// writes every fact in one `BatchUpdate` against the request graph.
    /// `policy_msgpack` is a MessagePack `medulla_stream::telemetry::TelemetryPolicy`.
    /// See [`crate::telemetry_derive`].
    TelemetryDerive {
        from_ms: u64,
        to_ms: u64,
        #[serde(default)]
        streams: Vec<String>,
        #[cfg_attr(feature = "contract-schema", schemars(with = "Vec<u8>"))]
        #[serde(with = "serde_bytes")]
        policy_msgpack: Vec<u8>,
    },

    /// The caller tenant's stored metrics as `{name: latest value}` over the last
    /// `telemetry.snapshot_window` seconds (MEDULLA-ORCH-VOCAB-R804). `tenant`
    /// must be the verified request tenant, otherwise `ACCESS_DENIED`. Read-only;
    /// derives nothing. Gated `telemetry:read`.
    GetTelemetrySnapshot { tenant: String },

    // ── Standards drift (MEDULLA-UNIFIED-DATA-PLANE-R701.3) ───────────────
    /// Score the verified tenant's assets against its standards, group them into
    /// capability cohorts and propose consolidations. `scope` is a capability class: when
    /// set, only assets of that class and standards for it are read. `standard` is a
    /// standard id: when set, only that standard scores, and an id with no node refuses
    /// `STANDARD_NOT_FOUND`. Reads only, through the caller's graph view; every
    /// recommendation is a proposal and nothing is written.
    StandardsDrift {
        #[serde(default)]
        scope: Option<String>,
        #[serde(default)]
        standard: Option<String>,
    },

    // ── Harness session index (MEDULLA-ORCH-VOCAB-R009.101.1) ──────────────
    /// Index one batch of harness sessions of one manifest: every record is verified against
    /// the committed `RunTrace` it names, then the index nodes, the receipt node, the counter
    /// node and the `indexesRun` edges commit as one batch. An identical replay changes
    /// nothing.
    IndexHarnessSessionBatch {
        batch: Box<medulla_types::harness_session::IndexHarnessSessionBatch>,
    },

    // ── Run trace export (MEDULLA-ORCH-VOCAB-R009.100) ─────────────────────
    /// One page of the records correlated to a root `:RunTrace`: the parent run, its child
    /// agent runs, spans and tool calls, read along the declared child edges at one pinned
    /// graph revision. `complete` is false with `EXPORT_CHILD_MISSING` when a declared span
    /// is absent. Reads only, through the caller's graph view; a foreign tenant reads as
    /// absent.
    RunTraceExport {
        request: Box<medulla_types::run_trace_export::RunTraceExportRequest>,
    },

    // ── Run metrics (MEDULLA-ORCH-VOCAB-R820.1) ────────────────────────────
    /// Cost, tokens or the solved count of the caller's tenant's `:RunTrace` nodes, grouped by
    /// agent, project or termination reason, optionally inside a completion window. Cost and
    /// tokens are per solved run; a population that solved nothing answers `abstained` with no
    /// groups, never a zero. Reads only, through the caller's graph view.
    RunMetrics {
        request: Box<medulla_types_contract::run_metrics::RunMetricsRequest>,
    },

    /// The engine's own usage query limit: the p95 of one `RunMetrics` query, the run-trace
    /// set it was measured under, and the workload and boundary of the measurement
    /// (MEDULLA-ORCH-VOCAB-R820.3). Takes nothing, names no tenant, reads engine configuration.
    UsageLiveLimits,

    // ── Node body (MEDULLA-INGEST-WORKER-R003.21) ───────────────────────────
    /// The stored body text of one node of the request graph at the revision the caller read,
    /// with the digest of the node's content. A read of the caller's projected graph: an
    /// invisible, an absent and a bodiless node answer alike (`NODE_BODY_UNAVAILABLE`), and a
    /// node at another revision refuses `NODE_BODY_STALE`. Nothing is committed.
    NodeBody {
        request: Box<medulla_types::node_body::NodeBodyRequest>,
    },

    // ── Served incidents (MEDULLA-UNIFIED-DATA-PLANE-R760.3) ───────────────
    /// Record one anomaly in the caller's tenant (from the verified carrier)
    /// and correlate it into an open incident over `window_ms`.
    IncidentRecordAnomaly {
        anomaly: medulla_catalog_types::incident::AnomalyReading,
        window_ms: u64,
    },
    /// Correlate a set of anomalies in one pass: grouped by entity and
    /// `window_ms` bucket, each group opens or joins an open incident.
    IncidentCorrelate {
        anomalies: Vec<medulla_catalog_types::incident::AnomalyReading>,
        window_ms: u64,
    },
    /// One incident of the caller's tenant with its evidence. Read-only.
    IncidentEvidence { incident_id: String },
    /// The `Claim` nodes with an `about` edge to an entity in the incident's
    /// evidence. Read-only.
    IncidentRelatedClaims {
        incident_id: String,
        #[serde(default)]
        limit: Option<u32>,
    },
    /// Move an incident one status forward (open -> acknowledged -> resolved).
    IncidentSetStatus {
        incident_id: String,
        status: medulla_catalog_types::incident::IncidentStatus,
    },

    // ── Data quality rules (MEDULLA-UNIFIED-DATA-PLANE-R762.3) ─────────────
    /// Store one quality rule in the caller's tenant (from the verified carrier),
    /// approved by the caller. Refuses a rule that does not compile.
    QualityRulePut {
        rule: medulla_catalog_source_types::quality::QualityRule,
    },

    // ── Classification claims (MEDULLA-TYPED-PACKS-R652.3) ─────────────────
    /// One classification claim op in the caller's tenant: `Propose` a claim,
    /// `Promote` it (steward or owner role and evidence; stamps the markings on
    /// the asset and proposes them downstream along lineage) or `Reject` it.
    /// Scope `classification:write`. Refusals: `CLAIM_EVIDENCE_MISSING`,
    /// `CLAIM_STATE_ILLEGAL`, `CLAIM_UNKNOWN_MARKING`, `STEWARD_ROLE_MISSING`.
    ClassificationClaim {
        op: medulla_identity_types::classification::ClassificationClaimOp,
    },

    // ── Business glossary (MEDULLA-TYPED-PACKS-R801.3) ─────────────────────
    /// One glossary op in the caller's tenant: `PutScheme`, `PutTerm`,
    /// `Transition` or `Bind`. Scope `glossary:write`. Terms are
    /// `cat:CatalogGlossaryTerm` graph nodes; reads are UQL, SPARQL and search.
    Glossary {
        op: Box<medulla_catalog_source_types::glossary::GlossaryOp>,
    },

    // ── Credential receipt (MEDULLA-IDENTITY-R753) ─────────────────────────
    /// Record one credential use receipt in the caller's tenant: who used which connector
    /// resource for which operation, with what outcome and under which binding digest. The
    /// receipt carries no secret. Scope `security:audit-write`.
    CredentialReceipt {
        op: Box<medulla_identity_core_types_relations::credential_receipt::CredentialReceiptOp>,
    },

    // ── Stewardship (MEDULLA-TYPED-PACKS-R802.3) ───────────────────────────
    /// One stewardship op in the caller's tenant: `Assign` or `Revoke` a role,
    /// `OpenChangeRequest`, `Review`, `Apply` or `Certify`. Scope
    /// `stewardship:write`. The answer carries the owners and stewards that govern
    /// the target so a caller can decide whom to admit.
    Stewardship {
        op: Box<medulla_catalog_source_types::stewardship::StewardshipOp>,
    },

    // ── Dashboard asset (MEDULLA-TYPED-PACKS-R109.3) ───────────────────────
    /// One dashboard op in the caller's tenant: `Save` (carrying the revision the
    /// caller read), `Share`, `Delete`, `Restore` or `Get`. Scope `dashboard:write`.
    /// Refusals: `DASHBOARD_REVISION_CONFLICT`, `DASHBOARD_NOT_GRANTED`,
    /// `DASHBOARD_BODY_INVALID`, `DASHBOARD_PURGED`.
    DashboardAsset {
        op: Box<medulla_types_contract::dashboard::DashboardAssetOp>,
    },

    // ── Governed actions (MEDULLA-UNIFIED-DATA-PLANE-R700.3) ───────────────
    /// Validate and register one action spec in the request graph's registry.
    ActionRegister {
        spec: medulla_work_types::action_spec::ActionSpec,
    },
    /// Submit typed parameters to a registered action: a failing criterion
    /// applies no effect; a passing submission applies every effect in one
    /// batch. Either way the run is recorded.
    ActionSubmit {
        action: String,
        params: std::collections::BTreeMap<String, medulla_work_types::action_spec::ParamValue>,
    },
    /// List the actions registered in the request graph, by name, each with the JSON schema of
    /// its parameters (MEDULLA-UNIFIED-DATA-PLANE-R792). A spec of another tenant is left out.
    /// Reads only.
    ActionList {},

    // ── Dataset lineage (MEDULLA-UNIFIED-DATA-PLANE-R702.3) ─────────────────
    /// Drain lineage run events into the request graph: each event maps to
    /// content-addressed `Dataset` nodes and `derivesInto` edges; an event that
    /// cannot map is kept as one `QuarantinedLineageEvent` node with its payload
    /// digest. The batch commits as one governed ChangeEnvelope keyed by its
    /// write-set digest, so a replayed event adds no edge.
    LineageIngest {
        events: Vec<medulla_catalog_source_types::lineage::LineageEvent>,
    },

    // ── Market bars and trend signals (EH-413..EH-418) ─────────────────────
    /// Typed OHLCV bars over the time-series store, deterministic integer
    /// indicators, the per-series trend signal with its flip records, the
    /// Decide-calibrated flip confidence and the backtest-run record. Pure
    /// compute over what the request carries; informational only — no op
    /// authorises an order. See [`crate::compute_result::market`].
    #[cfg(feature = "finance")]
    FinanceMarket {
        op: Box<medulla_result_types::compute_result::market::FinanceMarketOp>,
    },

    // ── Signal fusion and the strategic-insider model (EH-423 / AUD-30) ─────
    /// Sequential Bayesian fusion of directional calls weighted by measured
    /// priors, and the Kyle insider's equilibrium under dynamic legal risk
    /// with its schedule and penalty-design verdict. Pure compute over what
    /// the request carries; informational only. See
    /// [`crate::compute_result::signal_models`].
    #[cfg(feature = "finance")]
    FinanceSignalModels {
        op: Box<medulla_result_types::compute_result::signal_models::FinanceSignalModelsOp>,
    },

    // ── Numeric kernel evaluation (MEDULLA-FINANCE-PRIMITIVES-R002.2.5) ──────
    /// One shared numeric kernel evaluated over the arrays the request carries:
    /// rolling z-score, EWMA, skill and breadth, backtest validation, Kalman
    /// filters, Ornstein-Uhlenbeck, ADF and the regime HMM. Pure compute; no
    /// store, clock or graph core. See [`medulla_types::numeric_kernel`].
    NumericEvaluate {
        op: Box<medulla_types::numeric_kernel::NumericEvaluateOp>,
    },

    // ── Sealed records (EH-558) ─────────────────────────────────────────────
    /// Retire one sealed record: the owning op, and the only way to remove a
    /// sealed record's content. With the record's digest it replaces the row by
    /// an audited tombstone (class, digest, who, when, why) in one durable,
    /// idempotent native transaction; generic node writes may not change or
    /// remove a sealed row. `request.tenant` must equal the verified request
    /// tenant, and the engine stamps `retired_by` from the verified caller. See
    /// [`crate::sealed_record`].
    RetireSealedRecord {
        request: medulla_mutation_types::sealed_record::RetireSealedRecordRequest,
    },

    // ── Web page ingest (MEDULLA-UNIFIED-DATA-PLANE-R651.7, MEDULLA-DECISION-ENGINE-R802) ──
    /// Chunk one held Document of the request graph, embed the chunks and
    /// commit the chunks, their `chunkOf` edges, their vectors and one
    /// enrichment record as one governed ChangeEnvelope. Idempotent by the
    /// Document's content digest; a new digest supersedes the earlier chunks.
    /// See [`crate::source_ingestion::web_document`].
    EnrichDocument {
        request: Box<medulla_source_types_machine::source_ingestion::web_document::EnrichDocumentRequest>,
    },
    /// Export chosen graphs of the caller's tenant as one knowledge bundle
    /// (MEDULLA-DURABLE-KERNEL-R877.2): triples, embeddings, provenance rows and
    /// source documents read from one snapshot of the caller's row-projected view,
    /// stored as one blob. Answers `{bundle_ref, manifest_digest, size_bytes}`.
    /// Refusals: `BUNDLE_TOO_LARGE`.
    BundleExport {
        graphs: Vec<String>,
        #[serde(default)]
        include_embeddings: bool,
        #[serde(default)]
        include_documents: bool,
    },
    /// Import a knowledge bundle blob under `target_graph_prefix`
    /// (MEDULLA-DURABLE-KERNEL-R877.2): every digest is verified before anything is
    /// written, then each graph commits its triples, embeddings and provenance rows
    /// as one batch and its documents are stored by digest. Refusals:
    /// `BUNDLE_DIGEST_MISMATCH`, `BUNDLE_VERSION_UNSUPPORTED`, `BUNDLE_TOO_LARGE`,
    /// `BUNDLE_GRAPH_EXISTS`, `BUNDLE_EMBEDDING_MODEL_UNKNOWN`; each leaves the
    /// target unchanged.
    BundleImport {
        bundle_ref: String,
        #[serde(default)]
        target_graph_prefix: String,
        on_conflict: medulla_types::knowledge_bundle::BundleOnConflict,
    },
    /// One scheduled semantic enrichment of the request graph (MEDULLA-DECISION-ENGINE-R614.3):
    /// store a grounded capability card, rank research concepts into proposals,
    /// classify a Document into a taxonomy topic, or project node properties
    /// into edges. Every op names the committed `EnrichmentSchedule` decision
    /// that chose its work id; a call without one refuses
    /// `ENRICHMENT_NOT_SCHEDULED`. The writes commit as one governed
    /// ChangeEnvelope. See [`medulla_types::semantic_enrichment`].
    SemanticEnrich {
        op: Box<medulla_types::semantic_enrichment::SemanticEnrichOp>,
    },
    /// Choose which web search candidates to fetch: canonical-URL and digest
    /// dedupe against each other and the request graph's held Documents,
    /// held-fresh skips, deterministic relevance/rank/freshness scoring and a
    /// fetch budget. Reads only; no model runs. See
    /// [`crate::decision::web_fetch_selection`].
    SelectWebPages {
        request: Box<medulla_decision_outcome_types::decision::web_fetch_selection::SelectWebPagesRequest>,
    },

    // ── Branches (MEDULLA-BRANCH-MERGE-R001) ──
    /// Create one branch of `graph`: one branch registry row, no graph data
    /// copied. `tenant` must be the verified request tenant
    /// (`BRANCH_TENANT_DENIED`). `base_engine_version` defaults to the graph
    /// head and may not exceed it (`BRANCH_BASE_UNKNOWN`). The name matches
    /// `[a-z0-9][a-z0-9._/-]{0,127}` (`BRANCH_NAME_INVALID`); `main` and the
    /// `eg/` prefix are reserved (`BRANCH_NAME_RESERVED`); a name with a row
    /// refuses `BRANCH_EXISTS`. Every refusal writes nothing. See
    /// [`medulla_mutation_types::branch`].
    CreateBranch {
        tenant: String,
        graph: String,
        name: String,
        #[serde(default)]
        base_engine_version: Option<u64>,
    },

    /// Apply one mutation to a branch (MEDULLA-BRANCH-MERGE-R002). The mutation
    /// commits to the branch's own target graph, so `main` and sibling branches
    /// never see it, then one `BranchCommit` is appended to the branch's single
    /// commit chain and the head advances in the same registry transaction.
    /// `tenant` must be the verified request tenant (`BRANCH_TENANT_DENIED`).
    /// `BRANCH_UNKNOWN` and `BRANCH_DELETED` refuse before any graph change, as
    /// does a `mutation` that is not a graph mutation (`BRANCH_WRITE_INVALID`).
    /// A replay under the same idempotency key returns the original receipt.
    BranchWrite {
        tenant: String,
        graph: String,
        branch: String,
        mutation: Box<Method>,
    },

    /// The change feed between two versions of one branch chain
    /// (MEDULLA-BRANCH-MERGE-R006): the entity changes of every commit after
    /// `from_version` (`None` is the empty baseline) up to and including
    /// `to_version` (`None` is the head). One page holds at most
    /// `branch.diff_page_size` entries; `offset` is the first entry of the page.
    /// Refusals: `BRANCH_VERSION_NOT_ON_CHAIN`, `BRANCH_TENANT_DENIED`,
    /// `BRANCH_UNKNOWN`, `BRANCH_DELETED`. Reads only.
    BranchDiff {
        tenant: String,
        graph: String,
        branch: String,
        #[serde(default)]
        from_version: Option<u64>,
        #[serde(default)]
        to_version: Option<u64>,
        #[serde(default)]
        offset: u64,
    },

    /// Merge the `source` branch into the `target` branch of `graph`
    /// (MEDULLA-BRANCH-MERGE-R003). The merge base is the common ancestor of the
    /// two heads with the highest generation. `up_to_date` writes nothing;
    /// `fast_forward` moves the target head to the source head without an entity
    /// scan. `merge_base`, when set, is the base commit the caller planned
    /// against; a different computed base refuses `MERGE_TARGET_STALE`. Heads
    /// with no common ancestor refuse `BRANCH_NO_COMMON_ANCESTOR`.
    /// `tenant` must be the verified request tenant (`BRANCH_TENANT_DENIED`).
    /// Diverged heads merge three-way (MEDULLA-BRANCH-MERGE-R004, R005, R007):
    /// `policy` is the decision policy the conflicts resolve under; unset, the
    /// engine default applies and every conflict stays open
    /// (`CONFLICT_POLICY_MISSING`).
    BranchMerge {
        tenant: String,
        graph: String,
        source: String,
        target: String,
        #[serde(default)]
        merge_base: Option<String>,
        #[serde(default)]
        policy: Option<medulla_agent_types::agent_component::DecisionPolicyRef>,
    },

    /// Read a branch as of one engine version on its chain
    /// (MEDULLA-BRANCH-MERGE-R006). Refusals: `BRANCH_VERSION_NOT_ON_CHAIN`,
    /// `BRANCH_TENANT_DENIED`, `BRANCH_UNKNOWN`, `BRANCH_DELETED`. Reads only.
    BranchReadAt {
        tenant: String,
        graph: String,
        branch: String,
        engine_version: u64,
    },

    /// Submit one source changeset to a branch (MEDULLA-SCM-R002). File bytes
    /// were uploaded first through `BlobBegin`/`BlobChunkPut`/`BlobCommit`; the
    /// request names them by digest. The changeset is the payload of the
    /// branch commit that carries it, appended with the head advance in one
    /// registry transaction. Refusals: `CHANGESET_EMPTY`, `CHANGESET_INVALID`,
    /// `CHANGESET_PARENT_NOT_ON_BRANCH`, `SOURCE_CONFLICT`, `MERGE_BLOB_UNREADABLE`, `BLOB_NOT_FOUND` (and
    /// `BLOB_TOO_LARGE`, `BLOB_DIGEST_MISMATCH`), plus the branch refusals of
    /// `BranchWrite`; every refusal leaves the chain unchanged.
    SubmitChangeset {
        request: Box<medulla_source_types::source_changeset::SubmitChangesetRequest>,
    },

    /// Revert one changeset of a branch (MEDULLA-SCM-R009): the inverse of `changeset` is
    /// appended as one new changeset through the `SubmitChangeset` accept path, and the answer
    /// is that changeset's receipt. A revert already on the chain answers its own receipt, so
    /// the request is idempotent. Refusals: `REVERT_HAS_DEPENDENTS` (a later changeset touches
    /// the same paths: fix forward instead), `REVISION_NOT_ON_CHAIN`, `CHANGESET_INVALID`, plus
    /// those of `SubmitChangeset`; a refusal leaves the chain unchanged.
    RevertChangeset {
        request: Box<medulla_source_types::source_changeset::RevertChangesetRequest>,
    },

    /// Edit code by symbol (MEDULLA-SCM-R013.4): each op names a symbol and its new
    /// text; the engine projects the edit to file bytes, re-parses to confirm the
    /// round trip, then appends one changeset through the `SubmitChangeset` accept
    /// path. Refusals: `EDIT_NO_OPS`, `EDIT_SYMBOL_UNKNOWN`, `EDIT_BASE_STALE`,
    /// `EDIT_OPS_OVERLAP`, `EDIT_BLOB_UNREADABLE`, `EDIT_UNPARSEABLE`,
    /// `EDIT_ROUNDTRIP_MISMATCH`, plus those of `SubmitChangeset`; a refusal writes
    /// no blob and moves no head.
    SubmitSymbolEdit {
        request: Box<medulla_source_types::source_symbol_edit::SymbolEdit>,
    },

    /// Import the first-parent line of a git history into a branch
    /// (MEDULLA-SCM-R010). The version-2 pack was uploaded first through the
    /// blob methods; the request names it by digest and names the commit
    /// `head`. One changeset is appended per commit, against its first parent;
    /// a merge commit is one changeset that stores its full parent list and a
    /// side pack of the objects its other parents bring in. A repeat of the same
    /// `head` writes nothing. Refusals: `GIT_GRAPH_MALFORMED`,
    /// `GIT_MODE_UNSUPPORTED`, `CHANGESET_INVALID`, `BLOB_NOT_FOUND`, plus the
    /// branch refusals of `BranchWrite`; commits appended before a refusal stay.
    ImportGitHistory {
        request: Box<medulla_source_types::source_changeset::ImportGitHistoryRequest>,
    },

    /// Enqueue one validated ingest job on its reserved `jobs.redb` task queue
    /// under the deterministic task id (MEDULLA-INGEST-WORKER-R001.4.1). Scope
    /// `task:enqueue`. A repeat returns the first receipt. Refusals:
    /// `INGEST_JOB_INVALID`, `INGEST_TENANT_MISMATCH`, `INGEST_QUEUE_FULL`,
    /// `UNAVAILABLE` without the `jobs` feature.
    IngestEnqueue {
        envelope: Box<medulla_source_types_machine::ingest_job::IngestJobEnvelope>,
    },

    /// The queued and claimed task count and the oldest age of the verified tenant's ingest
    /// queues (MEDULLA-INGEST-WORKER-R001.11). `queue` `None` reports `ingest` then
    /// `ingest-hydration`; `Some` names one of them and refuses `INVALID_ARGUMENT` for any other
    /// queue. Scope `task:enqueue`. Reads only. `UNAVAILABLE` without the `jobs` feature.
    IngestQueueDepth {
        #[serde(default)]
        queue: Option<String>,
    },

    /// Read the tree of a repository as of one changeset commit
    /// (MEDULLA-SCM-R004): the files `{path, blob_digest, mode}` under `prefix`
    /// at `rev` on `branch`, at most `depth` path segments below the prefix
    /// (`0` is unbounded, the maximum is 64). Replays the chain from the nearest
    /// stored checkpoint. Refusals: `CHANGESET_INVALID`, `REVISION_NOT_ON_CHAIN`,
    /// plus the branch refusals of `BranchReadAt`. Reads only.
    ReadTree {
        request: Box<medulla_source_types::source_changeset::ReadTreeRequest>,
    },

    /// Set one principal's access to the paths of a repository under a prefix
    /// (MEDULLA-SCM-R007). The source methods deny by default; the longest
    /// matching prefix decides. `read` and `write` both false stores an explicit
    /// deny that is never deleted. Refusal: `PATH_GRANT_INVALID`. Needs `graph:admin`.
    SetPathGrant {
        request: Box<medulla_source_types_machine::source_path_grant::SetPathGrantRequest>,
    },

    /// Read the path grants of one principal in the verified tenant
    /// (MEDULLA-SCM-R007.1), on one repository or on every repository. The caller's own
    /// grants need `graph:read`; another principal's need `graph:admin`. A principal with
    /// no grants answers an empty list. Refusal: `PATH_GRANT_INVALID`. Reads only.
    ListPathGrants {
        request: Box<medulla_source_types_machine::source_path_grant::ListPathGrantsRequest>,
    },

    /// Read the history of one path (MEDULLA-SCM-R005.1): the changesets that
    /// touched `path`, newest first, with seq at or below the seq of `rev` on
    /// `branch`. `limit` 0 means 100; the maximum is 1000. Refusals:
    /// `CHANGESET_INVALID`, `REVISION_NOT_ON_CHAIN`, `HISTORY_INDEX_STALE`,
    /// plus the branch refusals of `ReadTree`. Reads only.
    ReadPathHistory {
        request: Box<medulla_source_types::source_changeset::ReadPathHistoryRequest>,
    },

    /// Blame one path (MEDULLA-SCM-R005.2): the runs of consecutive lines of
    /// `path` at `rev` on `branch`, each with the changeset that introduced
    /// it. Refusals: `BLAME_BINARY`, `BLAME_FILE_TOO_LARGE`,
    /// `BLAME_PATH_ABSENT`, plus the refusals of `ReadPathHistory`. Reads only.
    ReadBlame {
        request: Box<medulla_source_types::source_changeset::ReadBlameRequest>,
    },

    /// The next step of a bisect over the gate verdicts of a branch chain
    /// (MEDULLA-SCM-R009): the changeset that needs a `gate_id` verdict, or the
    /// culprit when the failing range is one changeset. `good` is optional.
    /// Refusals: `BISECT_VERDICT_COVERAGE`, `REVISION_NOT_ON_CHAIN`,
    /// `INVALID_ARGUMENT`, plus the branch refusals of `ReadTree`. Reads only.
    BisectStep {
        request: Box<medulla_source_types_machine::source_bisect::BisectStepRequest>,
    },

    // ── Context facts (MEDULLA-DECISION-ENGINE-R152) ──
    /// Cited facts of ranked nodes inside a token budget: for each node id in
    /// the caller's order, the visible literal properties and outgoing edges as
    /// facts that name their source and evidence class. Reads only, through the
    /// caller's graph view, so a hidden node yields no fact. See
    /// [`medulla_decision_types::context_facts`].
    ContextFacts {
        request: medulla_decision_statistical_types::context_facts::ContextFactsRequest,
    },
    // ── Source spans (MEDULLA-DECISION-ENGINE-R153) ──
    /// A bounded line range of one ingested text source, located through the
    /// table of contents `SourceIngest` stored for the document revision.
    /// `line_start` and `line_end` are 1-based and inclusive. Every answer names
    /// the table digest and the source digest. Reads only, through the caller's
    /// graph view. See [`medulla_decision_types::source_toc`].
    ReadSpan {
        document_id: String,
        revision: u64,
        line_start: u64,
        line_end: u64,
    },
    // ── Knowledge atoms (MEDULLA-INGEST-WORKER-R003.3) ──
    /// The knowledge atoms `SourceIngest` stored that answer `query`, best first, inside
    /// `token_budget` words (absent: knob `ingest.context_token_budget`). Each atom names its
    /// provenance key. Reads only, through the caller's graph view, so an atom the caller
    /// cannot see is never selected. See [`medulla_ingestion_types::knowledge_atom`].
    AtomContext {
        query: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token_budget: Option<u64>,
    },
    // ── Graph change feed (MEDULLA-DURABLE-KERNEL-R043.100) ──
    /// One consistent snapshot digest of the request graph, with the cursor
    /// that continues after it (`high_water_cursor`). Reads only, through the
    /// caller's graph view. See [`medulla_mutation_types::graph_change_feed`].
    OpenGraphSnapshot,
    /// The owner's live-graph latency and layout limits, read from engine config
    /// (MEDULLA-DURABLE-KERNEL-R043.100.5). Takes nothing and names no tenant.
    GraphLiveLimits,
    /// One page of committed graph changes after `cursor`, at most `limit`
    /// (1 to 256) scanned events. Delivery is at-least-once under stable ids.
    /// An expired, stale or revoked cursor is refused with a typed code.
    ReadGraphChanges {
        cursor: String,
        limit: u32,
        /// Only the row changes of this user table (MEDULLA-ENGINE-PARITY-R015.2);
        /// absent returns graph changes and the changes of every table the
        /// caller may read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        table: Option<String>,
    },
    // ── Agent bus roster (MEDULLA-DURABLE-KERNEL-R095.1002) ────────────────
    /// Register (replace) one session's participant row on the request
    /// graph's bus. `participant.last_seen_ms` is the request clock. The engine
    /// stamps `participant.tenant` and `principal` from the verified request
    /// context; caller values are overwritten. Needs `bus:write`.
    BusRegister {
        participant: medulla_work_types::agent_bus::BusParticipant,
        #[serde(default)]
        principal: String,
    },
    /// Set one registered session's `last_seen_ms` to `now_ms`. Refuses a
    /// session registered by another principal. Needs `bus:write`.
    BusHeartbeat {
        session_ref: String,
        now_ms: u64,
        #[serde(default)]
        principal: String,
    },
    /// The tenant's participants by `session_ref`, each marked live when
    /// `now_ms - last_seen_ms` is within `bus.participant_ttl_s`. `tenant`
    /// must equal the verified request tenant. Needs `bus:read`.
    BusRoster { tenant: String, now_ms: u64 },
    // ── Meeting transcripts (MEDULLA-MEDIA-VOCAB-R001.101.3 / .4 / .5) ──────
    /// Apply one transcript revision event (`append`, `correct`,
    /// `delete_segment`, `finalize`) to the request graph's meeting transcript
    /// and commit its `TranscriptSegment` nodes and revision node as one
    /// ChangeEnvelope. An exact replay answers the stored revision.
    MeetingTranscriptRevision {
        request: Box<medulla_source_types_machine::meeting_transcript::MeetingTranscriptRevision>,
    },
    /// Cut a bounded summary context from the current finalized transcript and
    /// record one `SummaryContext` node keyed by its digest.
    MeetingSummaryContext {
        request: Box<medulla_source_types_machine::meeting_transcript::MeetingSummaryContextRequest>,
    },
    /// Commit a produced summary: the receipt must match its stored context and
    /// every citation must lie inside a context span.
    MeetingSummaryCommit {
        request: Box<medulla_source_types_machine::meeting_transcript::MeetingSummaryCommitRequest>,
    },
    /// Read the revision events of one meeting transcript after a sequence
    /// cursor, with each event's revision and the seal state
    /// (MEDULLA-MEDIA-VOCAB-R001.101.7). Reads only; an unknown meeting and a
    /// meeting the caller cannot see answer the same empty transcript.
    MeetingTranscriptRead {
        request: Box<medulla_source_types_machine::meeting_transcript::MeetingTranscriptReadRequest>,
    },
    /// Read one stored meeting summary (the named one, else the latest) with
    /// its claims and receipt digests (MEDULLA-MEDIA-VOCAB-R001.101.7). Reads
    /// only; an unknown or unseen summary answers `summary: null`.
    MeetingSummaryGet {
        request: Box<medulla_source_types_machine::meeting_transcript::MeetingSummaryGetRequest>,
    },

    // ── Document delete (MEDULLA-UNIFIED-DATA-PLANE-R651.3..R651.5) ─────────
    /// Delete one RLS-visible Document of the request graph and everything
    /// derived from it (chunks, extracted facts, enrichment records) as one
    /// atomic batch that also writes one content-free `DocumentDeletion`
    /// record. Refuses with `DOCUMENT_NOT_FOUND`, `DOCUMENT_HAS_REFERENCES` or
    /// `CASCADE_TOO_LARGE` and then changes nothing. See
    /// [`medulla_query_types::document_ops`].
    DocumentDelete {
        request: Box<medulla_query_types::document_ops::DocumentDeleteRequest>,
    },

    // ── Data-prep declarations (MEDULLA-INGEST-WORKER-R001.1007/.1008) ──────
    /// Replace one tenant's declaration of a data-prep capability: the
    /// declaration node and its `declares_field` edges commit as one
    /// ChangeEnvelope, an equal content digest writes nothing, and a payload
    /// outside the grammar refuses `DATA_PREP_DECLARATION_INVALID` or
    /// `DATA_PREP_DECLARATION_TOO_LARGE` and changes nothing. See
    /// [`medulla_ingestion_types::data_prep_declaration`].
    DataPrepDeclare {
        request: Box<medulla_ingestion_types::data_prep_declaration::DataPrepDeclareRequest>,
    },
    /// Read one tenant's stored declaration of a data-prep capability
    /// (absent when none was declared), under the caller's row authority.
    DataPrepDeclarationRead {
        request: Box<medulla_ingestion_types::data_prep_declaration::DataPrepDeclarationReadRequest>,
    },
    /// MEDULLA-INGEST-WORKER-R003.17.1: read one stored transcript thread page (text, clocks,
    /// concept links and provenance) of the verified tenant. Needs the stored policy action
    /// `source:transcript:read`, held exactly. Tenant and graph come from verified context only.
    TranscriptRead {
        connector: medulla_types_contract::contract::ResourceId,
        stream: medulla_types_contract::contract::ResourceId,
        session_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after_sequence: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    /// MEDULLA-INGEST-WORKER-R913.1: the classes and properties of the request graph's admitted
    /// ontology that one text unit needs, so the SDK worker's extraction prompt stays small. A
    /// small ontology is returned whole. Scope `source:read`. Reads only. Refusals:
    /// `INVALID_ARGUMENT`, `ONTOLOGY_NOT_ADMITTED`.
    OntologySlice {
        request: Box<medulla_ingestion_types::ingestion_wire::OntologySliceRequest>,
    },
    /// MEDULLA-INGEST-WORKER-R002.11: a deterministic stratified sample of the text units of a
    /// document scope, stored as one `ontology_sample:<id>` node. Scope `source:read`. Refusals:
    /// `INVALID_ARGUMENT`, `SAMPLE_SCOPE_EMPTY`.
    OntologySample {
        request: Box<medulla_ingestion_types::ontology_sample::OntologySampleRequest>,
    },
    /// MEDULLA-INGEST-WORKER-R002.12: a typed revision of a held proposal, stored as a new
    /// proposal that revises the base and is judged like an induced one. Scope
    /// `ontology:propose`. Refusals: `INVALID_ARGUMENT`, `PROPOSAL_UNKNOWN`,
    /// `PROPOSAL_EDIT_INVALID`.
    ProposalRevise {
        request: Box<medulla_ingestion_types::ontology_proposal::ProposalRevision>,
    },
    /// MEDULLA-INGEST-WORKER-R002.13: competency questions run over the sample extraction of a
    /// proposal in its staging graph. Scope `source:read`. Refusals: `INVALID_ARGUMENT`,
    /// `PROPOSAL_UNKNOWN`, `SAMPLE_UNKNOWN`, `CQ_QUERY_INVALID`.
    CompetencyCheck {
        request: Box<medulla_ingestion_types::competency_check::CompetencyCheckRequest>,
    },
    /// MEDULLA-INGEST-WORKER-R921.7: why one fact holds: asserted, entailed or a same-as link,
    /// its confidence, its proof and the source spans at its leaves. Scope `kg:read`. Refusals:
    /// `INVALID_ARGUMENT`, `FACT_NOT_FOUND`.
    ExplainFact {
        request: Box<medulla_query_types::fact_explanation::ExplainFactRequest>,
    },
    /// MEDULLA-INGEST-WORKER-R003.17.1: read the stored evidence of one quarantined batch. Needs
    /// the stored policy action `source:quarantine:read`, held exactly, whatever the caller's
    /// tenant membership.
    QuarantineRead {
        connector: medulla_types_contract::contract::ResourceId,
        stream: medulla_types_contract::contract::ResourceId,
        batch_id: String,
    },

    // ── Memory snapshots (MEDULLA-DURABLE-KERNEL-R085.4) ────────────────────
    /// Read one document's head, or the retained `revision`, with its bytes.
    /// Needs `memory:read`. See [`medulla_mutation_types::memory_sync`].
    ReadMemorySnapshot {
        doc_id: String,
        revision: Option<u64>,
    },
    /// List document heads whose id starts with `prefix`, in `doc_id` order.
    /// `limit` defaults to 50 (maximum 200). Needs `memory:read`.
    ListMemorySnapshots {
        prefix: String,
        limit: Option<u32>,
        cursor: Option<String>,
    },
    /// Observe, submit, resolve or acknowledge one document. The engine fills
    /// `stamp` from the verified request context; a client value is replaced.
    /// A submit over existing content and a resolution that writes a revision
    /// name the memory-change receipts that admit them in
    /// `request.admit_receipt_digests` (MEDULLA-DURABLE-KERNEL-R863). The router
    /// plans the rows against the graph's pre-image and commits them through
    /// [`Method::SyncMemorySnapshotStore`] (MEDULLA-DURABLE-KERNEL-R085.4).
    /// Needs `memory:write`.
    SyncMemorySnapshot {
        request: Box<medulla_mutation_types::memory_sync::SyncRequest>,
        #[serde(default)]
        stamp: Option<medulla_mutation_types::memory_sync::SyncStamp>,
    },
    /// ENGINE-INTERNAL: the durable write of the rows one `SyncMemorySnapshot`
    /// decision planned (head, revision and the `memory_snapshot_synced` outbox
    /// intent). Refused from the wire; the logged method carries the plan, so
    /// replay writes the same rows verbatim and decides nothing
    /// (MEDULLA-DURABLE-KERNEL-R085.4).
    SyncMemorySnapshotStore {
        request: Box<medulla_mutation_types::memory_sync::SyncRequest>,
        plan: Box<medulla_mutation_types::memory_sync::SnapshotPlan>,
    },

    // ── Memory surface (MEDULLA-DECISION-ENGINE-R651.3) ─────────────────────
    /// Store one memory record and its embedding under the verified tenant.
    /// Needs `memory:write`. See [`medulla_work_types::memory`].
    MemoryRemember {
        request: Box<medulla_work_types::memory::MemoryRememberRequest>,
    },
    /// Rank the caller's memory by embedding and keyword relevance inside a
    /// token budget, optionally with session mementos and a consolidation
    /// plan. Reads only. Needs `memory:read`.
    MemoryRecall {
        request: Box<medulla_work_types::memory::MemoryRecallRequest>,
    },
    /// Export the procedural and semantic tiers with a manifest. Reads only.
    /// Needs `memory:read`.
    MemoryExport {
        request: medulla_work_types::memory::MemoryExportRequest,
    },

    // ── Data products (MEDULLA-TYPED-PACKS-R805.1) ──────────────────────────
    /// Register one data product with its contract in the `rbac.redb` policy
    /// store, keyed by tenant and product id. `tenant` must equal the verified
    /// request tenant. See [`medulla_catalog_types::data_product`].
    DataProductRegister {
        tenant: String,
        product: medulla_catalog_source_types::data_product::DataProduct,
        contract: medulla_catalog_source_types::data_product::DataContract,
    },
    /// Open one access request against a registered product (state `pending`).
    AccessRequestOpen {
        tenant: String,
        request: medulla_catalog_source_types::data_product::AccessRequest,
    },
    /// Approve or reject the pending access request of `principal` for `product`.
    AccessRequestDecide {
        tenant: String,
        product: String,
        principal: String,
        approve: bool,
    },
    /// The served engine contract (MEDULLA-CONTRACT-R054): one bounded page of
    /// method descriptors in ascending `id` byte order plus, on the first page,
    /// the scope registry. Scope `contract:read` (user class). `cursor` is the
    /// `id` of the last descriptor of the previous page (at most 128
    /// characters); the page starts at the first `id` strictly greater. `limit`
    /// is 1 to 500, defaulting to 500. Refuses `DESCRIBE_CURSOR_INVALID` and
    /// `DESCRIBE_LIMIT_INVALID`.
    DescribeContract {
        #[serde(default)]
        cursor: Option<String>,
        #[serde(default)]
        limit: Option<u16>,
    },
    /// Read one section of the runtime registries (MEDULLA-OBSERVE-R006.1): requests,
    /// tasks, runtime, locks, readiness, startup, build or events. Scope `observe:read`
    /// (admin class). Pages are ascending by the section's key; `limit` is 1 to 500,
    /// defaulting to 100, and `cursor` is the key of the last row of the previous page.
    /// Refuses `INTROSPECT_LIMIT_INVALID` and `INTROSPECT_CURSOR_INVALID`; an unknown
    /// section is refused at decode.
    Introspect {
        section: medulla_types_contract::introspect::IntrospectSection,
        #[serde(default)]
        limit: Option<u16>,
        #[serde(default)]
        cursor: Option<String>,
    },
    /// Profile the running engine (MEDULLA-OBSERVE-R010.1). Kind `stacks` samples every
    /// thread's stack for `seconds` (1 to 60) and answers folded stacks, each frame naming its
    /// module, build id and offset; kind `task_dump` answers one atomic snapshot of the tasks,
    /// requests, locks and last events. Scope `observe:profile` (admin class); audited. Refuses
    /// `PROFILE_BUSY`, `PROFILE_DURATION_INVALID` and `PROFILE_UNAVAILABLE`.
    Profile {
        kind: medulla_types_contract::introspect::ProfileKind,
        #[serde(default)]
        seconds: u16,
    },
    /// Enqueue one durable task (MEDULLA-DURABLE-KERNEL-R072) into the job store
    /// as a job of family `task.<queue>`. Scope `task:enqueue`. The tenant and
    /// principal come from the verified request; a repeated `idempotency_key` in
    /// the same queue refuses `TASK_DUPLICATE`.
    TaskQueueEnqueue {
        queue: String,
        kind: String,
        payload_ref: String,
        idempotency_key: String,
        #[serde(default = "medulla_work_types::task_queue::default_priority")]
        priority: u8,
        #[serde(default)]
        not_before_ms: u64,
    },
    /// Lease the next ready task of the verified tenant to a worker
    /// (MEDULLA-DURABLE-KERNEL-R072). Scope `task:work`. The claim names no lane
    /// or partition; an unacked lease redelivers after `lease_ms`.
    TaskQueueClaim {
        worker_id: String,
        grant_id: String,
        lease_ms: u64,
    },
    /// Extend the live lease of a claimed task (MEDULLA-DURABLE-KERNEL-R072.1).
    /// Scope `task:work`. The attempt count and the task state do not change.
    TaskQueueRenew {
        task_id: String,
        worker_id: String,
        lease_ms: u64,
    },
    /// Acknowledge a leased task (MEDULLA-DURABLE-KERNEL-R072). Scope
    /// `task:work`. `Succeeded` completes it, `Failed` fails it for good and
    /// `Retry` releases it for redelivery keeping its attempt count.
    TaskQueueAck {
        task_id: String,
        worker_id: String,
        outcome: medulla_work_types::task_queue::TaskOutcome,
        #[serde(default)]
        detail: String,
        /// What a drain page task reports: its record count, the next cursor and its stage
        /// costs (MEDULLA-INGEST-WORKER-R605.2). Absent for every other task.
        #[serde(default)]
        drain: Option<medulla_ingestion_types::ingest_drain::DrainAck>,
    },
    /// Start a chunked drain of one source stream (MEDULLA-INGEST-WORKER-R605.2): answers a
    /// `DrainHandle` at once and enqueues page 0. `mode` is `full`, `delta` or `reconcile`.
    /// Scope `task:enqueue`. Refusals: `INVALID_ARGUMENT`.
    StartSourceDrain {
        connector: String,
        stream: String,
        mode: String,
    },
    /// The totals of one drain of the verified tenant (MEDULLA-INGEST-WORKER-R605.5): pages,
    /// items, the cursor of the next page, the state and the summed stage profile. Reads only.
    /// Scope `task:enqueue`. An unknown drain and another tenant's drain answer alike
    /// (`DRAIN_UNKNOWN`).
    SourceDrainStatus { drain_id: String },
    /// The parked tasks of one ingest queue (MEDULLA-REPO-INGEST-R002.651.3): at most `limit`
    /// (1 to 1000) items, ordered by `parked_at_ms` then `item_id`. Scope `task:work`. Reads only.
    /// Refusal: `DEAD_LETTER_REQUEST_INVALID`.
    DeadLetterList { queue: String, limit: u32 },
    /// Return parked ingest tasks to their queue (MEDULLA-REPO-INGEST-R002.651.3): each becomes
    /// claimable again with zero attempts and its dead-letter row is deleted. Scope `task:work`.
    /// Refusals: `DEAD_LETTER_REQUEST_INVALID` (empty or over 1000 ids) and
    /// `DEAD_LETTER_UNKNOWN_ITEM` (an id names no parked task of the tenant; nothing changes).
    DeadLetterRedrive { item_ids: Vec<String> },
    /// The scheduler policy now in force (MEDULLA-DURABLE-KERNEL-R076.2): the
    /// stored setting, or the startup knob values when none was stored. Scope
    /// `scheduler:admin`.
    GetSchedulerConfig,
    /// Register one worker under the verified principal (MEDULLA-DURABLE-KERNEL-R074.2).
    /// Scope `worker:register`. A live worker id is refused `WORKER_ALREADY_REGISTERED`.
    WorkerRegister {
        registration: medulla_work_types::worker_registry::WorkerRegistration,
    },
    /// Extend the lease of one registered worker (MEDULLA-DURABLE-KERNEL-R074.2). Scope
    /// `worker:register`. An unknown worker is refused `WORKER_UNKNOWN`, an expired one
    /// `WORKER_EXPIRED`, and a worker of another principal `ACCESS_DENIED`.
    WorkerHeartbeat {
        worker_id: String,
    },
    /// Admit one task to a registered worker (MEDULLA-PLACEMENT-R002.4): a slot grant
    /// sized from the engine's own lane load, or a typed refusal. Scope
    /// `worker:register`. A worker of another principal is refused `ACCESS_DENIED`.
    AdmitWorkerTask {
        worker_id: String,
        requested_max: u32,
    },
    /// One page of what the deciding downtime ticks chose and skipped
    /// (MEDULLA-DURABLE-KERNEL-R101.5), newest first: the job types each submitted work
    /// for and the types it skipped, with the reason. `after` is the `next_after` of the
    /// previous page; `limit` is in [1, 100]. Scope `jobs:read`.
    DowntimeSelections {
        #[serde(default)]
        after: Option<String>,
        #[serde(default = "default_downtime_page")]
        limit: u32,
    },
    /// One bounded retention cleanup step over the request graph
    /// (MEDULLA-DURABLE-KERNEL-R700.3), under the policy `MEDULLA_RETENTION_CLEANUP`
    /// names. `dry_run` reports without removing; `cursor` resumes after the
    /// previous step's `next_cursor`. Scope `retention:run`; removals are attributed
    /// to the actor `engine:retention-cleanup`.
    RetentionCleanupRun {
        request: medulla_mutation_types::retention_cleanup::RetentionCleanupRunRequest,
    },
    /// Bind one human-reviewed policy source revision to the head `DecisionPolicy`
    /// component (MEDULLA-SRC-AUTH-R801). Scope `kg:admin`. The binding is the
    /// graph node `policy_source:<policy_iri>`, written only when the head
    /// version, content digest and `content_ref` equal the request; a refusal
    /// (`POLICY_SOURCE_UNREVIEWED`, `POLICY_SOURCE_STALE`,
    /// `POLICY_SOURCE_DIGEST_MISMATCH`) leaves the active policy unchanged.
    PolicySourceBind {
        request: medulla_types_contract::policy_source::PolicySourceBind,
    },
    /// Replace the scheduler policy (MEDULLA-DURABLE-KERNEL-R076.2). Scope
    /// `scheduler:admin`. A setting that fails `SchedulerConfig::validate`
    /// refuses `SCHEDULER_CONFIG_INVALID` and changes nothing; an accepted one
    /// persists and answers the stored policy.
    SetSchedulerConfig {
        config: medulla_work_types::scheduler_config::SchedulerConfig,
    },
    /// MEDULLA-UNIFIED-DATA-PLANE-R029.2: what one table of an attached source is, what joins to
    /// it, which ontology class and application it belongs to, who owns it and what a change
    /// to it reaches. `source_id` names a source the caller registered (another owner's source
    /// reads as absent), `schema` and `object` name the table, and `intent` names the part the
    /// caller needs. Read only. Refuses `SCHEMA_CONTEXT_SOURCE_UNKNOWN`,
    /// `SCHEMA_CONTEXT_TABLE_UNKNOWN`, and for the intent `ontology` `SCHEMA_CONTEXT_UNMAPPED`
    /// and `SCHEMA_CONTEXT_CLASS_AMBIGUOUS`; it never answers a default.
    SchemaContext {
        source_id: String,
        schema: String,
        object: String,
        intent: medulla_catalog_types::schema_context::SchemaContextIntent,
    },
    /// MEDULLA-DURABLE-KERNEL-R878: the served completion barrier. Answers once the named
    /// asynchronous work has settled, so a caller never sleeps and polls. `resource` is
    /// `graph:<name>` (the committed-change watermark of a graph the caller may read) or
    /// `catalog:<source>` (0 until the catalog probe of a source the caller registered has
    /// settled, then 1); `at_least` is the watermark to wait for; `deadline_ms` is the longest
    /// wait, measured on the engine clock. The answer carries the watermark held when the wait
    /// ended and whether it reached `at_least`. A read; writes nothing. Refuses
    /// `INVALID_ARGUMENT` for a resource that names neither kind.
    AwaitWatermark {
        resource: String,
        at_least: u64,
        deadline_ms: u64,
    },

    /// Store one run-bound visual observation (MEDULLA-ORCH-VOCAB-R810). The record names the
    /// caller's tenant and a run the tenant holds, or the write refuses `OBSERVATION_SCOPE_UNKNOWN`;
    /// an invalid envelope refuses `OBSERVATION_INVALID`; an id stored with another content
    /// digest refuses `OBSERVATION_CONFLICT`. Writes one node through the graph gateway.
    PutObservation {
        observation: medulla_work_types_orchestration::orchestration::visual_observation::VisualObservation,
    },
    /// One semantic search over the caller's bookmarks, on one pinned index and graph snapshot
    /// (MEDULLA-MEDIA-VOCAB-R001.102.2). A read; nothing is committed.
    BookmarkSemanticSearch {
        request: Box<medulla_types_contract::bookmark_query::BookmarkSemanticSearchRequest>,
    },
    /// The stored explanation of one code symbol at one repository revision
    /// (MEDULLA-MEDIA-VOCAB-R001.103). A read of `CodeExplanation` records; nothing is committed.
    CodeExplanationRead {
        request: Box<medulla_types::code_explanation::CodeExplanationReadRequest>,
    },
    /// One page of the execution notes of a stored explanation, ascending by sequence
    /// (MEDULLA-MEDIA-VOCAB-R001.103).
    CodeExplanationNotes {
        request: Box<medulla_types::code_explanation::CodeExplanationNotesRequest>,
    },
    /// The latest stored skill sequence of each named executor (MEDULLA-MEDIA-VOCAB-R001.104).
    DesignSkillSequenceRead {
        request: Box<medulla_types::design_read::DesignSkillSequenceReadRequest>,
    },
    /// One stored design artifact by reference (MEDULLA-MEDIA-VOCAB-R001.104).
    DesignArtifactRead {
        request: Box<medulla_types::design_read::DesignArtifactReadRequest>,
    },
    /// The authorized relations among bookmark nodes, read at one pinned graph snapshot
    /// (MEDULLA-MEDIA-VOCAB-R001.102.3). A read; nothing is committed.
    BookmarkRelations {
        request: Box<medulla_types_contract::bookmark_query::BookmarkRelationsRequest>,
    },
        ] }
    };
}

pub(crate) use __eg_method_chunk_11;
