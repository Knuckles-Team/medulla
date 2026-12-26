//! Declared results of the `graph` contract domain.

use super::transactions::SparqlUpdateReport;
use super::Dynamic;
use medulla_decision_outcome_types::{
    policy_evolution::PolicyRecordReceipt, policy_evolution::PolicyRecordStored,
    policy_evolution::PolicyRecordView,
};
use medulla_query_types::rdf_report::{LoadReport, RdfStageAck};
use medulla_types::{
    types::CompactNodesResult, types::DecayStats, types::GraphDiff, types::GraphMetrics,
    types::NeighborhoodResult, types::PropertyBlob, types::PruneStats, types::ScenePose,
    types::SubgraphResult,
};

method_results! {
    visit_graph;
    ApplyMutation(ApplyMutation) => Json<SparqlUpdateReport>;
    // MEDULLA-FEDERATED-QUERY-R747.1: the staged bulk RDF write.
    RdfStageChunk(RdfStageChunk) => Json<RdfStageAck>;
    RdfStageCommit(RdfStageCommit) => Json<SparqlUpdateReport>;
    CreateNodeIfAbsent(CreateNodeIfAbsent) => Bool<bool>;
    HasNode(HasNode) => Bool<bool>;
    GetNodes(GetNodes) => NodeList<Vec<(String, serde_json::Value)>>;
    GetNodesByLabel(GetNodesByLabel) => NodeList<Vec<(String, serde_json::Value)>>;
    WalletKeyTrustGet(WalletKeyTrustGet) => Json<medulla_finance_types::finance_wallet_trust::WalletKeyTrust>;
    SchemaProjectionsPut(SchemaProjections / "put") => Raw<medulla_attached_source_types::schema_boundary::SchemaBoundary>;
    SchemaProjectionsList(SchemaProjections / "list") => Raw<medulla_attached_source_types::schema_boundary::SchemaProjections>;
    // MEDULLA-CQ-ORCH-R705.6: the architecture exchange import and export answers.
    ArchitectureModelImport(ArchitectureModelImport) => Json<medulla_types::archimate_exchange::ArchitectureModelImported>;
    ArchitectureModelExport(ArchitectureModelExport) => Json<medulla_types::archimate_exchange::ArchitectureModelExported>;
    // MEDULLA-SRC-AUTH-R012.6: the source sync report.
    SourceSync(SourceSync) => Json<medulla_source_types::source_sync::SyncReport>;
    // MEDULLA-SRC-AUTH-R801: the activation record a reviewed policy source bind wrote.
    PolicySourceBind(PolicySourceBind) => Json<medulla_method_contract::policy_source::PolicySourceBinding>;
    DomainPackPreviewResult(DomainPack / "preview") => Raw<medulla_catalog_schema_types::domain_pack::manifest::DomainPackPreview>;
    DomainPackRunResult(DomainPack / "run") => Raw<medulla_catalog_schema_types::domain_pack::manifest::DomainPackRun>;
    // MEDULLA-CQ-ORCH-R010.3: the served architecture view.
    ArchitectureView(ArchitectureView) => Json<medulla_catalog_source_types::architecture_view::ArchitectureViewResponse>;
    ContextFacts(ContextFacts) => Json<medulla_decision_memory_types::context_facts::ContextFactsResult>;
    // MEDULLA-DECISION-ENGINE-R153.3: one bounded span of a stored text source.
    ReadSpan(ReadSpan) => Json<medulla_decision_memory_types::source_toc::ReadSpanResult>;
    // MEDULLA-INGEST-WORKER-R003.3: the atoms one context read selected.
    AtomContext(AtomContext) => Json<medulla_ingestion_types::knowledge_atom::AtomContextResult>;
    // MEDULLA-DURABLE-KERNEL-R043.100.2 and .3: the change feed's snapshot and page.
    OpenGraphSnapshot(OpenGraphSnapshot) => Json<medulla_mutation_types::graph_change_feed::GraphSnapshot>;
    GraphLiveLimits(GraphLiveLimits) => Json<medulla_mutation_types::graph_change_feed::GraphLiveLimitsAnswer>;
    ReadGraphChanges(ReadGraphChanges) => Json<medulla_mutation_types::graph_change_feed::GraphChangePage>;
    CompareAndSetNodeFields(CompareAndSetNodeFields) => Bool<bool>;
    CreateSummaryNode(CreateSummaryNode) => Text<String>;
    Consolidate(Consolidate) => Text<String>;
    Reinforce(Reinforce) => Bool<bool>;
    DecayNode(DecayNode) => Bool<bool>;
    BusRegister(BusRegister) => Bool<bool>;
    BusHeartbeat(BusHeartbeat) => Bool<bool>;
    BusRoster(BusRoster) => Json<medulla_work_types::agent_bus::BusRoster>;
    ReadMemorySnapshot(ReadMemorySnapshot) => Json<medulla_mutation_types::memory_sync::MemorySnapshotRead>;
    ListMemorySnapshots(ListMemorySnapshots) => Json<medulla_mutation_types::memory_sync::MemorySnapshotList>;
    SyncMemorySnapshot(SyncMemorySnapshot) => Json<medulla_mutation_types::memory_sync::SyncReceipt>;
    SyncMemorySnapshotStore(SyncMemorySnapshotStore) => Bool<bool>;
    DecayMemories(DecayMemories) => Count<u64>;
    MemoryRemember(MemoryRemember) => Json<medulla_work_types::memory::MemoryRememberResult>;
    MemoryRecall(MemoryRecall) => Json<medulla_work_types::memory::MemoryRecallResult>;
    MemoryExport(MemoryExport) => Json<medulla_work_types::memory::MemoryExportResult>;
    // `(pruned ids, ids a live node still references)`.
    EvictBelow(EvictBelow) => Raw<(Vec<String>, Vec<String>, Vec<String>)>;
    SummaryChildren(SummaryChildren) => Ids<Vec<String>>;
    SummariesAtLevel(SummariesAtLevel) => Ids<Vec<String>>;
    Reparent(Reparent) => Bool<bool>;
    SceneChildren(SceneChildren) => Ids<Vec<String>>;
    StartTrajectory(StartTrajectory) => Text<String>;
    DiscountedReturn(DiscountedReturn) => Float<f64>;
    NodeCount(NodeCount) => Count<u64>;
    // MEDULLA-FEDERATED-QUERY-R755, R755.1: the readable count by source and by class.
    NodeCountBySource(NodeCountBySource) => Json<medulla_types::types::NodeCountBySourceResult>;
    NodeIds(NodeIds) => Ids<Vec<String>>;
    AddEdge(AddEdge) => Text<String>;
    InvalidateEdge(InvalidateEdge) => Count<u64>;
    HasEdge(HasEdge) => Bool<bool>;
    GetEdges(GetEdges) => EdgeList<Vec<(String, String, Vec<u8>)>>;
    ClearGraph(ClearGraph) => Text<String>;
    EdgeCount(EdgeCount) => Count<u64>;
    InDegree(InDegree) => Count<u64>;
    OutDegree(OutDegree) => Count<u64>;
    GetPredecessors(GetPredecessors) => Ids<Vec<String>>;
    GetSuccessors(GetSuccessors) => Ids<Vec<String>>;
    GetNeighbors(GetNeighbors) => Ids<Vec<String>>;
    UnionGetNeighbors(UnionGetNeighbors) => Ids<Vec<String>>;
    EvictLRU(EvictLRU) => Count<u64>;
    TouchNodes(TouchNodes) => Count<u64>;
    Reconcile(Reconcile) => Text<String>;
    DropNamedGraph(DropNamedGraph) => Text<String>;
    AddNode(AddNode) => Text<String>;
    RemoveNode(RemoveNode) => Text<String>;
    // The node's stored property object, verbatim; `null` when the node is absent or hidden.
    GetNodeProperties(GetNodeProperties) => RawOrNull<Dynamic> dynamic CallerProperties;
    // The new record head after a served finance record put.
    #[cfg(feature = "finance")]
    FinanceRecordPut(FinanceRecordPut) => Count<u64>;
    // The stored finance record node properties; `null` when absent.
    #[cfg(feature = "finance")]
    FinanceRecordGet(FinanceRecordGet) => RawOrNull<Dynamic> dynamic CallerProperties;
    #[cfg(feature = "finance")]
    FinanceAccountProject(FinanceAccountProject) => Json<medulla_method_contract::finance_accounting::FinanceAccountProjection>;
    // MEDULLA-FINANCE-PRIMITIVES-R005.3.4: the return figure of one account over a range.
    #[cfg(feature = "finance")]
    FinancePerformance(FinancePerformance) => Json<medulla_method_contract::finance_accounting::FinancePerformanceCard>;
    // The pinned-model regime forecast and its calibration gate.
    #[cfg(feature = "finance")]
    RegimeForecast(RegimeForecast) => Json<medulla_method_contract::regime_forecast::RegimeForecastResult>;
    // The advisory policy-bound target weight per horizon.
    #[cfg(feature = "finance")]
    RegimeSizingInput(RegimeSizingInput) => Json<medulla_method_contract::regime_forecast::RegimeSizingResult>;
    // The event id of a raised finance alert.
    #[cfg(feature = "finance")]
    FinanceAlertRaise(FinanceAlertRaise) => Text<String>;
    // The receipt after one machine step (MEDULLA-FINANCE-PRIMITIVES-R011.5).
    #[cfg(feature = "finance")]
    FinanceReceiptTransition(FinanceReceiptTransition) => Raw<medulla_finance_types::finance_receipt::FinanceReceiptView>;
    // The receipts of the caller's tenant under one tenant key (MEDULLA-FINANCE-PRIMITIVES-R011.5).
    #[cfg(feature = "finance")]
    FinanceReceiptList(FinanceReceiptList) => Raw<medulla_finance_types::finance_receipt::FinanceReceiptPage>;
    // The ranked factors of a served factor record, strongest first.
    #[cfg(feature = "finance")]
    FinanceFactorRecord(FinanceFactorRecord) => Raw<Vec<medulla_result_types::compute_result::finance::FactorRecordResult>>;
    // The staged revision of an order proposal.
    #[cfg(feature = "finance")]
    FinanceOrderStage(FinanceOrderStage) => Json<medulla_finance_types::finance_order::OrderStageResult>;
    // The admission receipt of a promoted order proposal.
    #[cfg(feature = "finance")]
    FinanceOrderPromote(FinanceOrderPromote) => Json<medulla_finance_types::finance_order::OrderPromoteResult>;
    // The limit verdict of an order proposal.
    #[cfg(feature = "finance")]
    FinanceOrderReceiptGet(FinanceOrderReceiptGet) => Json<medulla_finance_types::finance_order::OrderPromoteResult>;
    #[cfg(feature = "finance")]
    FinanceOrderLimitCheck(FinanceOrderLimitCheck) => Json<medulla_finance_types::finance_order::OrderLimitCheckResult>;
    // `(decayed count, evicted ids, ids a live node still references)`.
    Maintain(Maintain) => Raw<(usize, Vec<String>, Vec<String>, Vec<String>)>;
    AddSceneObject(AddSceneObject) => Text<String>;
    SetPose(SetPose) => Bool<bool>;
    WorldTransform(WorldTransform) => Json<Option<ScenePose>>;
    AppendStep(AppendStep) => Raw<Option<String>>;
    BestTrajectory(BestTrajectory) => Raw<Option<String>>;
    // `[id, properties | nil]` in request order.
    GetNodePropertiesBatch(GetNodePropertiesBatch) => Raw<Vec<(String, Option<PropertyBlob>)>>;
    HasNodesBatch(HasNodesBatch) => Raw<Vec<bool>>;
    RemoveEdge(RemoveEdge) => Text<String>;
    SupersedeEdge(SupersedeEdge) => Text<String>;
    // `[source, target, ordinal, properties]` edge keys after the cursor.
    GetEdgesPage(GetEdgesPage) => Raw<Vec<(String, String, u32, Vec<u8>)>>;
    // The decoded property object of every parallel edge between the pair.
    GetEdgeProperties(GetEdgeProperties) => Json<Dynamic> dynamic CallerProperties;
    // Per requested pair, the property blobs of its parallel edges.
    GetEdgePropertiesBatch(GetEdgePropertiesBatch) => Raw<Vec<Vec<PropertyBlob>>>;
    GetNeighborsBatch(GetNeighborsBatch) => Raw<Vec<(String, Vec<String>)>>;
    UnionGetNodeProperties(UnionGetNodeProperties) => RawOrNull<Dynamic> dynamic CallerProperties;
    UnionGetNodesByLabel(UnionGetNodesByLabel) => NodeList<Vec<(String, serde_json::Value)>>;
    PruneByLifecycle(PruneByLifecycle) => Json<PruneStats>;
    Metrics(Metrics) => Json<GraphMetrics>;
    DecaySweep(DecaySweep) => Json<DecayStats>;
    GetSubgraph(GetSubgraph) => Json<SubgraphResult>;
    // MEDULLA-DURABLE-KERNEL-R876.3: the bounded neighborhood read.
    GetNeighborhood(GetNeighborhood) => Json<NeighborhoodResult>;
    // A JSON rendering of the forked graph snapshot, whose node and edge rows are the
    // property objects callers wrote.
    Fork(Fork) => Json<Dynamic> dynamic CallerProperties;
    DiffAgainst(DiffAgainst) => Json<GraphDiff>;
    CompactNodesByType(CompactNodesByType) => Json<CompactNodesResult>;
    AddTriples(AddTriples) => Raw<LoadReport>;
    RemoveTriples(RemoveTriples) => Count<u64>;
    // EH-346/EH-347 policy evolution. The §1.1 method names are the result ids.
    PolicyCapabilityPut(PolicyEvolution / "put_capability") => Raw<PolicyRecordReceipt>;
    PolicyCaptureCommit(PolicyEvolution / "commit_capture") => Raw<PolicyRecordReceipt>;
    ModelPolicyVersionRegister(PolicyEvolution / "register_model_policy_version") => Raw<PolicyRecordReceipt>;
    TrainingRunCommit(PolicyEvolution / "commit_training_run") => Raw<PolicyRecordReceipt>;
    PolicyEvaluationCommit(PolicyEvolution / "commit_policy_evaluation") => Raw<PolicyRecordReceipt>;
    // `null` when no record with this id is visible in the request graph.
    PolicyRecordGet(PolicyEvolution / "get") => Raw<Option<PolicyRecordView>>;
    // Engine-internal kernel write behind every PolicyEvolution write.
    PolicyEvolutionStore(PolicyEvolutionStore) => Raw<PolicyRecordStored>;
}
