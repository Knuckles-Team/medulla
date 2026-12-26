use medulla_capabilities::DurabilityDomain;
use medulla_isolation::isolation::IsolationLayer;
use medulla_protocol_contracts::support_04::GraphType;
use medulla_protocol_types::protocol::Method;

/// The pre-authz identity/placement context a gateway call needs, captured by the
/// caller (`dispatch_graph_op`) from the graph registry BEFORE its read lock is
/// dropped — `(isolation, graph_type, owner)`, mirroring exactly what
/// `access::check_graph_access` already requires for every other graph-scoped
/// method. An owned tuple (not borrowed from the registry) because it must outlive
/// the registry lock guard.
pub type GatewayAuthzCtx = (IsolationLayer, GraphType, Option<String>);

/// The declared capability profile of one mutation, POPULATED FROM
/// `medulla_capabilities::policy` -- never re-hardcoded here (CONCEPT:MEDULLA-P0-2's central
/// requirement: this crate is a consumer of that table, not a second source of
/// truth). See `medulla-capabilities`' own docs for the meaning of each field.
#[derive(Debug, Clone)]
pub struct MutationPlan {
    /// The `Method` variant's name (for logging/tests only — never used to
    /// re-derive policy; see [`method_variant_name`]).
    pub method_name: &'static str,
    pub mutates: bool,
    pub durability_domain: DurabilityDomain,
    pub authz_action: &'static str,
    pub idempotent: bool,
    pub audited: bool,
    pub emits_cdc: bool,
    pub txn_participation: medulla_capabilities::TxnParticipation,
}

impl MutationPlan {
    /// Build the plan for `method` straight from `medulla_capabilities::policy` — the
    /// ONE source of truth. Never inspects `method`'s payload beyond what
    /// `policy()` itself does (i.e. this never hardcodes a per-variant judgment
    /// call that duplicates/diverges from the ledger).
    pub fn for_method(method: &Method) -> Self {
        let p = medulla_capabilities::policy(method);
        MutationPlan {
            method_name: method_variant_name(method),
            mutates: p.mutates,
            durability_domain: p.durability_domain,
            authz_action: p.authz_action,
            idempotent: p.idempotent,
            audited: p.audited,
            emits_cdc: p.emits_cdc,
            txn_participation: p.txn_participation,
        }
    }
}

/// The methods currently routed through [`commit_mutation`] (CONCEPT:MEDULLA-P0-2). Kept
/// as a public, testable allowlist so the migration surface is machine-visible: see
/// `tests::gateway_routed_set_matches_mutating_policy_surface` for the computed
/// complement (every other mutating method, per `medulla_capabilities::method_policy_entries()`),
/// which is owned by an explicit engine-native consensus coordinator.
pub const GATEWAY_ROUTED: &[&str] = &[
    "AddNode",
    "CreateNodeIfAbsent",
    "RemoveNode",
    "AddEdge",
    "RemoveEdge",
    "CreateSummaryNode",
    "Consolidate",
    "Reinforce",
    // ── L11 rollout batch 2 (MEDULLA-P0-2 continued): graph-core family — same shape
    // as the original 7 (single durable/derivable `GraphCore` mutation), all
    // handled in `graph_ops.rs` already. ──
    "CompareAndSetNodeFields",
    "ClaimNext",
    "Batch",
    "DecayNode",
    "DecayMemories",
    "EvictBelow",
    "Maintain",
    "AddSceneObject",
    "SetPose",
    "Reparent",
    "StartTrajectory",
    "AppendStep",
    // MEDULLA-DURABLE-KERNEL-R095.1002: agent bus roster rows on the request graph.
    "BusRegister",
    "BusHeartbeat",
    // MEDULLA-DURABLE-KERNEL-R085.4: memory snapshot sync rows on the request graph.
    "SyncMemorySnapshotStore",
    "AddEmbedding",
    "DeclareEmbeddingSpace",
    "InvalidateEdge",
    "SupersedeEdge",
    "ClearGraph",
    "DecaySweep",
    "TouchNodes",
    "FromMsgpack",
    "Reconcile",
    "ApplyMutation",
    "RunDatalogReasoning",
    // MEDULLA-FEDERATED-QUERY-R006.1: temporal rule-derived DerivedFact nodes.
    "RunTemporalRules",
    // MEDULLA-FEDERATED-QUERY-R700.3: argument map upsert; one atomic batch.
    "ArgumentMapPut",
    // MEDULLA-FEDERATED-QUERY-R705.3: one RetrievalFeedback node per explicit event.
    "RetrievalFeedbackRecord",
    // `IcvConfigure` is UNCONDITIONAL in the `Method` enum but its handler (and
    // hence its gateway arm) is behind `feature = "shacl"` — same shape as
    // `RunDatalogReasoning`/`reasoning` above. Its validated policy is graph
    // control state and therefore uses the same staged/durable gateway shape.
    "IcvConfigure",
    // X9. Same shape and same reason as `IcvConfigure` directly above: a keyed
    // schema source is graph control state, staged and committed through the
    // one gateway so it is ordered, audited and CDC-emitted with every other
    // write to that graph.
    "GraphSchema",
    // MEDULLA-FINANCE-PRIMITIVES-R004.3.2: the served finance record put is
    // admitted (version gate, kind policy, tenant, SHACL shape, head) and then
    // commits as the one `AddNode` upsert through this gateway.
    "FinanceRecordPut",
    // MEDULLA-FINANCE-PRIMITIVES-R011.2.3: the served alert door validates the
    // envelope, then the event node and its outbox fact commit as one batch.
    "FinanceAlertRaise",
    // MEDULLA-FINANCE-PRIMITIVES-R018.5: the served factor record ranks, then
    // commits the Factor nodes and their derivedFrom edges as one batch.
    "FinanceFactorRecord",
    // MEDULLA-FINANCE-PRIMITIVES-R011.5: the receipt transition applies its machine, then
    // commits the one receipt node.
    "FinanceReceiptTransition",
    // MEDULLA-FINANCE-PRIMITIVES-R015.1: the order proposal stage and promote
    // commit their sealed snapshot, pointer and receipt as one batch.
    "FinanceOrderStage",
    "FinanceOrderPromote",
    // MEDULLA-FEDERATED-QUERY-R058.7: the certified correction commits one node.
    "NlQueryCorrect",
    // MEDULLA-CQ-ORCH-R705.6: the architecture import commits as one batch.
    "ArchitectureModelImport",
    // MEDULLA-CQ-ORCH-R700.3: the process compile commits the next workflow version as one batch.
    "ProcessCompile",
    "ProcessModelImport",
    "ProcessDocumentImport",
    // MEDULLA-ORCH-VOCAB-R009.101.1: a session batch commits as one batch.
    "IndexHarnessSessionBatch",
    // MEDULLA-SRC-AUTH-R012.6: the source sync commits as one batch.
    "SourceSync",
    "ProcessModelDeploy",
    // MEDULLA-DURABLE-KERNEL-R700.3: a retention cleanup step commits as one batch.
    "RetentionCleanupRun",
    // MEDULLA-SRC-AUTH-R801: a reviewed policy source binds as one node commit.
    "PolicySourceBind",
    // MEDULLA-DECISION-ENGINE-R166.3: `Register` commits one registration node
    // through this gateway; `Read` is answered by the catalog admin route before
    // the graph path and never reaches it.
    "WorkflowRegistry",
    // MEDULLA-DECISION-ENGINE-R656.2: a profile or document-set put commits one
    // node through this gateway; the reads are graph reads.
    "AssistantProfile",
    // MEDULLA-DECISION-ENGINE-R816: an observation put commits one node through
    // this gateway; the get is a graph read.
    "ObservationState",
    // MEDULLA-DECISION-ENGINE-R173.7: a harness edit transition commits one node through
    // this gateway; the get is a graph read.
    "HarnessEdit",
    // MEDULLA-DECISION-ENGINE-R651.3: a remember commits one memory node through
    // this gateway; recall and export are graph reads.
    "MemoryRemember",
    // MEDULLA-DECISION-ENGINE-R617.9: every participant operation commits one
    // node or edge through this gateway.
    "Participant",
    // MEDULLA-FEDERATED-QUERY-R724: `Put` commits one boundary node through this
    // gateway; `List` is a query-surface read (see [`is_gateway_routed`]).
    "SchemaProjections",
    // MEDULLA-TYPED-PACKS-R097.700: `Run` commits one batch through this gateway;
    // `Preview` is served by the catalog admin route (see [`is_gateway_routed`]).
    "DomainPack",
    "PruneByLifecycle",
    "BatchUpdate",
    "ClearLedger",
    "ApplyLedger",
    "CompactNodesByType",
    // ── L11 rollout batch 2: message-broker / stream family (Outbox durability
    // domain) — also handled in `graph_ops.rs`, behind `feature = "broker"`. ──
    "DeclareExchange",
    "DeleteExchange",
    "BindQueue",
    "UnbindQueue",
    "Publish",
    "DeclareQueue",
    "PublishEx",
    "BrokerConsume",
    "BrokerAck",
    "BrokerReject",
    "SweepExpired",
    "StreamDeclare",
    "StreamPublish",
    "StreamTrim",
    "StreamCommitOffset",
    "PublishConfirmed",
    "PublishIdempotent",
    "BrokerAckTag",
    "BrokerNackTag",
    "BrokerRenewTag",
    // ── L11 rollout batch 3: RUNTIME-CONDITIONAL graph-learning family (only
    // mutates when the request's own `writeback` field is true) — routed via
    // `commit_conditional_mutation`, behind `feature = "graphlearn"`. ──
    "GraphLearnFit",
    "GraphLearnPredict",
    // ── L11 rollout batch 3: RUNTIME-CONDITIONAL data-mining family (same
    // `writeback`-gated shape as GraphLearn* above), behind `feature = "mining"`.
    // `MineClassifyFit` is deliberately absent (policy explicit-false: it never
    // writes back) and keeps its plain read-only arm in `mining.rs`. ──
    "MineAssociate",
    "MineCluster",
    "MineAnomaly",
    "MineClassifyPredict",
    "MineReduce",
    "MineSequence",
    "MineForecast",
    "MineText",
    "MineSubgraph",
    "MineEntityResolve",
    "MineCausalImpact",
    "MineProcess",
    "MineRootCause",
    "MineRiskPropagation",
    "MineOntologyGap",
    "MineRetrievalQuality",
    "MineCommunity",
    // ── ML pipeline (CONCEPT:MEDULLA-KG.mining.ml-pipeline): RUNTIME-CONDITIONAL writes —
    // Train/Predict mutate only when their `writeback` is true; Serve ALWAYS writes the
    // `:ServedModel` pointer. Same `commit_conditional_mutation` shape, behind
    // `feature = "ml-pipeline"`. Evaluate/Compare are read-only (not routed). ──
    "MiningPipelineTrain",
    "MiningPipelineServe",
    "MiningPipelinePredict",
    // ── L11 rollout batch 4: RUNTIME-CONDITIONAL query surface — the parsed
    // statement decides whether THIS call mutates. Routed via
    // `commit_conditional_mutation_async` at the query dispatch site (they need
    // `state`/`rls`), NOT the graph-ops `try_handle_gateway` entry point (which
    // hands them back). `CypherQuery`/`Sql` are unconditional in the `Method`
    // enum; `GraphQl` is behind `feature = "graphql"`. ──
    "Sql",
    "CypherQuery",
    "GraphQl",
    // MEDULLA-FEDERATED-QUERY-R701.3: the live-artifact writes run in the query handler over
    // the staged graph, like the query-surface writes above.
    "LiveArtifactPut",
    "LiveArtifactRefresh",
    "StoredQueryPut",
    "ApproveEntityLink",
    "EncodeDocument",
    "StoredQueryCall",
    // MEDULLA-FEDERATED-QUERY-R708.12: the retirement tombstone on a name's head node.
    "StoredQueryRetire",
    // ── L11 rollout batch 4: native RDF write surface (GraphRedb-durable,
    // audited) — routed via `commit_conditional_mutation_async` at the rdf
    // dispatch site because parsing and graph projection require `state`.
    // Behind `feature = "rdf"`. ──
    "AddTriples",
    "RemoveTriples",
    "DropNamedGraph",
    // Verified, runtime-conditional governed document/image/audio/video service.
    // Its dedicated dispatch arm invokes `commit_conditional_mutation` before the
    // generic handler chain so ephemeral source bytes never enter durable receipts.
    #[cfg(feature = "modality-serving")]
    "ServedModality",
];

/// Resolve the node and edge CRUD methods owned by the graph core.
fn node_edge_method_name(m: &Method) -> Option<&'static str> {
    match m {
        Method::AddNode { .. } => Some("AddNode"),
        Method::CreateNodeIfAbsent { .. } => Some("CreateNodeIfAbsent"),
        Method::RemoveNode { .. } => Some("RemoveNode"),
        Method::AddEdge { .. } => Some("AddEdge"),
        Method::RemoveEdge { .. } => Some("RemoveEdge"),
        _ => None,
    }
}

/// Resolve graph-memory lifecycle methods (summaries, reinforcement, claims,
/// and decay) owned by the graph core.
fn memory_method_name(m: &Method) -> Option<&'static str> {
    match m {
        Method::CreateSummaryNode { .. } => Some("CreateSummaryNode"),
        Method::Consolidate { .. } => Some("Consolidate"),
        Method::Reinforce { .. } => Some("Reinforce"),
        Method::CompareAndSetNodeFields { .. } => Some("CompareAndSetNodeFields"),
        Method::ClaimNext { .. } => Some("ClaimNext"),
        Method::Batch { .. } => Some("Batch"),
        Method::DecayNode { .. } => Some("DecayNode"),
        Method::DecayMemories { .. } => Some("DecayMemories"),
        Method::EvictBelow { .. } => Some("EvictBelow"),
        Method::Maintain { .. } => Some("Maintain"),
        Method::BusRegister { .. } => Some("BusRegister"),
        Method::BusHeartbeat { .. } => Some("BusHeartbeat"),
        Method::BusRoster { .. } => Some("BusRoster"),
        Method::ReadMemorySnapshot { .. } => Some("ReadMemorySnapshot"),
        Method::ListMemorySnapshots { .. } => Some("ListMemorySnapshots"),
        Method::SyncMemorySnapshotStore { .. } => Some("SyncMemorySnapshotStore"),
        _ => None,
    }
}

/// Resolve scene and trajectory methods owned by the graph core.
fn scene_trajectory_method_name(m: &Method) -> Option<&'static str> {
    match m {
        Method::AddSceneObject { .. } => Some("AddSceneObject"),
        Method::SetPose { .. } => Some("SetPose"),
        Method::Reparent { .. } => Some("Reparent"),
        Method::StartTrajectory { .. } => Some("StartTrajectory"),
        Method::AppendStep { .. } => Some("AppendStep"),
        _ => None,
    }
}

/// Resolve embedding and temporal-edge methods owned by the graph core.
fn embedding_edge_method_name(m: &Method) -> Option<&'static str> {
    match m {
        Method::AddEmbedding { .. } => Some("AddEmbedding"),
        Method::DeclareEmbeddingSpace { .. } => Some("DeclareEmbeddingSpace"),
        Method::InvalidateEdge { .. } => Some("InvalidateEdge"),
        Method::SupersedeEdge { .. } => Some("SupersedeEdge"),
        _ => None,
    }
}

/// Resolve graph-wide maintenance methods owned by the graph core.
fn graph_maintenance_method_name(m: &Method) -> Option<&'static str> {
    match m {
        Method::ClearGraph => Some("ClearGraph"),
        Method::DecaySweep { .. } => Some("DecaySweep"),
        Method::TouchNodes { .. } => Some("TouchNodes"),
        Method::FromMsgpack { .. } => Some("FromMsgpack"),
        Method::Reconcile { .. } => Some("Reconcile"),
        _ => None,
    }
}

/// Resolve graph mutation and reasoning-control methods. The feature guards
/// mirror the protocol's ownership of the reasoning and SHACL variants.
fn graph_control_method_name(m: &Method) -> Option<&'static str> {
    match m {
        Method::ApplyMutation { .. } => Some("ApplyMutation"),
        #[cfg(feature = "reasoning")]
        Method::RunDatalogReasoning { .. } => Some("RunDatalogReasoning"),
        #[cfg(feature = "reasoning")]
        Method::RunTemporalRules { .. } => Some("RunTemporalRules"),
        #[cfg(feature = "shacl")]
        Method::IcvConfigure { .. } => Some("IcvConfigure"),
        _ => None,
    }
}

/// Resolve the X9 schema-source method. Its own resolver rather than an arm on
/// [`graph_control_method_name`] because its arm is feature-gated (`shacl`).
/// It is gateway-routed and, like `IcvConfigure`, carries a bounded native
/// consensus command, so it is NOT local-only: `Attach`, `AttachPack`,
/// `Detach` and `AttachApproved` mutate the graph's schema sources
/// (`ValidateRepair` is a dry run; the reads are the separate
/// `GraphSchemaList`/`GraphSchemaClasses` methods), and a mutation that is both
/// local-only and in `raft::NATIVE_CONSENSUS_METHODS` would make
/// `cluster_mutation_route` ambiguous.
fn graph_schema_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "shacl")]
        Method::GraphSchema { .. } => Some("GraphSchema"),
        _ => None,
    }
}

/// Resolve lifecycle and ledger methods owned by the graph core.
fn lifecycle_ledger_method_name(m: &Method) -> Option<&'static str> {
    match m {
        Method::PruneByLifecycle { .. } => Some("PruneByLifecycle"),
        Method::BatchUpdate { .. } => Some("BatchUpdate"),
        Method::ClearLedger => Some("ClearLedger"),
        Method::ApplyLedger { .. } => Some("ApplyLedger"),
        Method::CompactNodesByType { .. } => Some("CompactNodesByType"),
        _ => None,
    }
}

/// Resolve broker topology/control methods. The broker feature guard stays on
/// each protocol arm so a lean build keeps the same unavailable-method behavior.
fn broker_control_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "broker")]
        Method::DeclareExchange { .. } => Some("DeclareExchange"),
        #[cfg(feature = "broker")]
        Method::DeleteExchange { .. } => Some("DeleteExchange"),
        #[cfg(feature = "broker")]
        Method::BindQueue { .. } => Some("BindQueue"),
        #[cfg(feature = "broker")]
        Method::UnbindQueue { .. } => Some("UnbindQueue"),
        _ => None,
    }
}

/// Resolve broker queue-policy declaration methods.
fn broker_queue_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "broker")]
        Method::DeclareQueue { .. } => Some("DeclareQueue"),
        _ => None,
    }
}

/// Resolve broker publish and delivery methods.
fn broker_delivery_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "broker")]
        Method::Publish { .. } => Some("Publish"),
        #[cfg(feature = "broker")]
        Method::PublishEx { .. } => Some("PublishEx"),
        #[cfg(feature = "broker")]
        Method::BrokerConsume { .. } => Some("BrokerConsume"),
        #[cfg(feature = "broker")]
        Method::BrokerAck { .. } => Some("BrokerAck"),
        #[cfg(feature = "broker")]
        Method::BrokerReject { .. } => Some("BrokerReject"),
        #[cfg(feature = "broker")]
        Method::SweepExpired { .. } => Some("SweepExpired"),
        _ => None,
    }
}

/// Resolve broker stream methods.
fn broker_stream_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "broker")]
        Method::StreamDeclare { .. } => Some("StreamDeclare"),
        #[cfg(feature = "broker")]
        Method::StreamPublish { .. } => Some("StreamPublish"),
        #[cfg(feature = "broker")]
        Method::StreamTrim { .. } => Some("StreamTrim"),
        #[cfg(feature = "broker")]
        Method::StreamCommitOffset { .. } => Some("StreamCommitOffset"),
        _ => None,
    }
}

/// Resolve broker confirmation and tag-lifecycle methods.
fn broker_confirmation_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "broker")]
        Method::PublishConfirmed { .. } => Some("PublishConfirmed"),
        #[cfg(feature = "broker")]
        Method::PublishIdempotent { .. } => Some("PublishIdempotent"),
        #[cfg(feature = "broker")]
        Method::BrokerAckTag { .. } => Some("BrokerAckTag"),
        #[cfg(feature = "broker")]
        Method::BrokerNackTag { .. } => Some("BrokerNackTag"),
        #[cfg(feature = "broker")]
        Method::BrokerRenewTag { .. } => Some("BrokerRenewTag"),
        _ => None,
    }
}

/// Resolve graph-learning's fit and prediction methods.
fn graph_learning_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "graphlearn")]
        Method::GraphLearnFit { .. } => Some("GraphLearnFit"),
        #[cfg(feature = "graphlearn")]
        Method::GraphLearnPredict { .. } => Some("GraphLearnPredict"),
        _ => None,
    }
}

/// Resolve ML-pipeline training, serving, and prediction methods.
fn ml_pipeline_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "ml-pipeline")]
        Method::MiningPipelineTrain { .. } => Some("MiningPipelineTrain"),
        #[cfg(feature = "ml-pipeline")]
        Method::MiningPipelineServe { .. } => Some("MiningPipelineServe"),
        #[cfg(feature = "ml-pipeline")]
        Method::MiningPipelinePredict { .. } => Some("MiningPipelinePredict"),
        _ => None,
    }
}

/// Resolve mining's discovery and classification methods.
fn mining_discovery_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "mining")]
        Method::MineAssociate { .. } => Some("MineAssociate"),
        #[cfg(feature = "mining")]
        Method::MineCluster { .. } => Some("MineCluster"),
        #[cfg(feature = "mining")]
        Method::MineAnomaly { .. } => Some("MineAnomaly"),
        #[cfg(feature = "mining")]
        Method::MineClassifyPredict { .. } => Some("MineClassifyPredict"),
        _ => None,
    }
}

/// Resolve mining's reduction, sequence, and forecasting methods.
fn mining_sequence_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "mining")]
        Method::MineReduce { .. } => Some("MineReduce"),
        #[cfg(feature = "mining")]
        Method::MineSequence { .. } => Some("MineSequence"),
        #[cfg(feature = "mining")]
        Method::MineForecast { .. } => Some("MineForecast"),
        _ => None,
    }
}

/// Resolve mining's text, subgraph, and entity-resolution methods.
fn mining_content_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "mining")]
        Method::MineText { .. } => Some("MineText"),
        #[cfg(feature = "mining")]
        Method::MineSubgraph { .. } => Some("MineSubgraph"),
        #[cfg(feature = "mining")]
        Method::MineEntityResolve { .. } => Some("MineEntityResolve"),
        _ => None,
    }
}

/// Resolve mining's causal, process, and root-cause methods.
fn mining_reasoning_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "mining")]
        Method::MineCausalImpact { .. } => Some("MineCausalImpact"),
        #[cfg(feature = "mining")]
        Method::MineProcess { .. } => Some("MineProcess"),
        #[cfg(feature = "mining")]
        Method::MineRootCause { .. } => Some("MineRootCause"),
        _ => None,
    }
}

/// Resolve mining's risk, ontology, retrieval, and community methods.
fn mining_graph_quality_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "mining")]
        Method::MineRiskPropagation { .. } => Some("MineRiskPropagation"),
        #[cfg(feature = "mining")]
        Method::MineOntologyGap { .. } => Some("MineOntologyGap"),
        #[cfg(feature = "mining")]
        Method::MineRetrievalQuality { .. } => Some("MineRetrievalQuality"),
        #[cfg(feature = "mining")]
        Method::MineCommunity { .. } => Some("MineCommunity"),
        _ => None,
    }
}

/// Resolve the runtime-conditional SQL/Cypher query surface.
fn query_method_name(m: &Method) -> Option<&'static str> {
    match m {
        Method::Sql { .. } => Some("Sql"),
        Method::CypherQuery { .. } => Some("CypherQuery"),
        Method::LiveArtifactPut { .. } => Some("LiveArtifactPut"),
        Method::LiveArtifactRefresh { .. } => Some("LiveArtifactRefresh"),
        Method::StoredQueryPut { .. } => Some("StoredQueryPut"),
        Method::ApproveEntityLink { .. } => Some("ApproveEntityLink"),
        Method::EncodeDocument { .. } => Some("EncodeDocument"),
        Method::StoredQueryCall { .. } => Some("StoredQueryCall"),
        Method::StoredQueryRetire { .. } => Some("StoredQueryRetire"),
        Method::ArgumentMapPut { .. } => Some("ArgumentMapPut"),
        Method::RetrievalFeedbackRecord { .. } => Some("RetrievalFeedbackRecord"),
        #[cfg(feature = "graphql")]
        Method::GraphQl { .. } => Some("GraphQl"),
        _ => None,
    }
}

/// Resolve the typed SQL source append surface.
fn sql_source_method_name(m: &Method) -> Option<&'static str> {
    #[cfg(feature = "query")]
    if matches!(m, Method::SqlSourceBatch { .. }) {
        return Some("SqlSourceBatch");
    }
    #[cfg(not(feature = "query"))]
    let _ = m;
    None
}

/// Resolve the native RDF write surface.
fn rdf_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "rdf")]
        Method::AddTriples { .. } => Some("AddTriples"),
        #[cfg(feature = "rdf")]
        Method::RemoveTriples { .. } => Some("RemoveTriples"),
        #[cfg(feature = "rdf")]
        Method::DropNamedGraph => Some("DropNamedGraph"),
        _ => None,
    }
}

/// Resolve the governed document/image/audio/video service.
fn modality_method_name(m: &Method) -> Option<&'static str> {
    match m {
        #[cfg(feature = "modality-serving")]
        Method::ServedModality { .. } => Some("ServedModality"),
        _ => None,
    }
}

/// Resolve self-routed cluster administration methods.
fn cluster_admin_method_name(m: &Method) -> Option<&'static str> {
    match m {
        // Self-routed cluster-admin (see `SELF_ROUTED_ADMIN_METHODS`): named here
        // too so `cluster_mutation_route`'s drift self-check is meaningful rather
        // than comparing against the `_ => "other"` catch-all.
        Method::RaftAddLearner { .. } => Some("RaftAddLearner"),
        Method::RaftChangeMembership { .. } => Some("RaftChangeMembership"),
        _ => None,
    }
}

// These resolvers follow the protocol's semantic sections rather than slicing
// the old match by size. Keeping the list explicit makes ownership and lookup
// order auditable while leaving unknown variants to the public fallback.
const METHOD_NAME_RESOLVERS: &[fn(&Method) -> Option<&'static str>] = &[
    node_edge_method_name,
    memory_method_name,
    scene_trajectory_method_name,
    embedding_edge_method_name,
    graph_maintenance_method_name,
    graph_control_method_name,
    graph_schema_method_name,
    lifecycle_ledger_method_name,
    broker_control_method_name,
    broker_queue_method_name,
    broker_delivery_method_name,
    broker_stream_method_name,
    broker_confirmation_method_name,
    graph_learning_method_name,
    ml_pipeline_method_name,
    mining_discovery_method_name,
    mining_sequence_method_name,
    mining_content_method_name,
    mining_reasoning_method_name,
    mining_graph_quality_method_name,
    query_method_name,
    sql_source_method_name,
    rdf_method_name,
    modality_method_name,
    cluster_admin_method_name,
    native_local_only_method_name,
    native_local_only_decision_method_name,
    write_back_method_name,
    finance_record_method_name,
    branch_registry_method_name,
];

/// Extract a `Method` variant's name as a `&'static str`, covering exactly
/// [`GATEWAY_ROUTED`] (the only names this module's logic branches on) plus
/// the self-routed cluster-admin names and a catch-all `"other"` for every
/// non-routed variant. NOT a general-purpose reflection helper — deliberately
/// narrow to this workstream's routed set.
pub fn method_variant_name(m: &Method) -> &'static str {
    METHOD_NAME_RESOLVERS
        .iter()
        .find_map(|resolve| resolve(m))
        .unwrap_or("other")
}

/// Is `method` one of [`GATEWAY_ROUTED`]? `dispatch_graph_op` routes this set to
/// `medulla_handler_graph::graph_ops::try_handle_gateway`, where one kernel owns apply,
/// durability, audit, and CDC.
pub fn is_gateway_routed(m: &Method) -> bool {
    // MEDULLA-FEDERATED-QUERY-R724: a `SchemaProjections` list is a read and is
    // served by the query surface, not the mutation gateway.
    if let Method::SchemaProjections { op } = m {
        return op.is_mutation();
    }
    // MEDULLA-DECISION-ENGINE-R656.2: an `AssistantProfile` get or list is a
    // graph read, not a gateway write.
    if let Method::AssistantProfile { op } = m {
        return op.is_mutation();
    }
    if let Method::ObservationState { op } = m {
        return op.is_mutation();
    }
    if let Method::HarnessEdit { op } = m {
        return op.is_mutation();
    }
    // MEDULLA-TYPED-PACKS-R097.700: a `DomainPack` preview is a read.
    if let Method::DomainPack { op } = m {
        return op.is_mutation();
    }
    GATEWAY_ROUTED.contains(&method_variant_name(m))
}

/// Cluster execution class for a public request mutation.
///
/// Only commands with a deterministic Raft state-machine representation may be
/// acknowledged in clustered mode. The complete mutating capability ledger is
/// covered by graph commands, typed native commands, explicit service control,
/// a self-routed admin handler, or an explicit local-only refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClusterMutationRoute {
    ReadOnly,
    VolatileControl,
    /// A mutation whose durable authority has process-local ordering only (see
    /// [`LOCAL_ONLY_METHODS`]). A single-node server serves it through its own
    /// owner transaction; clustered admission refuses it with
    /// `LOCAL_ONLY_CLUSTER_REFUSAL` before placement, proposal, saga or store.
    LocalOnly,
    ConsensusGraph,
    ConsensusNative,
    ConsensusFanout,
    /// Cluster-wide, non-graph-scoped admin mutation with its OWN dedicated
    /// handler that resolves `MultiRaft` and performs the leader check /
    /// `OPERATION_REDIRECTED` routing itself (`medulla_handler_admin::raft_admin::try_handle`,
    /// the same shape `medulla_handler_graph::placement::try_handle` uses for reads) — it
    /// does NOT go through [`propose_native_mutation`](medulla_server::dispatch)'s
    /// generic `NativeMutationCommand` proposal/replication path, so it must
    /// never be classified `ConsensusNative` (see [`SELF_ROUTED_ADMIN_METHODS`]).
    SelfRoutedAdmin,
}

/// Public coordinator commands that decompose into independently placed,
/// typed consensus graph commands before any local mutation executes.
pub const CONSENSUS_FANOUT_METHODS: &[&str] = &["MultiGraphBatchUpdate", "ApplyChangeEnvelopes"];

/// Mutating, cluster-wide (non-graph-scoped) admin methods that are NOT routed
/// through the generic `NativeMutationCommand` proposal path
/// ([`ClusterMutationRoute::ConsensusNative`]) even though nothing else claims
/// them (not [`GATEWAY_ROUTED`], not `is_durable_mutation`, not
/// [`CONSENSUS_FANOUT_METHODS`]).
///
/// This is the deliberate complement of `crate::raft::NATIVE_CONSENSUS_METHODS`:
/// that list is every mutating method with a *bounded* `NativeMutationCommand`
/// in the command catalog; THIS list is every mutating method that instead owns
/// a dedicated, self-routing handler (resolves `MultiRaft`,
/// performs the leader check, and answers `OPERATION_REDIRECTED` itself — exactly
/// like `medulla_handler_graph::placement::try_handle` does for the read-only `PlacementRoute`,
/// just for a method that also mutates). Routing a `SelfRoutedAdmin` method
/// through `propose_native_mutation` instead would hit
/// `NativeMutationCommand::from_public_method`'s `Err` arm (no bounded native
/// command exists) before ever reaching its real handler — the exact bug this
/// list exists to prevent structurally, not by adding this file to the "please
/// remember" list.
///
/// `medulla_server::mutation::tests::clustered_mutation_inventory_is_complete`
/// keeps this list, `GATEWAY_ROUTED`, `crate::raft::NATIVE_CONSENSUS_METHODS`,
/// and `CONSENSUS_FANOUT_METHODS` an exhaustive, non-overlapping partition of
/// every mutating method in `medulla_capabilities::method_policy_entries()` — a Method added to
/// the protocol without being placed in exactly one of these buckets fails that
/// test, not a silent `CLUSTER_MUTATION_UNAVAILABLE` at request time.
pub const SELF_ROUTED_ADMIN_METHODS: &[&str] = &["RaftAddLearner", "RaftChangeMembership"];

/// Mutating methods whose authority has no replicated ordering yet.
///
/// The SQL source owner serializes the source cursor, grant snapshot and
/// receipt under a process-local authority lock, so replicas cannot apply it
/// identically. The agent-library family (X7) and the decision, pack and
/// outbox surfaces built on it commit through the SAME process-local owner, so
/// they share that limitation exactly. Before this list named them, a clustered
/// agent publish fell through to a generic refusal that said nothing about why.
///
/// These are refused in clustered mode with [`LOCAL_ONLY_CLUSTER_REFUSAL`]
/// rather than proposed as a native command that does not exist, or applied on
/// one node only.
pub const LOCAL_ONLY_METHODS: &[&str] = &[
    // MEDULLA-TYPED-PACKS-R805.1: the policy-store records commit through the
    // process-local `rbac.redb` owner; the replicated path is wired by R805.3.
    "AccessRequestDecide",
    "AccessRequestOpen",
    "DataProductRegister",
    "AgentComponent",
    "AgentGraph",
    "AgentLibrary",
    "AgentTemplate",
    "ConceptLineage",
    "ConnectorPack",
    "WriteBack",
    "BeliefRevise",
    "Claims",
    "Loops",
    "FeatureLedger",
    "DecisionCommit",
    "DecisionEval",
    "DecisionFit",
    "DecisionLog",
    // MEDULLA-DECISION-ENGINE-R801.8: the usage ledger in the same control owner.
    "Usage",
    // MEDULLA-DECISION-ENGINE-R702.3: corrections commit through the graph gateway.
    "CorrectionRecord",
    // MEDULLA-DECISION-ENGINE-R701.3: failure gaps commit through the graph gateway.
    "FailureIngest",
    // MEDULLA-DECISION-ENGINE-R708.3: knowledge flags commit through the graph gateway.
    "KnowledgeFlag",
    // MEDULLA-DECISION-ENGINE-R709.3: curation proposals commit through the graph gateway.
    "KnowledgeCuration",
    // MEDULLA-DECISION-ENGINE-R710.3: friction reports commit through the graph gateway.
    "FrictionReport",
    // MEDULLA-DECISION-ENGINE-R713.3: skill invocations commit through the graph gateway.
    "SkillTelemetry",
    // MEDULLA-DURABLE-KERNEL-R877.4: imported graphs commit through the internal batch path.
    "BundleImport",
    "PublishSkillPackage",
    "MutationOutbox",
    "EdgeIndex",
    "SqlSourceBatch",
    // `FinanceRecordPut` is replicated: it is in `NATIVE_CONSENSUS_METHODS`
    // (MEDULLA-FINANCE-PRIMITIVES-R004.3.2.9).
    // The alert's compare-and-set against its stored envelope has no replicated
    // command either (MEDULLA-FINANCE-PRIMITIVES-R011.2.3).
    "FinanceAlertRaise",
    // The factor batch has no replicated command either (MEDULLA-FINANCE-PRIMITIVES-R018.5).
    "FinanceFactorRecord",
    // The receipt transition has no replicated command either (MEDULLA-FINANCE-PRIMITIVES-R011.5).
    "FinanceReceiptTransition",
    // The order proposal stage and promote have no replicated command either (MEDULLA-FINANCE-PRIMITIVES-R015.1).
    "FinanceOrderStage",
    "FinanceOrderPromote",
    // The certified correction has no replicated command either (MEDULLA-FEDERATED-QUERY-R058.7).
    "NlQueryCorrect",
    // MEDULLA-CQ-ORCH-R705.6: the architecture import commits as one batch.
    "ArchitectureModelImport",
    // MEDULLA-CQ-ORCH-R700.3: the process compile commits the next workflow version as one batch.
    "ProcessCompile",
    "ProcessModelImport",
    "ProcessDocumentImport",
    // MEDULLA-ORCH-VOCAB-R009.101.1: a session batch commits as one batch.
    "IndexHarnessSessionBatch",
    // MEDULLA-SRC-AUTH-R012.6: the source sync commits as one batch.
    "SourceSync",
    "ProcessModelDeploy",
    // MEDULLA-DURABLE-KERNEL-R700.3: a retention cleanup step commits as one batch.
    "RetentionCleanupRun",
    // MEDULLA-SRC-AUTH-R801: a reviewed policy source binds as one node commit.
    "PolicySourceBind",
    // The registration upsert has no replicated command either
    // (MEDULLA-DECISION-ENGINE-R166.3).
    "WorkflowRegistry",
    // Nor does the assistant profile upsert (MEDULLA-DECISION-ENGINE-R656.2).
    "AssistantProfile",
    // Nor does the observation record upsert (MEDULLA-DECISION-ENGINE-R816).
    "ObservationState",
    // Nor does the harness edit transition upsert (MEDULLA-DECISION-ENGINE-R173.7).
    "HarnessEdit",
    // Nor does the memory record upsert (MEDULLA-DECISION-ENGINE-R651.3).
    "MemoryRemember",
    // Nor do the participant writes (MEDULLA-DECISION-ENGINE-R617.9).
    "Participant",
    // Nor does the schema boundary upsert (MEDULLA-FEDERATED-QUERY-R724).
    "SchemaProjections",
    // Nor does the domain pack batch (MEDULLA-TYPED-PACKS-R097.700).
    "DomainPack",
    // The branch registry row commits through the process-local
    // `branch_registry.redb` owner (MEDULLA-BRANCH-MERGE-R001).
    "CreateBranch",
    // The branch commit chain commits through the same process-local owner
    // (MEDULLA-BRANCH-MERGE-R002).
    "BranchWrite",
    "BranchMerge",
    // A source changeset is the payload of a branch commit in the same owner
    // file (MEDULLA-SCM-R002).
    "SubmitChangeset",
    // Each imported git commit is one such payload (MEDULLA-SCM-R010).
    "ImportGitHistory",
    // A revert is one such changeset (MEDULLA-SCM-R009).
    "RevertChangeset",
    // A symbol edit is one such changeset (MEDULLA-SCM-R013.4).
    "SubmitSymbolEdit",
    // A path grant is one row in the same owner file (MEDULLA-SCM-R007).
    "SetPathGrant",
];

/// The local-only names that are NOT gateway-routed.
///
/// Split into the agent-catalog and decision/outbox groups so each lookup
/// stays within the complexity cap; the two groups are disjoint, so resolver
/// order between them is immaterial.
fn native_local_only_method_name(m: &Method) -> Option<&'static str> {
    match m {
        Method::AgentComponent { .. } => Some("AgentComponent"),
        Method::AgentGraph { .. } => Some("AgentGraph"),
        Method::AgentLibrary { .. } => Some("AgentLibrary"),
        Method::AgentTemplate { .. } => Some("AgentTemplate"),
        Method::ConceptLineage { .. } => Some("ConceptLineage"),
        Method::ConnectorPack { .. } => Some("ConnectorPack"),
        Method::DataProductRegister { .. } => Some("DataProductRegister"),
        Method::AccessRequestOpen { .. } => Some("AccessRequestOpen"),
        Method::AccessRequestDecide { .. } => Some("AccessRequestDecide"),
        _ => None,
    }
}

/// The decision-plane and outbox half of the local-only names (see
/// [`native_local_only_method_name`]).
fn native_local_only_decision_method_name(m: &Method) -> Option<&'static str> {
    match m {
        Method::BeliefRevise { .. } => Some("BeliefRevise"),
        Method::Claims { .. } => Some("Claims"),
        Method::Loops { .. } => Some("Loops"),
        Method::FeatureLedger { .. } => Some("FeatureLedger"),
        Method::DecisionCommit { .. } => Some("DecisionCommit"),
        Method::DecisionEval { .. } => Some("DecisionEval"),
        Method::DecisionFit { .. } => Some("DecisionFit"),
        Method::DecisionLog { .. } => Some("DecisionLog"),
        Method::Usage { .. } => Some("Usage"),
        Method::CorrectionRecord { .. } => Some("CorrectionRecord"),
        Method::FailureIngest { .. } => Some("FailureIngest"),
        Method::KnowledgeFlag { .. } => Some("KnowledgeFlag"),
        Method::KnowledgeCuration { .. } => Some("KnowledgeCuration"),
        Method::FrictionReport { .. } => Some("FrictionReport"),
        Method::SkillTelemetry { .. } => Some("SkillTelemetry"),
        Method::BundleImport { .. } => Some("BundleImport"),
        Method::PublishSkillPackage { .. } => Some("PublishSkillPackage"),
        Method::MutationOutbox { .. } => Some("MutationOutbox"),
        Method::EdgeIndex { .. } => Some("EdgeIndex"),
        _ => None,
    }
}

/// Governed connector write-back is local-only until its control owner has a
/// replicated ordering protocol. It remains a separate semantic resolver from
/// the agent/decision catalog group above.
fn write_back_method_name(m: &Method) -> Option<&'static str> {
    match m {
        Method::WriteBack { .. } => Some("WriteBack"),
        _ => None,
    }
}

/// Resolve the served finance record put (MEDULLA-FINANCE-PRIMITIVES-R004.3.2).
fn finance_record_method_name(m: &Method) -> Option<&'static str> {
    match m {
        Method::FinanceRecordPut { .. } => Some("FinanceRecordPut"),
        Method::FinanceAlertRaise { .. } => Some("FinanceAlertRaise"),
        Method::FinanceFactorRecord { .. } => Some("FinanceFactorRecord"),
        Method::FinanceReceiptTransition { .. } => Some("FinanceReceiptTransition"),
        Method::FinanceOrderStage { .. } => Some("FinanceOrderStage"),
        Method::FinanceOrderPromote { .. } => Some("FinanceOrderPromote"),
        Method::NlQueryCorrect { .. } => Some("NlQueryCorrect"),
        Method::ArchitectureModelImport { .. } => Some("ArchitectureModelImport"),
        Method::ProcessCompile { .. } => Some("ProcessCompile"),
        Method::ProcessModelImport { .. } => Some("ProcessModelImport"),
        Method::ProcessDocumentImport { .. } => Some("ProcessDocumentImport"),
        Method::IndexHarnessSessionBatch { .. } => Some("IndexHarnessSessionBatch"),
        Method::SourceSync { .. } => Some("SourceSync"),
        Method::ProcessModelDeploy { .. } => Some("ProcessModelDeploy"),
        Method::RetentionCleanupRun { .. } => Some("RetentionCleanupRun"),
        Method::PolicySourceBind { .. } => Some("PolicySourceBind"),
        Method::WorkflowRegistry { .. } => Some("WorkflowRegistry"),
        Method::AssistantProfile { .. } => Some("AssistantProfile"),
        Method::ObservationState { .. } => Some("ObservationState"),
        Method::HarnessEdit { .. } => Some("HarnessEdit"),
        Method::MemoryRemember { .. } => Some("MemoryRemember"),
        Method::Participant { .. } => Some("Participant"),
        Method::SchemaProjections { .. } => Some("SchemaProjections"),
        Method::DomainPack { .. } => Some("DomainPack"),
        _ => None,
    }
}

/// Resolve the branch registry write (MEDULLA-BRANCH-MERGE-R001).
fn branch_registry_method_name(m: &Method) -> Option<&'static str> {
    match m {
        Method::CreateBranch { .. } => Some("CreateBranch"),
        Method::BranchWrite { .. } => Some("BranchWrite"),
        Method::BranchMerge { .. } => Some("BranchMerge"),
        Method::SubmitChangeset { .. } => Some("SubmitChangeset"),
        Method::ImportGitHistory { .. } => Some("ImportGitHistory"),
        Method::RevertChangeset { .. } => Some("RevertChangeset"),
        Method::SubmitSymbolEdit { .. } => Some("SubmitSymbolEdit"),
        Method::SetPathGrant { .. } => Some("SetPathGrant"),
        _ => None,
    }
}

/// The typed clustered-mode refusal for [`LOCAL_ONLY_METHODS`].
#[cfg(feature = "raft")]
pub const LOCAL_ONLY_CLUSTER_REFUSAL: &str =
    "CLUSTER_MUTATION_UNAVAILABLE: this mutation authority has no replicated ordering";

/// Closed current-schema `ApplyMutation.event_type` values that are consumed by
/// a served native coordinator before the ordinary single-graph gateway. Their
/// payloads remain exact signed protocol data; no open-ended event dispatch is
/// admitted here.
pub const COORDINATED_APPLY_MUTATION_EVENTS: &[&str] = &[
    #[cfg(feature = "sparql-http")]
    medulla_server_api::api::dispatch_support::SPARQL_HTTP_UPDATE_EVENT,
    #[cfg(feature = "sparql-http")]
    medulla_server_api::api::dispatch_support::RDF_GRAPH_WRITE_EVENT,
];

#[cfg(feature = "sparql-http")]
pub(crate) fn is_sparql_http_update(method: &Method) -> bool {
    matches!(method, Method::ApplyMutation { event_type, .. }
        if event_type == medulla_server_api::api::dispatch_support::SPARQL_HTTP_UPDATE_EVENT)
}

/// Whether `method` is the served graph write of one RDF body (MEDULLA-FEDERATED-QUERY-R740.3).
#[cfg(feature = "sparql-http")]
pub(crate) fn is_rdf_graph_write(method: &Method) -> bool {
    matches!(method, Method::ApplyMutation { event_type, .. }
        if event_type == medulla_server_api::api::dispatch_support::RDF_GRAPH_WRITE_EVENT)
}

pub(super) fn consensus_apply_is_authorized() -> bool {
    #[cfg(feature = "raft")]
    {
        medulla_kernel::kernel::dispatch_support::is_replicated_apply()
    }
    #[cfg(not(feature = "raft"))]
    {
        false
    }
}

pub fn cluster_mutation_route(method: &Method) -> ClusterMutationRoute {
    if !medulla_capabilities::policy(method).mutates {
        return ClusterMutationRoute::ReadOnly;
    }
    if let Some(route) = local_only_route(method).or_else(|| cluster_mutation_route_admin(method)) {
        return route;
    }
    if let Some(route) = cluster_mutation_route_consensus(method) {
        return route;
    }
    #[cfg(feature = "modality-serving")]
    if let Method::ServedModality { op } = method {
        return if op.mutates() {
            ClusterMutationRoute::ConsensusNative
        } else {
            ClusterMutationRoute::ReadOnly
        };
    }
    if medulla_server_api::mutation_apply::is_durable_mutation(method)
        && !medulla_server_request_context::batch_compile::canonical::is_work_item_mutation_method(
            method,
        )
        && !medulla_server_request_context::batch_compile::canonical::is_capacity_method(method)
    {
        ClusterMutationRoute::ConsensusGraph
    } else {
        // The native constructor is the fail-closed typed admission boundary.
        // The inventory test below proves every CURRENT mutating method reaching
        // this branch has a bounded constructor; a future method cannot mutate
        // locally because dispatch proposes this route unconditionally.
        ClusterMutationRoute::ConsensusNative
    }
}

/// [`LOCAL_ONLY_METHODS`] are refused in clustered mode, never proposed.
fn local_only_route(method: &Method) -> Option<ClusterMutationRoute> {
    LOCAL_ONLY_METHODS
        .contains(&method_variant_name(method))
        .then_some(ClusterMutationRoute::LocalOnly)
}

/// The admin/control-plane arms of [`cluster_mutation_route`]: `Shutdown`,
/// `KgDelegate`, `RaftAddLearner`/`RaftChangeMembership`, `PlacementAdmin`,
/// `RegisterServer`.
/// `None` when `method` is none of these (the caller falls through to
/// [`cluster_mutation_route_consensus`]).
fn cluster_mutation_route_admin(method: &Method) -> Option<ClusterMutationRoute> {
    // RF-ADR-009 performs tenant-bound mapping/raw admission locally, then
    // routes its sole graph effect through the existing ChangeEnvelope
    // consensus authority (a scoped IndexRepository, EH-280, does the same with
    // its lowered projection). Proposing SourceIngest itself as a native command
    // would either require caller records in a second command language or
    // double-propose the lowered envelope.
    // KgDelegate likewise validates explicit Local/Multi/Missing placement
    // authority before lowering to the existing replicated WorkItem command.
    if matches!(
        method,
        Method::Shutdown
            | Method::KgDelegate { .. }
            | Method::SourceIngest { .. }
            | Method::IndexRepository { .. }
            | Method::EnrichDocument { .. }
            | Method::OntologySample { .. }
            | Method::ProposalRevise { .. }
            | Method::CompetencyCheck { .. }
            | Method::SemanticEnrich { .. }
            | Method::MeetingSummaryCommit { .. }
            | Method::MeetingSummaryContext { .. }
            | Method::MeetingTranscriptRevision { .. }
            | Method::DocumentDelete { .. }
            | Method::VerifyIngestReadback { .. }
            | Method::DataPrepDeclare { .. }
            | Method::LineageIngest { .. }
    ) {
        return Some(ClusterMutationRoute::VolatileControl);
    }
    if matches!(
        method,
        Method::RaftAddLearner { .. } | Method::RaftChangeMembership { .. }
    ) {
        // These mutate (`admin:cluster`, `ControlRedb`, `Saga` — the SAME policy
        // shape as `Reshard`/`CatalogAssign`/etc.), so `authz_action ==
        // "admin:cluster"` alone can't discriminate them: those sibling methods
        // legitimately ARE `ConsensusNative` (they have a bounded
        // `NativeMutationDomain::ClusterAdmin` command). What actually sets
        // `RaftAddLearner`/`RaftChangeMembership` apart is that they have NO
        // bounded `NativeMutationCommand` at all — see
        // `SELF_ROUTED_ADMIN_METHODS`'s doc comment — and are handled entirely by
        // `medulla_handler_admin::raft_admin::try_handle`, which resolves `MultiRaft` and does
        // its own leader check/`OPERATION_REDIRECTED` redirect, exactly like
        // `medulla_handler_graph::placement::try_handle` does for `PlacementRoute`.
        debug_assert!(
            SELF_ROUTED_ADMIN_METHODS.contains(&method_variant_name(method)),
            "SELF_ROUTED_ADMIN_METHODS drifted from this match arm"
        );
        return Some(ClusterMutationRoute::SelfRoutedAdmin);
    }
    // `PlacementAdmin` (CONCEPT:MEDULLA-KG.sharding.placement-catalog-admin-rpc, DIST-P2-5) is durable, but
    // NOT via this generic layer: `MultiRaft::placement_assign`/`TenantManager::
    // move_partition`/`abort_move` each commit through their OWN raft round-trip
    // (`commit_placement` -> the DEFAULT group's `client_write`) BEFORE this
    // classifier ever runs on the replicated-apply pass. Routing it through
    // `ConsensusNative`'s generic `propose_native_mutation` wrapper (as `Reshard`/
    // `CatalogAssign` correctly do — they have no self-contained commit of their
    // own) would propose a SECOND, redundant raft entry and, worse, re-enter
    // `medulla_handler_graph::placement::try_handle` -> another `commit_placement` proposal from
    // INSIDE that second entry's own apply callback. `VolatileControl` is the
    // existing bucket for "this method's own mechanism handles durability; the
    // generic cluster-routing layer does nothing extra" (see `Shutdown` above) --
    // the name describes this layer's role, not whether the effect persists.
    if matches!(method, Method::PlacementAdmin { .. }) {
        return Some(ClusterMutationRoute::VolatileControl);
    }
    // `RegisterServer` (CONCEPT:MEDULLA-KG.sharding.server-registry, W2.5) never itself reaches
    // this classifier at runtime: `dispatch.rs`'s `handle_register_server` intercepts it
    // BEFORE the mutation gateway, validates it, and self-translates into a
    // `Method::AddNode` against `__commons__` dispatched through the ordinary
    // `dispatch_graph_op` path (which IS `GATEWAY_ROUTED`, hence already properly
    // raft-replicated). Same shape as `PlacementAdmin` immediately above: this generic
    // layer does nothing extra for the method NAMED `RegisterServer` because its own
    // mechanism (the translation) already lands the mutation on an already-safe path.
    // `FleetCatalog` (EH-345) writes the same way: its handler self-translates
    // each write into a `CreateNodeIfAbsent`/`CompareAndSetNodeFields` against
    // `__commons__` through `dispatch_graph_op`. `PolicyEvolution` (EH-346/347)
    // lowers each write into one `CreateNodeIfAbsent` against the request graph.
    // `TelemetryDerive` (EH-408/409) self-translates its facts into one `BatchUpdate`
    // against the request graph. `SyncMemorySnapshot` (R085.4) plans the sync and
    // the router commits it as the engine-internal `SyncMemorySnapshotStore`,
    // which carries the graph route of its own.
    if matches!(
        method,
        Method::RegisterServer { .. }
            | Method::SyncMemorySnapshot { .. }
            | Method::FleetCatalog { .. }
            | Method::PolicyEvolution { .. }
            | Method::TelemetryDerive { .. }
            | Method::IncidentRecordAnomaly { .. }
            | Method::IncidentCorrelate { .. }
            | Method::IncidentSetStatus { .. }
            | Method::QualityRulePut { .. }
            | Method::ClassificationClaim { .. }
            | Method::Glossary { .. }
            | Method::Stewardship { .. }
            | Method::CredentialReceipt { .. }
            | Method::DashboardAsset { .. }
            | Method::RecordRelease { .. }
            | Method::RecordGateVerdict { .. }
            | Method::RecordDeployment { .. }
            | Method::DeployRecordPut { .. }
            | Method::GoalControl { .. }
            | Method::ConnectorRunRecord { .. }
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
            | Method::ActionRegister { .. }
            | Method::ActionSubmit { .. }
    ) {
        return Some(ClusterMutationRoute::VolatileControl);
    }
    None
}

/// The consensus/fanout arms of [`cluster_mutation_route`]: `ApplyChangeEnvelope`
/// (single-graph native consensus), and the batch/fanout-shaped methods
/// (`ApplyChangeEnvelopes`, the SPARQL-HTTP update event, `MultiGraphBatchUpdate`)
/// that decompose into independently-placed per-graph commits. `None` when `method`
/// is none of these.
fn cluster_mutation_route_consensus(method: &Method) -> Option<ClusterMutationRoute> {
    if matches!(method, Method::ApplyChangeEnvelope { .. }) {
        return Some(ClusterMutationRoute::ConsensusNative);
    }
    // The batch coordinator decomposes into per-graph `ApplyChangeEnvelope`-shaped
    // sub-batches (each an independently-placed native consensus commit) before any
    // local mutation — the same shape as `MultiGraphBatchUpdate`.
    if matches!(method, Method::ApplyChangeEnvelopes { .. }) {
        return Some(ClusterMutationRoute::ConsensusFanout);
    }
    #[cfg(feature = "sparql-http")]
    if is_sparql_http_update(method) {
        return Some(ClusterMutationRoute::ConsensusFanout);
    }
    // The graph write of one RDF body commits through the same update coordinator, so it
    // fans out the same way (MEDULLA-FEDERATED-QUERY-R740.3).
    #[cfg(feature = "sparql-http")]
    if is_rdf_graph_write(method) {
        return Some(ClusterMutationRoute::ConsensusFanout);
    }
    if matches!(method, Method::MultiGraphBatchUpdate { .. }) {
        return Some(ClusterMutationRoute::ConsensusFanout);
    }
    None
}
