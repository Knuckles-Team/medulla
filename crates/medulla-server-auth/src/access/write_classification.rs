//! Graph write-access classification: whether a graph-targeted method needs
//! Write or only Read access. Split by surface so each classifier stays small.
//!
//! # EH-316/EH-319: wire-unconditional `Method` variants vs. this crate's own facade features
//!
//! `medulla-capabilities` (linked whenever this root crate's `server` feature is on
//! -- see its own Cargo.toml doc comment) forces most `medulla-types` feature flags
//! on UNCONDITIONALLY for its exhaustive policy ledger, including `query`,
//! `graphql`, `broker`, `blob`, `kv`, `sqlite-file`, `mining`, `graphlearn` and
//! `ml-pipeline`. That means the `Method` variants those `medulla-types` features
//! gate (`Sql`'s siblings `SqlSourceBatch`/`GraphQl`, the whole Broker family,
//! `KvPut`/`KvDelete`/`KvCas`, `ImportSqliteFile`, every `Mine*`/`GraphLearn*`/
//! `MiningPipeline*` variant, ...) exist in ANY `server` build -- including
//! `--no-default-features --features server` -- regardless of whether THIS
//! root crate's own same-named facade feature (which additionally gates the
//! real handler/dependency, e.g. `dep:medulla-query`) is enabled.
//!
//! Gating a classification arm below behind this crate's own facade feature
//! was therefore wrong for every one of those methods: under a slim build the
//! arm silently disappeared and the method fell through to the default `Read`
//! classification, independent of what it actually does. `requires_write`
//! feeds the QoS admission pool AND the graph Read/Write ACL gate
//! (`graph_op_access_level`), both BEFORE any handler gets a chance to refuse
//! an unbuilt method as "not built" -- so a wrong `Read` here is a real
//! authorization mis-classification, not just a cosmetic one, even though the
//! not-built handler happens to make it unreachable today. The fix mirrors the
//! established `canonical.rs` "wire-unconditional" pattern: classify by the
//! `Method` variant/field, not by this crate's facade feature, wherever the
//! classification itself needs no dependency the facade feature would pull in.
//!
//! The three query-LANGUAGE surfaces (`Sql`/`CypherQuery`/`GraphQl`) are
//! different: classifying them by parsing the query text genuinely needs the
//! optional parser crate (`medulla-query`/`medulla-graphql`), which only links when this
//! crate's OWN `query`/`cypher`/`graphql` feature is on. When that parser is
//! not compiled in, this module fails CLOSED to `true` (Write) rather than
//! guessing `false` (Read): the caller still cannot mutate anything (the
//! handler refuses the method as not-built either way), but the ACL/QoS
//! decision is never silently wrong about what kind of request this is.
//!
//! `modality-serving` is NOT in `medulla-capabilities`'s forced list (it has its
//! own mirrored lockstep feature there instead, like `jobs`/`statechart`), so
//! `Method::ServedModality` genuinely does not exist without this crate's own
//! `modality-serving` feature; that one arm keeps its cfg gate.
use medulla_isolation::isolation::AccessLevel;
use medulla_protocol_types::protocol::CypherMode;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types::protocol::MethodWriteFamily;

/// The operation-conditional agent-layer and semantic-index surfaces.
fn requires_write_agent_surface(method: &Method) -> Option<bool> {
    // MEDULLA-TYPED-PACKS-R805.1: data-product and access-request policy writes.
    if matches!(
        method,
        Method::DataProductRegister { .. }
            | Method::AccessRequestOpen { .. }
            | Method::AccessRequestDecide { .. }
    ) {
        return Some(true);
    }
    // Agent Library is a runtime-conditional native ControlPlane surface:
    // publish/retire commit durable owner rows, while current/history/status
    // are authenticated tenant-bound snapshots and must remain reads.
    if let Method::AgentLibrary { op } = method {
        return Some(matches!(
            op,
            medulla_agent_types::agent_library::AgentLibraryOp::Publish { .. }
                | medulla_agent_types::agent_library::AgentLibraryOp::Retire { .. }
        ));
    }
    // Agent graphs are the same runtime-conditional shape. `is_mutation` lives
    // on the op itself so this classifier and the capability policy cannot
    // drift apart about which operations write.
    if let Method::AgentGraph { op } = method {
        return Some(op.is_mutation());
    }
    if let Method::AgentComponent { op } = method {
        return Some(op.is_mutation());
    }
    // Concept ids and lineage edges: `Read` is a snapshot, the rest write.
    if let Method::ConceptLineage { op } = method {
        return Some(op.is_mutation());
    }
    // Agent templates, likewise. `Instantiate` is a READ here because it is
    // one: it binds parameters and hands back a draft. The `AgentLibrary`
    // publish that stores the resulting instance is a separate method and
    // carries the write on its own.
    if let Method::AgentTemplate { op } = method {
        return Some(op.is_mutation());
    }
    // The semantic index's S1-S6 queue is the same runtime-conditional shape,
    // and the same rule applies: `is_mutation` lives on the op, so this
    // classifier and `medulla_capabilities::semantic_index_policy` cannot disagree.
    // Three of its reads-by-name are writes -- subscribing a consumer, claiming
    // leases, and replaying an already-committed S1 all advance durable rows --
    // and the op is the one place that fact is recorded.
    if let Method::SemanticIndex { op } = method {
        return Some(op.is_mutation());
    }
    None
}

/// Decision and catalog-administration surfaces whose read/write split lives
/// on their own ops.
///
/// Each method delegates to `is_mutation()` on the op,
/// so this file and the capability ledger cannot drift apart about an
/// operation. `ConnectorPack.status`, `DecisionFit.status`,
/// `DecisionEval.status`, `MutationOutbox.status` and
/// `MutationOutbox.dead_letters` are genuinely reads; everything else writes.
fn requires_write_decision_surface(method: &Method) -> Option<bool> {
    match method {
        Method::ConnectorPack { op } => Some(op.is_mutation()),
        Method::DecisionFit { op } => Some(op.is_mutation()),
        Method::Claims { op } => Some(op.is_mutation()),
        Method::Loops { op } => Some(op.is_mutation()),
        Method::FeatureLedger { op } => Some(op.is_mutation()),
        Method::BeliefRevise { .. } => Some(true),
        Method::DecisionLog { op } => Some(op.is_mutation()),
        // MEDULLA-DECISION-ENGINE-R702.3: `Record` writes; `Nearest` and `Get` read.
        Method::CorrectionRecord { op } => Some(op.is_mutation()),
        // MEDULLA-DECISION-ENGINE-R701.3: `Get` reads; `Ingest` and `MarkAddressed` write.
        Method::FailureIngest { op } => Some(op.is_mutation()),
        // MEDULLA-DECISION-ENGINE-R708.3: `Get` and `List` read; `Raise` and `Resolve` write.
        Method::KnowledgeFlag { op } => Some(op.is_mutation()),
        // MEDULLA-DECISION-ENGINE-R709.3: `Inputs` and `Metrics` read; `Propose` and `Status` write.
        Method::KnowledgeCuration { op } => Some(op.is_mutation()),
        // MEDULLA-DECISION-ENGINE-R710.3: `Group` and `Get` read; `Report` and `Transition` write.
        Method::FrictionReport { op } => Some(op.is_mutation()),
        // MEDULLA-DECISION-ENGINE-R713.3: only `Ingest` writes.
        Method::SkillTelemetry { op } => Some(op.is_mutation()),
        // MEDULLA-DECISION-ENGINE-R801.8: append and put_price both write.
        Method::Usage { op } => Some(op.is_mutation()),
        // MEDULLA-DECISION-ENGINE-R160.3: a publication writes its receipt.
        Method::PublishSkillPackage { .. } => Some(true),
        Method::DecisionEval { op } => Some(op.is_mutation()),
        Method::MutationOutbox { op } => Some(op.is_mutation()),
        Method::EdgeIndex { op } => Some(op.is_mutation()),
        Method::WorkflowRegistry { op } => Some(op.is_mutation()),
        Method::AssistantProfile { op } => Some(op.is_mutation()),
        Method::ObservationState { op } => Some(op.is_mutation()),
        Method::HarnessEdit { op } => Some(op.is_mutation()),
        // MEDULLA-DECISION-ENGINE-R651.3: a remember writes one node; recall and export read.
        Method::MemoryRemember { .. } => Some(true),
        Method::MemoryRecall { .. } | Method::MemoryExport { .. } => Some(false),
        // MEDULLA-DECISION-ENGINE-R617.9: every participant operation writes.
        Method::Participant { .. } => Some(true),
        // MEDULLA-DECISION-ENGINE-R655.4: every participant read answers from the graph.
        Method::ParticipantRead { .. } => Some(false),
        Method::SchemaProjections { op } => Some(op.is_mutation()),
        Method::DomainPack { op } => Some(op.is_mutation()),
        Method::FleetCatalog { op } => Some(op.is_mutation()),
        Method::PolicyEvolution { op } => Some(op.is_mutation()),
        _ => None,
    }
}

fn requires_write_back_surface(method: &Method) -> Option<bool> {
    match method {
        Method::WriteBack { op } => Some(op.is_mutation()),
        _ => None,
    }
}

/// EH-280 — `IndexRepository` commits its branch-aware projection only
/// when the batch carries a scope; an unscoped batch is a stateless parse.
fn requires_write_ingestion_surface(method: &Method) -> Option<bool> {
    match method {
        Method::IndexRepository { scope, .. } => Some(scope.is_some()),
        _ => None,
    }
}

fn requires_write_native_surface(method: &Method) -> Option<bool> {
    // The fleet registry page is a forced-`__commons__`, RLS-projected read.
    // Keep it explicit even though the classifier's default is read so a later
    // family-wide rule cannot silently promote it to write admission.
    if matches!(method, Method::ListRegisteredServers { .. }) {
        return Some(false);
    }
    // `modality-serving` genuinely does not exist without this crate's own
    // feature (see the module doc); this is the one arm here that keeps its
    // cfg gate.
    #[cfg(feature = "modality-serving")]
    if let Method::ServedModality { op } = method {
        return Some(op.mutates());
    }
    // `AddTriples` / `RemoveTriples` / `DropNamedGraph` mutate the target
    // graph's RDF content (CONCEPT:MEDULLA-KG.ontology.kg-native-rdf-sparql / MEDULLA-017).
    // Wire-unconditional (see module doc): no cfg gate.
    if matches!(
        method,
        Method::AddTriples { .. } | Method::RemoveTriples { .. } | Method::DropNamedGraph
    ) {
        return Some(true);
    }
    // Key→Value mutations (CONCEPT:MEDULLA-KG.storage.namespaced-kv-surface). KV is namespace-scoped (NOT
    // graph-scoped) and self-routes BEFORE `dispatch_graph_op`, so this classifier is
    // not on the KV routing path — but it is the canonical read/write classifier, so
    // `KvPut`/`KvDelete`/`KvCas` are recorded here as writes (`KvGet`/`KvScan` read).
    // Wire-unconditional (see module doc): no cfg gate.
    if matches!(
        method,
        Method::KvPut { .. }
            | Method::KvDelete { .. }
            | Method::KvCas { .. }
            | Method::KvDeclareNamespace { .. }
    ) {
        return Some(true);
    }
    // Wire-unconditional (see module doc): no cfg gate.
    if matches!(method, Method::ImportSqliteFile { .. }) {
        return Some(true);
    }
    // Wire-unconditional (see module doc): no cfg gate.
    if matches!(method, Method::SqlSourceBatch { .. }) {
        return Some(true);
    }
    // Message-broker admin + publish (CONCEPT:MEDULLA-KG.compute.message-broker-exchanges) all mutate the
    // control graph's exchange/binding/message nodes, so they classify as writes (Write
    // access + WAL record). Consume/ack ride `ClaimNext`/`CompareAndSetNodeFields`,
    // already classified below.
    //
    // Broker policy extensions (CONCEPT:MEDULLA-KG.compute.dead-letter-queues..280) mutate
    // policy/message/dead-letter/claim state. L10 (MEDULLA-P0-6 security finding): the
    // streams (CONCEPT:MEDULLA-KG.compute.replayable-append-log) and tag-addressed
    // publisher-confirm/consumer-ack family
    // (CONCEPT:MEDULLA-KG.compute.publisher-confirms-consumer-qos) mutate the SAME Outbox
    // control-graph state as the ops above, so the ACL-write and durability
    // classifications agree exactly. Wire-unconditional (see module doc): no cfg
    // gate (EH-316/EH-319: previously gated behind this crate's own `broker`
    // feature, which silently misclassified the whole Broker family as Read
    // under a `broker`-off `server` build even though the variants exist).
    if matches!(method.write_family(), Some(MethodWriteFamily::Broker)) {
        return Some(true);
    }
    None
}

fn requires_write_query_surface(method: &Method) -> Option<bool> {
    // Query-surface writes (CONCEPT:MEDULLA-KG.query.mirrors-pgwire): the `Sql`/`CypherQuery`/`GraphQl` variants
    // are wire-unconditional (see module doc) and carry a query STRING, so
    // whether they mutate the graph depends on the statement, not the
    // variant. Parse just enough to classify when this crate's own parser
    // feature is compiled in; a write needs Write access and (post-success)
    // the dispatch shell's `mark_dirty` so the next checkpoint persists it. A
    // read (or an unparseable statement — the handler surfaces the parse
    // error) stays Read. When the parser feature is NOT compiled in, classify
    // as a write (fail closed): the method variant still exists and still
    // reaches this classifier before the handler's not-built refusal, so
    // guessing Read here would be an ACL mis-classification, not merely an
    // unreachable branch.
    if let Method::Sql { query, .. } = method {
        return Some(classify_sql_write(query));
    }
    if let Method::CypherQuery { query, mode, .. } = method {
        return Some(classify_cypher_write(query, *mode));
    }
    if let Method::GraphQl { query, .. } = method {
        return Some(classify_graphql_write(query));
    }
    None
}

#[cfg(feature = "query")]
fn classify_sql_write(query: &str) -> bool {
    super::sql_is_write(query)
}

#[cfg(not(feature = "query"))]
fn classify_sql_write(_query: &str) -> bool {
    true
}

#[cfg(feature = "cypher")]
fn classify_cypher_write(query: &str, mode: CypherMode) -> bool {
    match medulla_cypher::cypher::classify_cypher(query) {
        Ok(medulla_cypher::cypher::CypherStatementKind::Read) => false,
        Ok(medulla_cypher::cypher::CypherStatementKind::Write) => true,
        // The dispatcher rejects parser errors and mode mismatches before
        // authorization. Until then, preserve the caller's more restrictive
        // declaration rather than accidentally admitting a declared write to
        // the reserved read lane.
        Err(_) => matches!(mode, CypherMode::Write),
    }
}

#[cfg(not(feature = "cypher"))]
fn classify_cypher_write(_query: &str, mode: CypherMode) -> bool {
    // No parser compiled in: preserve the caller's own declared mode (the
    // same fail-closed behavior as the parse-error arm above) rather than
    // guessing Read.
    matches!(mode, CypherMode::Write)
}

#[cfg(feature = "graphql")]
fn classify_graphql_write(query: &str) -> bool {
    super::graphql_is_mutation(query)
}

#[cfg(not(feature = "graphql"))]
fn classify_graphql_write(_query: &str) -> bool {
    true
}

fn requires_write_mining_surface(method: &Method) -> Option<bool> {
    // Data mining (CONCEPT:MEDULLA-KG.mining.frequent-itemset-mining / dbscan-density /
    // isolation-forest): only a write when it writes back the mined
    // `:AssociationRule` / `:Cluster` / `:Anomaly` nodes; a pure query
    // (writeback=false) reads its rows off an off-lock snapshot.
    // Wire-unconditional (see module doc): `medulla-capabilities` forces
    // `medulla-types/mining` on unconditionally, so no cfg gate here.
    if let Method::MineAssociate { writeback, .. }
    | Method::MineCluster { writeback, .. }
    | Method::MineAnomaly { writeback, .. }
    | Method::MineClassifyPredict { writeback, .. }
    | Method::MineReduce { writeback, .. }
    | Method::MineSequence { writeback, .. }
    | Method::MineForecast { writeback, .. } = method
    {
        return Some(*writeback);
    }
    // MineText: writeback only mutates for lda/nmf (their :Topic nodes) — tfidf
    // is always read-only regardless of the flag (the handler ignores it too).
    if let Method::MineText {
        writeback,
        algorithm,
        ..
    } = method
    {
        return Some(
            *writeback
                && !matches!(
                    algorithm,
                    medulla_protocol_types::protocol::TextAlgorithm::Tfidf
                ),
        );
    }
    // MineSubgraph: writeback only mutates for gspan (its :FrequentSubgraph
    // nodes) — motif is always read-only (a pure census, no patterns to write).
    if let Method::MineSubgraph {
        writeback,
        algorithm,
        ..
    } = method
    {
        return Some(
            *writeback
                && !matches!(
                    algorithm,
                    medulla_protocol_types::protocol::SubgraphAlgorithm::Motif
                ),
        );
    }
    // Classification FIT is read-only (returns a model blob; no graph mutation).
    if matches!(method, Method::MineClassifyFit { .. }) {
        return Some(false);
    }
    // Residual insight/mining families (CONCEPT:MEDULLA-KG.mining.entity-resolution /
    // causal-impact / process-mining / root-cause / risk-propagation /
    // ontology-gap / retrieval-quality / community-writeback): only a write when
    // it writes back the family's typed nodes; a pure query (writeback=false)
    // reads its rows off an off-lock snapshot, mirroring the mining family above.
    if let Method::MineEntityResolve { writeback, .. }
    | Method::MineCausalImpact { writeback, .. }
    | Method::MineProcess { writeback, .. }
    | Method::MineRootCause { writeback, .. }
    | Method::MineRiskPropagation { writeback, .. }
    | Method::MineOntologyGap { writeback, .. }
    | Method::MineRetrievalQuality { writeback, .. }
    | Method::MineCommunity { writeback, .. } = method
    {
        return Some(*writeback);
    }
    None
}

fn requires_write_learning_surface(method: &Method) -> Option<bool> {
    // Graph learning (CONCEPT:MEDULLA-KG.graphlearn.link-predictor): only a write when it
    // writes back the `:EdgeFunction` / `:PredictedEdge` nodes; a pure fit/predict
    // (writeback=false) reads its rows off an off-lock snapshot.
    // Wire-unconditional (see module doc): `medulla-capabilities` forces
    // `medulla-types/graphlearn` on unconditionally, so no cfg gate here.
    if let Method::GraphLearnFit { writeback, .. } | Method::GraphLearnPredict { writeback, .. } =
        method
    {
        return Some(*writeback);
    }
    // ML pipeline (CONCEPT:MEDULLA-KG.mining.ml-pipeline): Train/Predict mutate only when
    // their `writeback` writes back the `:Model` / `:Prediction` nodes; Evaluate and
    // Compare are pure reads (they fall through to `false`).
    // Wire-unconditional (see module doc): `medulla-capabilities` forces
    // `medulla-types/ml-pipeline` on unconditionally, so no cfg gate here.
    if let Method::MiningPipelineTrain { writeback, .. }
    | Method::MiningPipelinePredict { writeback, .. } = method
    {
        return Some(*writeback);
    }
    // Serve ALWAYS writes the `:ServedModel` pointer (deploy the version).
    if matches!(method, Method::MiningPipelineServe { .. }) {
        return Some(true);
    }
    None
}

/// The right a method needs to the graph it runs on.
pub fn graph_op_access_level(method: &Method) -> AccessLevel {
    // TsAppend used to self-route before this boundary, which accidentally classified
    // it as neither a graph read nor write. It is now graph-scoped and requires the
    // same Write ACL as every other mutation; so do the other two `series.redb`
    // mutations, TsEvict/TsDeleteSeries (retention) -- a Read-only caller must not be
    // able to evict points or delete a whole series any more than they could append
    // to one. All other Ts methods (including the read-only TsListSeries enumeration)
    // require only Read.
    if requires_write(method)
        || matches!(
            method,
            Method::TsAppend { .. }
                | Method::TsEvict { .. }
                | Method::TsDeleteSeries { .. }
                | Method::TsDefineSeries { .. }
                | Method::TsDefineStateSpace { .. }
        )
    {
        AccessLevel::Write
    } else {
        AccessLevel::Read
    }
}

/// Whether a graph-targeted method mutates the target graph (Write) or only
/// reads from it (Read). Native ControlPlane surfaces such as Agent Library
/// can be operation-conditional: its publish/retire writes are distinct from
/// the current/history/status read sub-operations. Pure-compute methods
/// (finance, datascience, parse) never touch graph state and classify as Read.
pub fn requires_write(method: &Method) -> bool {
    #[cfg(feature = "security")]
    if matches!(
        method,
        Method::AuditAppend { .. } | Method::ObserverAppend { .. }
    ) {
        return true;
    }
    /// The runtime-conditional classifiers, in resolution order. A table rather
    /// than a chain of `if let`s so a sixth surface is one entry rather than
    /// one more branch in this function.
    const CONDITIONAL: &[fn(&Method) -> Option<bool>] = &[
        requires_write_agent_surface,
        requires_write_decision_surface,
        requires_write_back_surface,
        requires_write_ingestion_surface,
        requires_write_native_surface,
        requires_write_query_surface,
        requires_write_mining_surface,
        requires_write_learning_surface,
    ];
    if let Some(result) = CONDITIONAL.iter().find_map(|classify| classify(method)) {
        return result;
    }
    // Agent-memory / scene-graph / trajectory mutations (CONCEPT:MEDULLA-KG.memory.medulla-batch-decay-caller):
    // each writes nodes/edges (summaries, semantic nodes, decay/evict
    // bookkeeping, scene objects, trajectories/steps) → Write access + WAL
    // record. The paired reads (SummaryChildren/SummariesAtLevel/
    // WorldTransform/SceneChildren/DiscountedReturn/BestTrajectory) stay Read.
    matches!(
        (method.write_family(), method),
        (
            Some(
                MethodWriteFamily::GraphElement
                    | MethodWriteFamily::WorkItemSubmission
                    | MethodWriteFamily::CapacityLease
                    | MethodWriteFamily::WorkItemLease
                    | MethodWriteFamily::WorkItemResource
                    | MethodWriteFamily::MemoryScene
            ),
            _
        ) | (
            _,
            Method::BeginTxn { .. }
                | Method::Rollback { .. }
                | Method::ClearGraph
                | Method::AddEmbedding { .. }
                | Method::DeclareEmbeddingSpace { .. }
                | Method::PruneByLifecycle { .. }
                | Method::DecaySweep { .. }
                | Method::TouchNodes { .. }
                | Method::FromMsgpack { .. }
                | Method::ClearLedger
                | Method::ApplyLedger { .. }
                | Method::CompactNodesByType { .. }
                | Method::RunDatalogReasoning { .. }
                | Method::RunTemporalRules { .. }
                | Method::ApplyChangeEnvelope { .. }
                | Method::ApplyChangeEnvelopes { .. }
                | Method::ApplyChangeEnvelopeDraft { .. }
                | Method::ApplyChangeEnvelopeDrafts { .. }
                | Method::SourceIngest { .. }
                | Method::EnrichDocument { .. }
                // MEDULLA-INGEST-WORKER-R002.11 to R002.13: each commits its own envelope.
                | Method::OntologySample { .. }
                | Method::ProposalRevise { .. }
                | Method::CompetencyCheck { .. }
                // MEDULLA-DURABLE-KERNEL-R877.4: an import writes graphs; an export reads.
                | Method::BundleImport { .. }
                | Method::SemanticEnrich { .. }
                | Method::MeetingSummaryCommit { .. }
                | Method::MeetingSummaryContext { .. }
                | Method::MeetingTranscriptRevision { .. }
                | Method::DocumentDelete { .. }
                | Method::VerifyIngestReadback { .. }
                | Method::DataPrepDeclare { .. }
                | Method::LineageIngest { .. }
                | Method::TelemetryDerive { .. }
                // MEDULLA-UNIFIED-DATA-PLANE-R760.3: incident writes.
                | Method::IncidentRecordAnomaly { .. }
                | Method::IncidentCorrelate { .. }
                | Method::IncidentSetStatus { .. }
                // MEDULLA-UNIFIED-DATA-PLANE-R762.3: the quality rule write.
                | Method::QualityRulePut { .. }
                // MEDULLA-TYPED-PACKS-R652.3: the classification claim ops.
                | Method::ClassificationClaim { .. }
                // MEDULLA-TYPED-PACKS-R801.3: the glossary ops.
                | Method::Glossary { .. }
                // MEDULLA-TYPED-PACKS-R802.3: the stewardship ops.
                | Method::Stewardship { .. }
                // MEDULLA-IDENTITY-R753: the credential receipt.
                | Method::CredentialReceipt { .. }
                // MEDULLA-TYPED-PACKS-R109.3: the dashboard ops.
                | Method::DashboardAsset { .. }
                // MEDULLA-SDLC-R002.3: release and deployment records.
                | Method::RecordRelease { .. }
                | Method::RecordGateVerdict { .. }
                | Method::RecordDeployment { .. }
                // MEDULLA-SDLC-R002.7: the deploy record of one applied plan.
                | Method::DeployRecordPut { .. }
                // MEDULLA-DECISION-ENGINE-R901, MEDULLA-UNIFIED-DATA-PLANE-R790.
                | Method::GoalControl { .. }
                | Method::ConnectorRunRecord { .. }
                // MEDULLA-UNIFIED-DATA-PLANE-R791.
                | Method::SourceConnectionControl { .. }
                | Method::SourceMappingControl { .. }
                | Method::GoalPut { .. }
                | Method::ProjectModeSet { .. }
                | Method::ProposalPut { .. }
                | Method::LandingPolicyPut { .. }
                | Method::PutObservation { .. }
                | Method::DeliveryOpen { .. }
                | Method::DeliveryFeedback { .. }
                | Method::DeliveryReport { .. }
                | Method::DeliveryStop { .. }
                | Method::DeliveryRetry { .. }
                | Method::DeliveryRespond { .. }
                | Method::TriageDefect { .. }
                | Method::SchemaRepairPropose { .. }
                | Method::SchemaRepairApprove { .. }
                | Method::FileDefect { .. }
                | Method::TransitionDefect { .. }
                | Method::ProposalDecide { .. }
                // MEDULLA-UNIFIED-DATA-PLANE-R700.3: action registration and submission.
                | Method::ActionRegister { .. }
                | Method::ActionSubmit { .. }
                | Method::Reconcile { .. }
                | Method::ApplyMutation { .. }
                // MEDULLA-FEDERATED-QUERY-R747.3: the staged bulk RDF write.
                | Method::RdfStageChunk { .. }
                | Method::RdfStageCommit { .. }
                | Method::ApplyMultisigMutation { .. }
                // X5-enforce (CONCEPT:MEDULLA-KG.ontology.rdf-update-guard): configuring the ICV
                // shapes for a graph is a security-relevant operation. Its
                // `security:admin` capability is enforced before this graph Write check;
                // the graph ACL then binds that admin operation to its authorized route.
                | Method::IcvConfigure { .. }
                // X9: attaching, replacing or detaching a schema source
                // changes what the graph's own data is validated against, so
                // it is a graph write for the same reason IcvConfigure is.
                | Method::GraphSchema { .. }
                // RF-ADR-010: committing a decision record writes one
                // component revision into the agent-library owner.
                | Method::DecisionCommit { .. }
                // MEDULLA-BRANCH-MERGE-R001: one branch registry row.
                | Method::CreateBranch { .. }
                // MEDULLA-SCM-R007: one path grant row in the branch registry.
                | Method::SetPathGrant { .. }
                // MEDULLA-BRANCH-MERGE-R002: a branch-scoped mutation.
                | Method::BranchWrite { .. }
                // MEDULLA-BRANCH-MERGE-R003: a merge moves a branch head.
                | Method::BranchMerge { .. }
                // MEDULLA-SCM-R002: a source changeset on a branch.
                | Method::SubmitChangeset { .. }
                // MEDULLA-SCM-R009: a revert lands one inverse changeset.
                | Method::RevertChangeset { .. }
                // MEDULLA-SCM-R010: the first-parent line of a git history on a branch.
                | Method::ImportGitHistory { .. }
                // MEDULLA-SCM-R013.4: a symbol edit lands one source changeset.
                | Method::SubmitSymbolEdit { .. }
                | Method::DeleteGraph { .. }
                | Method::ClaimNext { .. }
                | Method::MintWorkItemClaimCapability { .. }
                // MEDULLA-FEDERATED-QUERY-R701.3: the artifact node and its refresh records.
                | Method::LiveArtifactPut { .. }
                | Method::LiveArtifactRefresh { .. }
                // MEDULLA-FEDERATED-QUERY-R708.3: the stored-query record and its materialized result.
                | Method::StoredQueryPut { .. }
                // MEDULLA-FEDERATED-QUERY-R708.12: the tombstone on the name's head node.
                | Method::StoredQueryRetire { .. }
                | Method::ApproveEntityLink { .. }
                // MEDULLA-FEDERATED-QUERY-R039.2.5: the encoded-document node and its index head.
                | Method::EncodeDocument { .. }
                | Method::StoredQueryCall { .. }
                // MEDULLA-FINANCE-PRIMITIVES-R004.3.2: finance records, alerts and
                // factor records commit graph nodes through the gateway.
                | Method::FinanceRecordPut { .. }
                | Method::FinanceAlertRaise { .. }
                | Method::FinanceFactorRecord { .. }
                | Method::FinanceReceiptTransition { .. }
                // MEDULLA-FINANCE-PRIMITIVES-R015.1: order proposal snapshots,
                // pointers and receipts commit graph nodes through the gateway.
                | Method::FinanceOrderStage { .. }
                | Method::FinanceOrderPromote { .. }
                // MEDULLA-FEDERATED-QUERY-R058.7: a certified NL correction commits one node.
                | Method::NlQueryCorrect { .. }
                // MEDULLA-CQ-ORCH-R705.6: the architecture import commits graph nodes.
                | Method::ArchitectureModelImport { .. }
                // MEDULLA-CQ-ORCH-R700.3: the process compile commits the workflow version.
                | Method::ProcessCompile { .. }
                | Method::ProcessModelImport { .. }
                | Method::ProcessDocumentImport { .. }
                // MEDULLA-ORCH-VOCAB-R009.101.1: a session batch commits index nodes.
                | Method::IndexHarnessSessionBatch { .. }
                // MEDULLA-SRC-AUTH-R012.6: the source sync commits graph nodes.
                | Method::SourceSync { .. }
                // MEDULLA-CQ-ORCH-R703.3: the deploy queues a write-back proposal.
                | Method::ProcessModelDeploy { .. }
                // MEDULLA-DURABLE-KERNEL-R700.3: a cleanup step removes graph nodes.
                | Method::RetentionCleanupRun { .. }
                // MEDULLA-SRC-AUTH-R801: a reviewed policy source binds as one node commit.
                | Method::PolicySourceBind { .. }
                // MEDULLA-FEDERATED-QUERY-R700.3: the argument-map upsert
                // commits graph nodes through the gateway.
                | Method::ArgumentMapPut { .. }
                // MEDULLA-FEDERATED-QUERY-R705.3: the feedback record commits one graph node.
                | Method::RetrievalFeedbackRecord { .. }
        )
    )
}

/// EH-316/EH-319 regression coverage: every `Method` variant named here is
/// wire-unconditional (see the module doc) -- `medulla-capabilities` forces its
/// `medulla-types` feature on for ANY `server` build, so these tests compile and
/// run under `--no-default-features --features server` (the exact profile
/// `.github/workflows/release.yml`'s "Test (slim server)" step exercises)
/// with no `#[cfg]` gate of their own needed for the variant to exist. Before
/// the fix, each of these was silently misclassified `Read` under that
/// profile because its classifier arm was wrongly gated behind this crate's
/// OWN (unrelated to variant existence) facade feature.
#[cfg(test)]
mod eh316_eh319_slim_profile_tests {
    use super::*;

    /// The whole Broker family, not just one variant: `requires_write_native_surface`'s
    /// `MethodWriteFamily::Broker` arm was gated behind this crate's own `broker`
    /// feature even though every Broker `Method` variant is wire-unconditional.
    #[test]
    fn broker_family_requires_write_regardless_of_broker_feature() {
        let m = Method::StreamPublish {
            stream: "s1".into(),
            payload: vec![1, 2, 3],
            now_ms: 0,
        };
        assert!(
            requires_write(&m),
            "a wire-unconditional Broker-family method must require write \
             regardless of this crate's own `broker` feature"
        );
    }

    #[test]
    fn list_registered_servers_is_a_read() {
        let method = Method::ListRegisteredServers {
            request:
                medulla_protocol_types_result_contract::result_contract::cluster::RegisteredServerListRequest {
                    limit: None,
                    cursor: None,
                },
        };
        assert!(!requires_write(&method));
    }

    #[test]
    fn fleet_catalog_reads_and_writes_split_on_the_op() {
        use medulla_catalog_types::{
            fleet_catalog::DiscoveryCounts, fleet_catalog::DiscoveryOutcome,
            fleet_catalog::DiscoveryScope, fleet_catalog::FleetCatalogKind,
            fleet_catalog::FleetCatalogListRequest, fleet_catalog::FleetCatalogOp,
            fleet_catalog::FleetDiscoveryRecordRequest,
        };
        let list = Method::FleetCatalog {
            op: Box::new(FleetCatalogOp::List {
                request: FleetCatalogListRequest {
                    kind: FleetCatalogKind::Tools,
                    query: None,
                    grant_digests: Default::default(),
                    limit: None,
                    cursor: None,
                },
            }),
        };
        assert!(!requires_write(&list));
        let record = Method::FleetCatalog {
            op: Box::new(FleetCatalogOp::RecordDiscovery {
                request: FleetDiscoveryRecordRequest {
                    server_name: "github".to_string(),
                    scope: DiscoveryScope::TenantLocal,
                    connector: medulla_types_contract::contract::ResourceId::new("github").unwrap(),
                    outcome: DiscoveryOutcome::Reachable,
                    counts: DiscoveryCounts::default(),
                    expected_revision: None,
                },
            }),
        };
        assert!(requires_write(&record));
    }

    #[test]
    fn kv_put_requires_write_regardless_of_kv_feature() {
        let m = Method::KvPut {
            namespace: "ns".into(),
            key: "k".into(),
            value: vec![1],
            shared: false,
        };
        assert!(
            requires_write(&m),
            "a wire-unconditional KV mutation must require write regardless \
             of this crate's own `kv` feature"
        );
    }

    #[test]
    fn import_sqlite_file_requires_write_regardless_of_sqlite_file_feature() {
        let m = Method::ImportSqliteFile {
            path: "x.db".into(),
        };
        assert!(
            requires_write(&m),
            "a wire-unconditional sqlite-file import must require write \
             regardless of this crate's own `sqlite-file` feature"
        );
    }

    #[test]
    fn mining_pipeline_serve_requires_write_regardless_of_ml_pipeline_feature() {
        let m = Method::MiningPipelineServe {
            name: "p1".into(),
            version: 1,
        };
        assert!(
            requires_write(&m),
            "Serve always deploys the served-model pointer; a \
             wire-unconditional MiningPipelineServe must require write \
             regardless of this crate's own `ml-pipeline` feature"
        );
    }

    /// Without the `query` parser compiled in, `Sql` must fail CLOSED to write
    /// rather than silently classify as `Read`.
    #[cfg(not(feature = "query"))]
    #[test]
    fn sql_fails_closed_to_write_without_the_query_parser() {
        let m = Method::Sql {
            query: "SELECT 1".into(),
            params_msgpack: Vec::new(),
        };
        assert!(
            requires_write(&m),
            "Sql must fail closed to write when the `query` parser is not \
             compiled in, not silently classify as Read"
        );
    }

    /// Without the `cypher` parser compiled in, `CypherQuery` must preserve the
    /// caller's OWN declared mode rather than silently classify as `Read`.
    #[cfg(not(feature = "cypher"))]
    #[test]
    fn cypher_query_falls_back_to_the_declared_mode_without_the_cypher_parser() {
        let read = Method::CypherQuery {
            query: "MATCH (n) RETURN n".into(),
            mode: CypherMode::Read,
            view: None,
        };
        assert!(!requires_write(&read));

        let write = Method::CypherQuery {
            query: "MATCH (n) RETURN n".into(),
            mode: CypherMode::Write,
            view: None,
        };
        assert!(
            requires_write(&write),
            "a declared-Write CypherQuery must fail closed to write when the \
             `cypher` parser is not compiled in, not silently classify as Read"
        );
    }

    /// Without the `graphql` parser compiled in, `GraphQl` must fail CLOSED to
    /// write rather than silently classify as `Read`.
    #[cfg(not(feature = "graphql"))]
    #[test]
    fn graphql_fails_closed_to_write_without_the_graphql_parser() {
        let m = Method::GraphQl {
            query: "mutation { noop }".into(),
            variables: None,
        };
        assert!(
            requires_write(&m),
            "GraphQl must fail closed to write when the `graphql` parser is \
             not compiled in, not silently classify as Read"
        );
    }
}
